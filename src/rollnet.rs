//! Rollback netplay session (GGRS-style).
//!
//! Every peer runs the full, deterministic simulation. Only inputs go
//! over the network: [`ggrs`] exchanges them, predicts missing remote
//! inputs (repeat last), and when a prediction turns out wrong asks us to
//! load an older state and re-simulate with the corrected inputs. The
//! save/load/re-simulate machinery is `crate::rollback` (verified by
//! SyncTest); this module wires it to a GGRS `P2PSession` over the
//! matchbox WebRTC channel.
//!
//! Lifecycle:
//! - Lobby (`netplay::update_lobby`), rollback mode: takes WebRTC channel
//!   0 into [`RollChannel`] (shared, so each match can start a new
//!   session on it) and marks the match online ([`OnlineMatch`]).
//! - `OnEnter(InMatch)`: start a fresh `P2PSession` ([`RollSession`]);
//!   Bevy's own fixed-step loop is parked (huge timestep) because the
//!   session driver now decides when ticks run.
//! - Every frame, [`drive_session`] polls the network, adds this peer's
//!   input, advances, and services GGRS save/load/advance requests.
//! - Rematch: decided on CONFIRMED inputs only (all humans holding
//!   `FLAG_READY`), so no peer ever transitions on a mispredicted vote.
//!   The session ends with the match; the next match starts a new one.
//!   The rematch tick is decided inside the sim ([`RematchTick`]); once
//!   confirmed, each peer restores its snapshot of that tick before
//!   resetting, so leftovers carried into the next match are identical.
//!   The old session lingers a few seconds ([`Lingering`]) so a peer
//!   that moved on first still delivers its last inputs. Packets carry a
//!   match tag and are sorted per match ([`Mux`]).
//! - Disconnects: GGRS declares a silent peer gone after 5 s. When every
//!   opponent is gone the match freezes, shows "Opponent left", and
//!   returns to the menu. Escape leaves an online match.

use std::sync::{Arc, Mutex};

use bevy::app::{RunFixedMainLoop, RunFixedMainLoopSystems};
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy_matchbox::matchbox_socket::{PeerId, WebRtcChannel};
use ggrs::{
    DesyncDetection, GgrsError, GgrsEvent, GgrsRequest, InputStatus, Message, NonBlockingSocket,
    P2PSession, PlayerType, SessionBuilder, SessionState,
};

use crate::input::PlayerInput;
use crate::netcode::NetSimConfig;
use crate::rollback::{self, SnapshotRing};
use crate::AppState;

/// Marker: the current/next match is networked (either netcode mode).
/// Gameplay code checks this for online-only rules (no ultimates, no
/// time scaling, no split screen, ...).
#[derive(Resource, Default, Clone, Copy)]
pub struct OnlineMatch;

/// Inputs for the tick being simulated, set by the session driver before
/// each `FixedMain` run and read by `gather_slot_inputs`. Rolled back
/// with the simulation so `prev` (edge detection) is always the previous
/// tick's input.
#[derive(Resource, Default, Clone)]
pub struct RollbackInputs {
    pub cur: [PlayerInput; 4],
    pub prev: [PlayerInput; 4],
}

/// The sim tick at which every human was holding Ready in PostMatch.
/// Decided INSIDE the simulation (so it rolls back with it); once that
/// tick is confirmed, every peer restores its snapshot of that tick and
/// starts the rematch from it — so all peers carry over exactly the
/// same state, however far each one had predicted past it.
#[derive(Resource, Default, Clone)]
pub struct RematchTick(pub Option<u64>);

/// Set while re-simulating ticks after a rollback: one-shot side effects
/// (sound) are skipped because they already played the first time.
#[derive(Resource, Default)]
pub struct Resimulating(pub bool);

pub struct GgrsCfg;
impl ggrs::Config for GgrsCfg {
    type Input = PlayerInput;
    /// The `SimTick` of the snapshot; the snapshot itself lives in
    /// `SnapshotRing`.
    type State = u64;
    type Address = PeerId;
}

/// The WebRTC channel plus who's on it, kept for the whole online stay
/// so each match can open a new GGRS session on the same channel.
#[derive(Resource)]
pub struct RollChannel {
    pub channel: Arc<Mutex<Mux>>,
    /// All humans' peer ids, sorted; index = player handle = match slot.
    pub peers: Vec<PeerId>,
    /// Their names, same order.
    pub names: Vec<String>,
    pub local_handle: usize,
    pub netsim: NetSimConfig,
    /// Match counter. Every GGRS message is tagged with it, so a peer
    /// that has already started the next match's session can't sync
    /// against (or be fed inputs by) the previous match's session on
    /// the other end. Advances identically on every peer, because
    /// rematches are decided on confirmed inputs.
    pub epoch: u32,
    /// An open battle: people come and go, so losing everyone or never
    /// hearing from someone doesn't end it (`netlobby::battle` regroups).
    pub open: bool,
}

/// The current session can't go on as it is: someone is gone, we fell out
/// of sync, or a player never answered. Read by `netlobby::battle`.
#[derive(Resource, Default)]
pub struct SessionBroken(pub bool);

impl RollChannel {
    pub fn name_of(&self, peer: PeerId) -> String {
        self.peers.iter().position(|p| *p == peer).and_then(|i| self.names.get(i)).cloned().unwrap_or("A player".into())
    }

    /// Remote peers (everyone but us).
    pub fn remotes(&self) -> Vec<PeerId> {
        self.peers
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != self.local_handle)
            .map(|(_, p)| *p)
            .collect()
    }
}

/// The WebRTC channel, shared by the current match's GGRS session and the
/// previous one while it lingers (see [`Lingering`]). Incoming packets
/// are sorted by their match tag so each session gets only its own —
/// including packets for a match this peer hasn't started yet.
pub struct Mux {
    channel: WebRtcChannel,
    pending: std::collections::HashMap<u32, std::collections::VecDeque<(PeerId, Box<[u8]>)>>,
}

/// Packets kept per not-yet-collected match (bounded: a peer far ahead
/// only needs its latest sync/input traffic, which GGRS resends anyway).
const MUX_BACKLOG: usize = 256;

impl Mux {
    pub fn new(channel: WebRtcChannel) -> Self {
        Self { channel, pending: Default::default() }
    }

    fn take(&mut self, epoch: u32) -> std::collections::VecDeque<(PeerId, Box<[u8]>)> {
        for (peer, data) in self.channel.receive() {
            let Some(tag) = data.get(..4).and_then(|t| <[u8; 4]>::try_from(t).ok()) else {
                continue;
            };
            let q = self.pending.entry(u32::from_le_bytes(tag)).or_default();
            if q.len() >= MUX_BACKLOG {
                q.pop_front();
            }
            q.push_back((peer, data));
        }
        // Older matches than the one before ours are finished for good.
        if epoch != CONTROL_TAG {
            self.pending.retain(|e, _| *e == CONTROL_TAG || e.wrapping_add(1) >= epoch);
        }
        self.pending.remove(&epoch).unwrap_or_default()
    }

    /// Non-GGRS control traffic (pre-match fleet rosters), tagged
    /// [`CONTROL_TAG`]. Unreliable: callers resend until acknowledged.
    pub fn send_control(&mut self, payload: &[u8], peers: &[PeerId]) {
        let mut bytes = CONTROL_TAG.to_le_bytes().to_vec();
        bytes.extend_from_slice(payload);
        for p in peers {
            let _ = self.channel.try_send(bytes.clone().into_boxed_slice(), *p);
        }
    }

    pub fn recv_control(&mut self) -> Vec<(PeerId, Vec<u8>)> {
        // Route everything first (GGRS packets stay queued for their
        // session), then hand back the control packets.
        let msgs = self.take(CONTROL_TAG);
        msgs.into_iter().map(|(p, d)| (p, d[4..].to_vec())).collect()
    }
}

/// Match tag reserved for control packets (never a real match number).
const CONTROL_TAG: u32 = u32::MAX;

/// GGRS socket over the matchbox channel, with an optional outgoing
/// latency / jitter / loss simulator (`?netsim=`) for testing.
struct SimSocket {
    channel: Arc<Mutex<Mux>>,
    sim: NetSimConfig,
    queue: Vec<(f64, PeerId, Box<[u8]>)>,
    started: Instant,
    /// See [`RollChannel::epoch`]; sent as a 4-byte prefix.
    epoch: u32,
}

impl SimSocket {
    fn now_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    /// Send, ignoring a closed channel: a peer that left shows up as a
    /// GGRS disconnect, it must not panic the survivor.
    fn raw_send(&self, data: Box<[u8]>, peer: PeerId) {
        let _ = self.channel.lock().unwrap().channel.try_send(data, peer);
    }
}

impl NonBlockingSocket<PeerId> for SimSocket {
    fn send_to(&mut self, msg: &Message, addr: &PeerId) {
        let mut bytes = self.epoch.to_le_bytes().to_vec();
        if bincode::serde::encode_into_std_write(msg, &mut bytes, bincode::config::standard()).is_err() {
            return;
        }
        if !self.sim.enabled() {
            self.raw_send(bytes.into_boxed_slice(), *addr);
            return;
        }
        if self.sim.loss > 0.0 && fastrand::f32() * 100.0 < self.sim.loss {
            return;
        }
        let jitter = if self.sim.jitter_ms > 0.0 {
            (fastrand::f64() * 2.0 - 1.0) * self.sim.jitter_ms as f64
        } else {
            0.0
        };
        let due = self.now_ms() + (self.sim.latency_ms as f64 + jitter).max(0.0);
        self.queue.push((due, *addr, bytes.into_boxed_slice()));
    }

    fn receive_all_messages(&mut self) -> Vec<(PeerId, Message)> {
        if !self.queue.is_empty() {
            let now = self.now_ms();
            let mut i = 0;
            while i < self.queue.len() {
                if self.queue[i].0 <= now {
                    let (_, peer, data) = self.queue.swap_remove(i);
                    self.raw_send(data, peer);
                } else {
                    i += 1;
                }
            }
        }
        let received = self.channel.lock().unwrap().take(self.epoch);
        received
            .into_iter()
            .filter_map(|(peer, data)| {
                bincode::serde::decode_from_slice::<Message, _>(&data[4..], bincode::config::standard())
                    .ok()
                    .map(|(m, _)| (peer, m))
            })
            .collect()
    }
}

/// The previous match's session, kept polling for a few seconds after a
/// rematch starts. The peer that confirms the rematch first must keep
/// (re)sending its last inputs and acks until the others have them too;
/// otherwise a lost packet leaves them unable to confirm the rematch,
/// and they'd eventually see us as disconnected.
#[derive(Default)]
struct Lingering(Vec<(P2PSession<GgrsCfg>, f64)>);

/// How long a finished match's session keeps answering.
const LINGER_S: f64 = 4.0;

/// The live GGRS session for the current match.
pub struct RollSession {
    sess: P2PSession<GgrsCfg>,
    local_handle: usize,
    humans: usize,
    acc: f64,
    skip: u32,
    /// Snapshot taken right after the tick that set [`RematchTick`].
    rematch_snap: Option<rollback::Snapshot>,
    rematch_sent: bool,
    stats: RollStats,
    /// Remote players GGRS has declared disconnected.
    gone: Vec<PeerId>,
    /// Remote players whose traffic has stopped (may come back).
    interrupted: Vec<PeerId>,
    /// Every remote left: the match is over, leaving at this time.
    leave_at: Option<f64>,
    /// Players whose session answered, and when we began waiting for them.
    synced: Vec<PeerId>,
    /// Already logged a desync this match.
    desynced: bool,
    waiting_since: Option<f64>,
}

#[derive(Default)]
struct RollStats {
    since: f64,
    frames: u32,
    ticks: u32,
    rollbacks: u32,
    resim_ticks: u32,
    max_rollback: u32,
    stalls: u32,
    rollback_ms: f64,
}

/// Input delay (ticks) before a local input takes effect. Hides up to
/// ~2×16 ms of one-way latency without any rollback; the rest is
/// predicted and corrected.
const INPUT_DELAY: usize = 2;
/// How far ahead of the last confirmed remote input we may predict.
const MAX_PREDICTION: usize = 12;
/// How long the "opponent left" notice shows before returning to menu.
const LEAVE_DELAY_S: f64 = 3.0;
/// How long to wait for every player's session at the start of a match.
const SYNC_GIVE_UP_S: f64 = 30.0;
/// The same in an open battle, which then goes on without them.
const OPEN_GIVE_UP_S: f64 = 8.0;

/// A short on-screen network notice (opponent left, connection
/// interrupted). Shown until `until` (real seconds); survives the
/// trip back to the main menu so the player sees why the match ended.
#[derive(Resource, Clone)]
pub struct NetNotice {
    pub text: String,
    pub until: f64,
}

impl NetNotice {
    pub fn new(text: &str, until: f64) -> Self {
        Self { text: text.to_string(), until }
    }
}

#[derive(Component)]
struct NetNoticeText;

#[derive(Component)]
struct NetNoticeBox;

pub struct RollnetPlugin;

impl Plugin for RollnetPlugin {
    fn build(&self, app: &mut App) {
        use crate::rollback::RollbackAppExt;
        app.init_resource::<RollbackInputs>()
            .init_resource::<Resimulating>()
            .init_resource::<SessionBroken>()
            .rollback_resource::<RollbackInputs>()
            .init_resource::<RematchTick>()
            .rollback_resource::<RematchTick>()
            .add_systems(
                FixedUpdate,
                rematch_vote
                    .run_if(resource_exists::<rollback::RollbackActive>)
                    .run_if(resource_exists::<RollChannel>)
                    .run_if(in_state(AppState::InMatch)),
            )
            .add_systems(
                OnEnter(AppState::InMatch),
                start_session.after(crate::ship::spawn_match),
            )
            .add_observer(mute_resimulated_audio)
            .add_systems(Startup, spawn_notice)
            .add_systems(Update, (show_notice, poll_lingering))
            .add_systems(OnExit(AppState::InMatch), end_session)
            .add_systems(OnEnter(AppState::MainMenu), leave_online)
            .add_systems(
                RunFixedMainLoop,
                drive_session
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop)
                    .run_if(in_state(AppState::InMatch)),
            );
    }
}

/// Sounds triggered while re-simulating after a rollback already played
/// when those ticks first ran — drop the duplicates.
fn mute_resimulated_audio(add: On<Add, AudioPlayer>, resim: Res<Resimulating>, mut commands: Commands) {
    if resim.0 {
        commands.entity(add.entity).try_despawn();
    }
}

fn spawn_notice(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Percent(6.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            GlobalZIndex(50),
        ))
        .with_children(|root| {
            root.spawn((
                Node { padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)), ..default() },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.75)),
                Visibility::Hidden,
                NetNoticeBox,
            ))
            .with_children(|b| {
            b.spawn((
                Text::new(""),
                TextFont::from_font_size(20.0),
                TextColor(Color::srgb(1.0, 0.85, 0.3)),
                TextLayout::new_with_justify(Justify::Center),
                NetNoticeText,
            ));
            });
        });
}

fn show_notice(
    notice: Option<Res<NetNotice>>,
    time: Res<Time<Real>>,
    mut text: Query<&mut Text, With<NetNoticeText>>,
    mut boxes: Query<&mut Visibility, With<NetNoticeBox>>,
) {
    let now = time.elapsed_secs_f64();
    let want = notice.filter(|n| now < n.until).map(|n| n.text.clone()).unwrap_or_default();
    let vis = if want.is_empty() { Visibility::Hidden } else { Visibility::Inherited };
    for mut v in &mut boxes {
        if *v != vis {
            *v = vis;
        }
    }
    for mut t in &mut text {
        if t.0 != want {
            t.0 = want.clone();
        }
    }
}

pub(crate) fn start_session(world: &mut World) {
    let Some(mut chan) = world.get_resource_mut::<RollChannel>() else {
        return;
    };
    chan.epoch = chan.epoch.wrapping_add(1);
    let epoch = chan.epoch;
    let humans = chan.peers.len();
    let local_handle = chan.local_handle;
    let socket = SimSocket {
        channel: chan.channel.clone(),
        sim: chan.netsim,
        queue: Vec::new(),
        started: Instant::now(),
        epoch,
    };
    let mut builder = SessionBuilder::<GgrsCfg>::new()
        .with_num_players(humans)
        .with_input_delay(INPUT_DELAY)
        .with_max_prediction_window(MAX_PREDICTION)
        .with_desync_detection_mode(DesyncDetection::On { interval: 30 })
        .with_disconnect_timeout(std::time::Duration::from_secs(5))
        .with_disconnect_notify_delay(std::time::Duration::from_millis(1500));
    builder = match builder.with_fps(64) {
        Ok(b) => b,
        Err(e) => {
            error!("rollnet: with_fps failed: {e}");
            return;
        }
    };
    for (handle, peer) in chan.peers.iter().enumerate() {
        let ty = if handle == local_handle {
            PlayerType::Local
        } else {
            PlayerType::Remote(*peer)
        };
        builder = match builder.add_player(ty, handle) {
            Ok(b) => b,
            Err(e) => {
                error!("rollnet: add_player failed: {e}");
                return;
            }
        };
    }
    let sess = match builder.start_p2p_session(socket) {
        Ok(s) => s,
        Err(e) => {
            error!("rollnet: start_p2p_session failed: {e}");
            return;
        }
    };
    info!("rollnet: session started — {humans} humans, local handle {local_handle}, match {epoch}");
    world.insert_non_send_resource(RollSession {
        sess,
        local_handle,
        humans,
        acc: 0.0,
        skip: 0,
        rematch_snap: None,
        rematch_sent: false,
        stats: RollStats::default(),
        gone: Vec::new(),
        interrupted: Vec::new(),
        leave_at: None,
        synced: Vec::new(),
        desynced: false,
        waiting_since: None,
    });
    world.insert_resource(SessionBroken(false));
    world.insert_resource(rollback::RollbackActive);
    world.insert_resource(RollbackInputs::default());
    world.insert_resource(RematchTick::default());
    world.resource_mut::<SnapshotRing>().snaps.clear();
    world.resource_mut::<SnapshotRing>().cap = MAX_PREDICTION + 3;
    // Park Bevy's own fixed-step loop: the session drives ticks.
    world
        .resource_mut::<Time<Fixed>>()
        .set_timestep(std::time::Duration::from_secs(3600));
}

fn end_session(world: &mut World) {
    if let Some(rs) = world.remove_non_send_resource::<RollSession>() {
        info!("rollnet: session ended");
        if rs.rematch_sent {
            let until = world.resource::<Time<Real>>().elapsed_secs_f64() + LINGER_S;
            if world.get_non_send_resource::<Lingering>().is_none() {
                world.insert_non_send_resource(Lingering::default());
            }
            world.non_send_resource_mut::<Lingering>().0.push((rs.sess, until));
        }
    }
    world.remove_resource::<rollback::RollbackActive>();
    world
        .resource_mut::<Time<Fixed>>()
        .set_timestep(rollback::SIM_DT);
}

fn poll_lingering(world: &mut World) {
    let now = world.resource::<Time<Real>>().elapsed_secs_f64();
    let Some(mut l) = world.get_non_send_resource_mut::<Lingering>() else {
        return;
    };
    l.0.retain_mut(|(sess, until)| {
        sess.poll_remote_clients();
        let _ = sess.events().count();
        now < *until
    });
}

fn leave_online(world: &mut World) {
    world.remove_non_send_resource::<Lingering>();
    world.remove_resource::<RollChannel>();
    world.remove_resource::<OnlineMatch>();
}

/// This peer's input for the next tick: keyboard (slot-0 keymap — every
/// online player steers with the arrows) + touch controls, plus the
/// level-triggered lobby votes (ship class, ready).
fn local_input(world: &World, slot: usize) -> PlayerInput {
    let keys = world.resource::<ButtonInput<KeyCode>>();
    let virt = world.resource::<crate::input::VirtualInput>();
    let mut input = crate::input::read_local_input_with_virtual(keys, Some(virt), 0);
    crate::input::apply_pending_pick(&mut input, slot);
    let config = world.resource::<crate::ship::MatchConfig>();
    if let Some(slot_cfg) = config.slots.get(slot) {
        input.class = crate::ship::class_to_index(slot_cfg.first());
    }
    let phase = *world.resource::<crate::hud::MatchPhase>();
    if phase == crate::hud::MatchPhase::PostMatch && world.resource::<crate::lobby::LobbyVote>().ready {
        input.flags |= crate::input::FLAG_READY;
    }
    input
}

fn name_of(world: &World, peer: PeerId) -> String {
    world.get_resource::<RollChannel>().map_or("A player".into(), |c| c.name_of(peer))
}

fn names_of(world: &World, peers: &[PeerId]) -> String {
    peers.iter().map(|p| name_of(world, *p)).collect::<Vec<_>>().join(", ")
}

/// Add a line to the lobby's connection history.
fn log_net(world: &mut World, text: String) {
    let now = world.resource::<Time<Real>>().elapsed_secs_f64();
    world.resource_mut::<crate::netlobby::NetLog>().add(now, text);
}

/// Per-frame session driver (replaces Bevy's fixed loop while online).
fn drive_session(world: &mut World) {
    let Some(mut rs) = world.remove_non_send_resource::<RollSession>() else {
        return;
    };
    rs.sess.poll_remote_clients();
    let events: Vec<_> = rs.sess.events().collect();
    for ev in events {
        match ev {
            GgrsEvent::Synchronizing { addr, total, count } => {
                info!("rollnet: synchronizing with {addr:?} {count}/{total}")
            }
            GgrsEvent::Synchronized { addr } => {
                info!("rollnet: synchronized with {addr:?}");
                rs.synced.push(addr);
            }
            GgrsEvent::Disconnected { addr } => {
                warn!("rollnet: peer {addr:?} disconnected");
                rs.interrupted.retain(|p| *p != addr);
                if !rs.gone.contains(&addr) {
                    rs.gone.push(addr);
                    let t = format!("{} dropped out of the match", name_of(world, addr));
                    log_net(world, t);
                }
            }
            GgrsEvent::NetworkInterrupted { addr, disconnect_timeout } => {
                warn!("rollnet: network interrupted with {addr:?} (timeout {disconnect_timeout} ms)");
                if !rs.interrupted.contains(&addr) {
                    rs.interrupted.push(addr);
                }
            }
            GgrsEvent::NetworkResumed { addr } => {
                info!("rollnet: network resumed with {addr:?}");
                rs.interrupted.retain(|p| *p != addr);
            }
            GgrsEvent::WaitRecommendation { skip_frames } => {
                rs.skip = rs.skip.saturating_add(skip_frames);
            }
            GgrsEvent::DesyncDetected { frame, local_checksum, remote_checksum, addr } => {
                error!(
                    "rollnet: DESYNC at frame {frame} with {addr:?}: local {local_checksum:x} remote {remote_checksum:x}"
                );
                if !rs.desynced {
                    rs.desynced = true;
                    let t = format!("Out of sync with {} from frame {frame}", name_of(world, addr));
                    log_net(world, t);
                }
            }
        }
    }

    let now = world.resource::<Time<Real>>().elapsed_secs_f64();
    let remotes = rs.humans.saturating_sub(1);
    let open = world.get_resource::<RollChannel>().is_some_and(|c| c.open);
    if open && (rs.desynced || !rs.gone.is_empty()) {
        world.resource_mut::<SessionBroken>().0 = true;
    }
    if !open && remotes > 0 && rs.gone.len() >= remotes {
        // Everyone else left: nothing to play for. Freeze, tell the
        // player, and go back to the menu shortly.
        let leave_at = *rs.leave_at.get_or_insert_with(|| {
            info!("rollnet: all opponents left — returning to menu");
            now + LEAVE_DELAY_S
        });
        let text = if remotes == 1 { "Opponent left the match" } else { "All opponents left the match" };
        world.insert_resource(NetNotice::new(text, now + LEAVE_DELAY_S + 4.0));
        if now >= leave_at {
            world.resource_mut::<NextState<AppState>>().set(AppState::MainMenu);
        }
        world.insert_non_send_resource(rs);
        return;
    }
    if !rs.interrupted.is_empty() {
        let t = format!("Connection interrupted - waiting for {}...", names_of(world, &rs.interrupted));
        world.insert_resource(NetNotice::new(&t, now + 0.5));
    } else if !rs.gone.is_empty() {
        let t = format!("{} left - their ship drifts", names_of(world, &rs.gone));
        world.insert_resource(NetNotice::new(&t, now + 0.5));
    }

    let step = rollback::SIM_DT.as_secs_f64();
    let dt = world.resource::<Time<Virtual>>().delta_secs_f64();
    rs.acc = (rs.acc + dt).min(step * 8.0);
    rs.stats.frames += 1;
    rs.stats.since += dt;

    let running = rs.sess.current_state() == SessionState::Running;
    if running {
        rs.waiting_since = None;
    } else {
        // Someone's match hasn't answered yet. Say who, and don't wait
        // forever: GGRS has no timeout for this.
        let since = *rs.waiting_since.get_or_insert(now);
        let missing: Vec<PeerId> = world
            .get_resource::<RollChannel>()
            .map(|c| c.remotes().into_iter().filter(|p| !rs.synced.contains(p)).collect())
            .unwrap_or_default();
        let who = names_of(world, &missing);
        if open && now - since > OPEN_GIVE_UP_S {
            world.resource_mut::<SessionBroken>().0 = true;
        } else if !open && now - since > SYNC_GIVE_UP_S {
            let t = format!("No answer from {who}: back to the lobby");
            world.insert_resource(NetNotice::new(&t, now + 6.0));
            log_net(world, t);
            world.resource_mut::<crate::netplay::LobbyRequest>().rejoin = true;
            world.resource_mut::<NextState<AppState>>().set(AppState::MainMenu);
        } else if now - since > 2.0 {
            world.insert_resource(NetNotice::new(&format!("Waiting for {who}..."), now + 0.5));
        }
    }
    let mut ran = 0;
    while rs.acc >= step && ran < 4 {
        rs.acc -= step;
        if !running {
            continue;
        }
        if rs.skip > 0 {
            rs.skip -= 1;
            continue;
        }
        let input = local_input(world, rs.local_handle);
        if let Err(e) = rs.sess.add_local_input(rs.local_handle, input) {
            warn!("rollnet: add_local_input: {e}");
            break;
        }
        match rs.sess.advance_frame() {
            Ok(requests) => handle_requests(world, &mut rs, requests),
            Err(GgrsError::PredictionThreshold) => {
                rs.stats.stalls += 1;
                break;
            }
            Err(e) => {
                warn!("rollnet: advance_frame: {e}");
                break;
            }
        }
        ran += 1;
    }

    // A dead entity can be removed for good once no snapshot we might
    // still load references it (physics islands in a snapshot can name
    // a body for a tick after it died). Snapshots older than the
    // confirmed frame are never loaded again.
    let confirmed = rs.sess.confirmed_frame().max(0) as u64;
    let oldest = world.resource::<SnapshotRing>().oldest_tick().unwrap_or(0);
    let mut safe = confirmed.min(oldest).saturating_sub(2);
    if let Some(snap) = &rs.rematch_snap {
        safe = safe.min(snap.tick.saturating_sub(2));
    }
    if safe > 0 {
        rollback::finalize_dead(world, safe);
    }
    rollback::restore_virtual_time(world);
    check_rematch(world, &mut rs);
    log_stats(&mut rs);
    world.insert_non_send_resource(rs);
}

fn handle_requests(world: &mut World, rs: &mut RollSession, requests: Vec<GgrsRequest<GgrsCfg>>) {
    let advances = requests
        .iter()
        .filter(|r| matches!(r, GgrsRequest::AdvanceFrame { .. }))
        .count();
    let mut loaded = false;
    let mut advanced = 0;
    let t0 = Instant::now();
    for req in requests {
        match req {
            GgrsRequest::SaveGameState { cell, frame } => {
                let snap = rollback::save_snapshot(world);
                let tick = snap.tick;
                if tick != frame as u64 {
                    warn!("rollnet: save frame {frame} but sim tick {tick}");
                }
                let checksum = crate::detcheck::sim_checksum(world);
                world.resource_mut::<SnapshotRing>().push(snap);
                cell.save(frame, Some(tick), Some(checksum as u128));
            }
            GgrsRequest::LoadGameState { cell, frame } => {
                let tick = cell.load().unwrap_or(frame as u64);
                let Some(snap) = world.resource_mut::<SnapshotRing>().take(tick) else {
                    error!("rollnet: no snapshot for tick {tick} (frame {frame})");
                    continue;
                };
                rollback::load_snapshot(world, &snap);
                world.resource_mut::<SnapshotRing>().push(snap);
                loaded = true;
                rs.stats.rollbacks += 1;
                rs.stats.max_rollback = rs.stats.max_rollback.max(advances.saturating_sub(1) as u32);
            }
            GgrsRequest::AdvanceFrame { inputs } => {
                advanced += 1;
                let resim = loaded && advanced < advances;
                {
                    let mut ri = world.resource_mut::<RollbackInputs>();
                    ri.prev = ri.cur;
                    for (i, (inp, status)) in inputs.iter().enumerate().take(4) {
                        ri.cur[i] = match status {
                            InputStatus::Disconnected => PlayerInput::default(),
                            _ => *inp,
                        };
                    }
                }
                world.resource_mut::<Resimulating>().0 = resim;
                rollback::run_sim_tick(world);
                world.resource_mut::<Resimulating>().0 = false;
                let tick = world.resource::<rollback::SimTick>().0;
                if world.resource::<RematchTick>().0 == Some(tick) {
                    rs.rematch_snap = Some(rollback::save_snapshot(world));
                }
                if resim {
                    rs.stats.resim_ticks += 1;
                } else {
                    rs.stats.ticks += 1;
                }
            }
        }
    }
    if loaded {
        rs.stats.rollback_ms += t0.elapsed().as_secs_f64() * 1000.0;
    }
}

/// Sim system: the first PostMatch tick on which every human's input
/// for that tick holds `FLAG_READY` becomes the rematch tick.
fn rematch_vote(
    phase: Res<crate::hud::MatchPhase>,
    inputs: Res<RollbackInputs>,
    chan: Res<RollChannel>,
    tick: Res<rollback::SimTick>,
    mut rematch: ResMut<RematchTick>,
) {
    if rematch.0.is_some() || *phase != crate::hud::MatchPhase::PostMatch {
        return;
    }
    let humans = chan.peers.len().min(4);
    if humans > 0 && (0..humans).all(|i| inputs.cur[i].flags & crate::input::FLAG_READY != 0) {
        rematch.0 = Some(tick.0);
    }
}

/// Once the rematch tick is confirmed (no rollback can undo it), restore
/// the snapshot taken at it and start the rematch with the class votes
/// from that tick's inputs. Every peer does this from the same state.
fn check_rematch(world: &mut World, rs: &mut RollSession) {
    if rs.rematch_sent {
        return;
    }
    let Some(at) = world.resource::<RematchTick>().0 else {
        return;
    };
    if (rs.sess.confirmed_frame().max(0) as u64) < at {
        return;
    }
    let Some(snap) = rs.rematch_snap.take().filter(|s| s.tick == at) else {
        error!("rollnet: rematch at tick {at} but no snapshot of it");
        return;
    };
    rollback::load_snapshot(world, &snap);
    rs.rematch_sent = true;
    let humans = rs.humans.min(4);
    let votes: Vec<u8> = {
        let ri = world.resource::<RollbackInputs>();
        (0..humans).map(|i| ri.cur[i].class).collect()
    };
    let mut config = world.resource_mut::<crate::ship::MatchConfig>();
    // Fleet melee rematches with the same fleets; quick matches take
    // each human's ship vote.
    if !config.melee {
        for (i, vote) in votes.into_iter().enumerate() {
            config.set_single(i, crate::ship::class_from_index(vote));
        }
    }
    let sweep = world.get_resource::<crate::netplay::NetLaunchParams>().map(|p| p.ships.clone()).unwrap_or_default();
    let mut config = world.resource_mut::<crate::ship::MatchConfig>();
    if !sweep.is_empty() && !config.melee {
        // Test sweep: everyone moves on to the next ships in the list.
        let n = sweep.len();
        let slots = config.slot_count();
        let base = config.first(0).and_then(|c| sweep.iter().position(|k| *k == c)).unwrap_or(0) + slots;
        for i in 0..slots {
            config.set_single(i, sweep[(base + i) % n]);
        }
        info!("rollnet: sweep ships {:?}", (0..slots).map(|i| sweep[(base + i) % n]).collect::<Vec<_>>());
    }
    info!("rollnet: all players ready (confirmed at tick {at}) — rematch");
    world.resource_mut::<NextState<AppState>>().set(AppState::Resetting);
}

fn log_stats(rs: &mut RollSession) {
    if rs.stats.since < 2.0 {
        return;
    }
    let s = &rs.stats;
    let ping = rs
        .sess
        .remote_player_handles()
        .first()
        .and_then(|h| rs.sess.network_stats(*h).ok())
        .map(|n| n.ping)
        .unwrap_or(0);
    info!(
        "rollstat: fps={:.0} ticks={} rollbacks={} resim_ticks={} max_rollback={} stalls={} rollback_ms={:.1} ping={} frames_ahead={}",
        s.frames as f64 / s.since,
        s.ticks,
        s.rollbacks,
        s.resim_ticks,
        s.max_rollback,
        s.stalls,
        s.rollback_ms,
        ping,
        rs.sess.frames_ahead()
    );
    rs.stats = RollStats::default();
}
