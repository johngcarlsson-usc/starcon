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
    pub channel: Arc<Mutex<WebRtcChannel>>,
    /// All humans' peer ids, sorted; index = player handle = match slot.
    pub peers: Vec<PeerId>,
    pub local_handle: usize,
    pub netsim: NetSimConfig,
}

/// GGRS socket over the matchbox channel, with an optional outgoing
/// latency / jitter / loss simulator (`?netsim=`) for testing.
struct SimSocket {
    channel: Arc<Mutex<WebRtcChannel>>,
    sim: NetSimConfig,
    queue: Vec<(f64, PeerId, Box<[u8]>)>,
    epoch: Instant,
}

impl SimSocket {
    fn now_ms(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64() * 1000.0
    }
}

impl NonBlockingSocket<PeerId> for SimSocket {
    fn send_to(&mut self, msg: &Message, addr: &PeerId) {
        let Ok(bytes) = bincode::serde::encode_to_vec(msg, bincode::config::standard()) else {
            return;
        };
        if !self.sim.enabled() {
            self.channel.lock().unwrap().send(bytes.into_boxed_slice(), *addr);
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
                    self.channel.lock().unwrap().send(data, peer);
                } else {
                    i += 1;
                }
            }
        }
        let received = self.channel.lock().unwrap().receive();
        received
            .into_iter()
            .filter_map(|(peer, data)| {
                bincode::serde::decode_from_slice::<Message, _>(&data, bincode::config::standard())
                    .ok()
                    .map(|(m, _)| (peer, m))
            })
            .collect()
    }
}

/// The live GGRS session for the current match.
pub struct RollSession {
    sess: P2PSession<GgrsCfg>,
    local_handle: usize,
    humans: usize,
    acc: f64,
    skip: u32,
    /// Latest inputs GGRS reported as confirmed for every human.
    confirmed: [PlayerInput; 4],
    rematch_sent: bool,
    stats: RollStats,
    pub disconnected: bool,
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

pub struct RollnetPlugin;

impl Plugin for RollnetPlugin {
    fn build(&self, app: &mut App) {
        use crate::rollback::RollbackAppExt;
        app.init_resource::<RollbackInputs>()
            .init_resource::<Resimulating>()
            .rollback_resource::<RollbackInputs>()
            .add_systems(
                OnEnter(AppState::InMatch),
                start_session.after(crate::ship::spawn_match),
            )
            .add_observer(mute_resimulated_audio)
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

fn start_session(world: &mut World) {
    let Some(chan) = world.get_resource::<RollChannel>() else {
        return;
    };
    let humans = chan.peers.len();
    let local_handle = chan.local_handle;
    let socket = SimSocket {
        channel: chan.channel.clone(),
        sim: chan.netsim,
        queue: Vec::new(),
        epoch: Instant::now(),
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
    info!("rollnet: session started — {humans} humans, local handle {local_handle}");
    world.insert_non_send_resource(RollSession {
        sess,
        local_handle,
        humans,
        acc: 0.0,
        skip: 0,
        confirmed: [PlayerInput::default(); 4],
        rematch_sent: false,
        stats: RollStats::default(),
        disconnected: false,
    });
    world.insert_resource(rollback::RollbackActive);
    world.insert_resource(RollbackInputs::default());
    world.resource_mut::<SnapshotRing>().snaps.clear();
    world.resource_mut::<SnapshotRing>().cap = MAX_PREDICTION + 3;
    // Park Bevy's own fixed-step loop: the session drives ticks.
    world
        .resource_mut::<Time<Fixed>>()
        .set_timestep(std::time::Duration::from_secs(3600));
}

fn end_session(world: &mut World) {
    if world.remove_non_send_resource::<RollSession>().is_some() {
        info!("rollnet: session ended");
    }
    world.remove_resource::<rollback::RollbackActive>();
    world
        .resource_mut::<Time<Fixed>>()
        .set_timestep(rollback::SIM_DT);
}

fn leave_online(world: &mut World) {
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
            GgrsEvent::Synchronized { addr } => info!("rollnet: synchronized with {addr:?}"),
            GgrsEvent::Disconnected { addr } => {
                warn!("rollnet: peer {addr:?} disconnected");
                rs.disconnected = true;
            }
            GgrsEvent::NetworkInterrupted { addr, disconnect_timeout } => {
                warn!("rollnet: network interrupted with {addr:?} (timeout {disconnect_timeout} ms)")
            }
            GgrsEvent::NetworkResumed { addr } => info!("rollnet: network resumed with {addr:?}"),
            GgrsEvent::WaitRecommendation { skip_frames } => {
                rs.skip = rs.skip.saturating_add(skip_frames);
            }
            GgrsEvent::DesyncDetected { frame, local_checksum, remote_checksum, addr } => {
                error!(
                    "rollnet: DESYNC at frame {frame} with {addr:?}: local {local_checksum:x} remote {remote_checksum:x}"
                );
            }
        }
    }

    let step = rollback::SIM_DT.as_secs_f64();
    let dt = world.resource::<Time<Virtual>>().delta_secs_f64();
    rs.acc = (rs.acc + dt).min(step * 8.0);
    rs.stats.frames += 1;
    rs.stats.since += dt;

    let running = rs.sess.current_state() == SessionState::Running;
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
    let safe = confirmed.min(oldest).saturating_sub(2);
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
                if inputs.iter().all(|(_, s)| *s == InputStatus::Confirmed) {
                    for (i, (inp, _)) in inputs.iter().enumerate().take(4) {
                        rs.confirmed[i] = *inp;
                    }
                }
                world.resource_mut::<Resimulating>().0 = resim;
                rollback::run_sim_tick(world);
                world.resource_mut::<Resimulating>().0 = false;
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

/// Rematch once every human's CONFIRMED input holds `FLAG_READY`, with
/// each human's confirmed class vote. Confirmed inputs are identical on
/// all peers, so everyone makes the same decision.
fn check_rematch(world: &mut World, rs: &mut RollSession) {
    if rs.rematch_sent || *world.resource::<crate::hud::MatchPhase>() != crate::hud::MatchPhase::PostMatch {
        return;
    }
    let humans = rs.humans.min(4);
    if humans == 0 || !(0..humans).all(|i| rs.confirmed[i].flags & crate::input::FLAG_READY != 0) {
        return;
    }
    rs.rematch_sent = true;
    let votes: Vec<u8> = (0..humans).map(|i| rs.confirmed[i].class).collect();
    let mut config = world.resource_mut::<crate::ship::MatchConfig>();
    for (i, vote) in votes.into_iter().enumerate() {
        config.set_single(i, crate::ship::class_from_index(vote));
    }
    info!("rollnet: all players ready (confirmed) — rematch");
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
