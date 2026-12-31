//! The online lobby: who is here, who can reach whom, and a start that
//! either happens for everyone or for no one.
//!
//! Everyone who opens "Online" with the same room code (or none: the
//! public room) lands in one open room; there is nothing to agree on
//! first. Every player tells the others twice a second who they are, which
//! build they run and which players they are linked to ([`Presence`]), so
//! each screen shows the whole picture, including a broken link between two
//! *other* players.
//!
//! The host is whoever has been in the room longest. The host picks the
//! mode and AI count; their arena and steering apply to the match. Only
//! players who are all linked to each other can start ([`eligible`]).
//! Starting is two-phase: the host proposes a [`Plan`], every member checks
//! its own links and accepts, and only then does the host say go.
//!
//! A link that doesn't come up is retried by the player who joined later,
//! by rejoining the room, using the other relay every second time.
//!
//! After the start the same messages keep flowing (`stay_in_touch`): people
//! who arrive late see "In a match", and if someone vanishes while ships
//! are being picked, the rest return to the lobby instead of waiting
//! forever. Everything notable goes to [`NetLog`], which the lobby shows
//! and "Copy report" copies.
//!
//! Lobby messages use WebRTC channel 1 (reliable); channel 0 belongs to
//! the match (`rollnet::Mux`).

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy_matchbox::matchbox_socket::diag;
use bevy_matchbox::prelude::*;
use serde::{Deserialize, Serialize};

use crate::netplay::{self, IceOverride, LobbyRequest, NetLaunchParams, SignalingOverride, MAX_PLAYERS};
use crate::ui_theme as th;
use crate::AppState;

pub mod battle;

/// Which build this is. Different builds can't play together (they would
/// simulate differently), so the lobby says so instead of letting them.
pub const BUILD: &str = match option_env!("GITHUB_SHA") {
    Some(s) => s,
    None => "dev",
};

const HELLO_EVERY_S: f64 = 0.5;
/// A linked player who hasn't said anything for this long is not ready
/// (usually a hidden browser tab: browsers pause those).
const QUIET_S: f64 = 5.0;
/// How long to wait for the relay login before connecting without it.
const RELAY_WAIT_S: f64 = 3.0;
/// How long a link may take before the later player rejoins, per try.
const LINK_PATIENCE_S: [f64; 3] = [20.0, 30.0, 45.0];
/// How long everyone has to accept a start.
const START_TIMEOUT_S: f64 = 8.0;
/// Silence after which a player is given up on while ships are picked.
const PREGAME_LOST_S: f64 = 25.0;
const ROWS: usize = 6;
const LOG_LINES: usize = 5;

pub const MODES: [&str; 3] = ["Quick match", "Fleet melee", "Co-op heist"];
const MODE_MELEE: u8 = 1;
const MODE_HEIST: u8 = 2;
const MODE_BATTLE: u8 = 3;

// ---------------------------------------------------------------- protocol

/// Bump when [`Msg`] changes shape. Unreadable messages show up as a
/// version mismatch.
const PROTO: &[u8] = b"SLB2";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Presence {
    pub build: String,
    pub name: String,
    /// Time in the room: the longest-present player hosts.
    pub age_ms: u32,
    pub in_match: bool,
    pub mode: u8,
    pub ai: u8,
    /// Everyone this player is linked to: id, name, time in the room.
    pub links: Vec<(PeerId, String, u32)>,
    /// The open battle they are in.
    pub battle: Option<battle::BattleInfo>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Plan {
    pub id: u32,
    /// Index = player slot. Sorted, or in an open battle in order of arrival.
    pub members: Vec<PeerId>,
    pub mode: u8,
    pub ai: u8,
    pub canon_arena: bool,
    /// Difficulty of the AI ships (`AiDifficulty::key`).
    pub ai_level: u8,
    /// `ship::steering_key`.
    pub steering: u8,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
enum Msg {
    Hello(Presence),
    Start(Plan),
    /// Reply to `Start`; an empty reason means yes.
    Answer { id: u32, refuse: String },
    Go(u32),
    Cancel(u32),
    /// Open battle: everyone accepted, go on from here.
    Enter { id: u32, epoch: u32, seats: Vec<battle::Seat> },
}

fn encode(m: &Msg) -> Box<[u8]> {
    let mut v = PROTO.to_vec();
    let _ = bincode::serde::encode_into_std_write(m, &mut v, bincode::config::standard());
    v.into_boxed_slice()
}

fn decode(b: &[u8]) -> Option<Msg> {
    let body = b.strip_prefix(PROTO)?;
    bincode::serde::decode_from_slice(body, bincode::config::standard()).ok().map(|(m, _)| m)
}

/// What the start rule needs to know about one player.
#[derive(Clone, Debug)]
pub struct Seat {
    pub id: PeerId,
    pub age_ms: u32,
    /// Same build, in the lobby, and heard from recently.
    pub ready: bool,
    pub links: Vec<PeerId>,
}

/// Who would be in the match if it started now, host first: from the
/// longest-present player down, everyone linked both ways to all those
/// already in. `me` is always counted as ready.
pub fn eligible(me: PeerId, seats: &[Seat]) -> Vec<PeerId> {
    let linked = |a: &Seat, b: &Seat| a.links.contains(&b.id) && b.links.contains(&a.id);
    let Some(mine) = seats.iter().find(|s| s.id == me) else { return Vec::new() };
    let mut order: Vec<&Seat> = seats.iter().filter(|s| s.id == me || (s.ready && linked(s, mine))).collect();
    order.sort_by_key(|s| (std::cmp::Reverse(s.age_ms), s.id));
    let mut team: Vec<&Seat> = Vec::new();
    for s in order {
        if team.len() < MAX_PLAYERS && team.iter().all(|t| linked(s, t)) {
            team.push(s);
        }
    }
    team.iter().map(|s| s.id).collect()
}

// --------------------------------------------------------------- resources

/// Connection history, kept across lobby visits and matches.
#[derive(Resource, Default)]
pub struct NetLog(pub Vec<(f64, String)>);

impl NetLog {
    pub fn add(&mut self, now: f64, text: impl Into<String>) {
        let text = text.into();
        info!("lobby: {text}");
        self.0.push((now, text));
        if self.0.len() > 300 {
            self.0.drain(..100);
        }
    }
}

struct Remote {
    first_seen: f64,
    heard_at: f64,
    hello: Option<Presence>,
    wrong_version: bool,
    linked: bool,
    ice: String,
    /// They joined before us, so we are the one who retries.
    we_retry: bool,
}

struct Pending {
    plan: Plan,
    at: f64,
    /// Accepted so far (host only).
    accepted: Vec<PeerId>,
    /// We proposed it.
    ours: bool,
}

#[derive(Resource)]
pub struct Lobby {
    pub name: String,
    mode: u8,
    ai: u8,
    /// Waiting to open the socket since then.
    open_since: Option<f64>,
    opened_at: f64,
    my_id: Option<PeerId>,
    id_at: f64,
    failed: bool,
    remotes: BTreeMap<PeerId, Remote>,
    /// Rejoins made because of a link that didn't come up.
    tries: usize,
    gave_up: bool,
    pending: Option<Pending>,
    last_hello: f64,
    /// Start by itself with this many humans (`?join=1&humans=N`).
    auto_humans: Option<usize>,
    relay: &'static str,
    /// Players in the current match, and when each was last heard.
    contact: BTreeMap<PeerId, f64>,
}

impl Default for Lobby {
    fn default() -> Self {
        Self {
            name: load_name(),
            mode: 0,
            ai: 0,
            open_since: None,
            opened_at: 0.0,
            my_id: None,
            id_at: 0.0,
            failed: false,
            remotes: BTreeMap::new(),
            tries: 0,
            gave_up: false,
            pending: None,
            last_hello: 0.0,
            auto_humans: None,
            relay: "",
            contact: BTreeMap::new(),
        }
    }
}

impl Lobby {
    fn age_ms(&self, now: f64) -> u32 {
        ((now - self.id_at).max(0.0) * 1000.0) as u32
    }

    pub fn name_of(&self, id: PeerId) -> String {
        if Some(id) == self.my_id {
            return self.name.clone();
        }
        if let Some(h) = self.remotes.get(&id).and_then(|r| r.hello.as_ref()) {
            return h.name.clone();
        }
        // Not linked to us, but maybe to someone who is.
        self.remotes
            .values()
            .filter(|r| r.linked)
            .filter_map(|r| r.hello.as_ref())
            .flat_map(|h| h.links.iter())
            .find(|l| l.0 == id)
            .map(|l| l.1.clone())
            .unwrap_or_else(|| format!("Player {}", &id.0.to_string()[..4]))
    }

    fn links(&self) -> Vec<(PeerId, String, u32)> {
        self.remotes
            .iter()
            .filter(|(_, r)| r.linked)
            .map(|(id, r)| (*id, self.name_of(*id), r.hello.as_ref().map_or(0, |h| h.age_ms)))
            .collect()
    }

    fn presence(&self, now: f64, in_match: bool) -> Presence {
        Presence {
            build: BUILD.into(),
            name: self.name.clone(),
            age_ms: self.age_ms(now),
            in_match,
            mode: self.mode,
            ai: self.ai,
            links: self.links(),
            battle: None,
        }
    }

    fn team(&self, now: f64) -> Vec<PeerId> {
        let Some(me) = self.my_id else { return Vec::new() };
        let mut seats = vec![Seat {
            id: me,
            age_ms: self.age_ms(now),
            ready: true,
            links: self.links().iter().map(|l| l.0).collect(),
        }];
        for (id, r) in &self.remotes {
            let Some(h) = r.hello.as_ref().filter(|_| r.linked) else { continue };
            seats.push(Seat {
                id: *id,
                age_ms: h.age_ms,
                ready: h.build == BUILD && !h.in_match && now - r.heard_at < QUIET_S,
                links: h.links.iter().map(|l| l.0).collect(),
            });
        }
        eligible(me, &seats)
    }

    /// Forget the room and open a fresh socket.
    fn reopen(&mut self, now: f64) {
        self.open_since = Some(now);
        self.my_id = None;
        self.failed = false;
        self.remotes.clear();
        self.pending = None;
    }

    /// One line saying how `id` is doing, and whether that is good.
    fn status_of(&self, id: PeerId, now: f64) -> (String, Color) {
        let Some(r) = self.remotes.get(&id) else {
            return ("Not linked to you".into(), th::AMBER);
        };
        let waited = now - r.first_seen;
        if !r.linked {
            let what = match r.ice.as_str() {
                "failed" | "disconnected" => "Link failed",
                _ if waited > 60.0 => "Not answering (left?)",
                _ => "Connecting...",
            };
            return (format!("{what} {waited:.0}s"), th::AMBER);
        }
        if r.wrong_version || r.hello.as_ref().is_some_and(|h| h.build != BUILD) {
            return ("Different version: both reload the page".into(), th::AMBER);
        }
        if now - r.heard_at > QUIET_S {
            return (format!("Silent for {:.0}s (tab hidden?)", now - r.heard_at), th::AMBER);
        }
        let Some(h) = &r.hello else { return ("Linked, saying hello...".into(), th::TEXT_DIM) };
        if h.in_match {
            return ("In a match".into(), th::TEXT_DIM);
        }
        // Someone we are linked to that they are not.
        for (other, o) in &self.remotes {
            if *other != id && o.linked && !h.links.iter().any(|l| l.0 == *other) {
                return (format!("Can't reach {} yet", self.name_of(*other)), th::AMBER);
            }
        }
        ("Ready".into(), Color::srgb(0.45, 0.95, 0.55))
    }
}

// ----------------------------------------------------------------- plugin

pub struct NetLobbyPlugin;

impl Plugin for NetLobbyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Lobby>()
            .init_resource::<NetLog>()
            .add_systems(OnEnter(AppState::LobbyOnline), (enter_lobby, spawn_ui.run_if(not(battle::active))).chain())
            .add_systems(OnExit(AppState::LobbyOnline), despawn_ui)
            .add_systems(
                Update,
                (
                    open_when_ready,
                    (buttons, lobby_tick, update_ui).chain().run_if(not(battle::active)),
                )
                    .chain()
                    .run_if(in_state(AppState::LobbyOnline)),
            )
            .add_systems(
                Update,
                stay_in_touch
                    .run_if(not(in_state(AppState::LobbyOnline)))
                    .run_if(not(battle::active))
                    .run_if(resource_exists::<crate::rollnet::RollChannel>)
                    .run_if(resource_exists::<MatchboxSocket>),
            );
        battle::build(app);
    }
}

fn enter_lobby(
    mut lobby: ResMut<Lobby>,
    mut launch: ResMut<NetLaunchParams>,
    mut req: ResMut<LobbyRequest>,
    mut open_battle: ResMut<battle::Battle>,
    time: Res<Time<Real>>,
    signal: Res<SignalingOverride>,
    ice: Res<IceOverride>,
) {
    let now = time.elapsed_secs_f64();
    lobby.mode = if req.heist {
        MODE_HEIST
    } else if req.melee {
        MODE_MELEE
    } else {
        0
    };
    open_battle.code = req.battle.take();
    lobby.tries = 0;
    lobby.gave_up = false;
    lobby.auto_humans = None;
    if launch.join {
        // An invite link: join once per page load.
        launch.join = false;
        lobby.ai = launch.ai.unwrap_or(0) as u8;
        lobby.auto_humans = launch.humans;
    }
    // Relay logins expire; a page that sat open needs a new one.
    netplay::refresh_relay(&signal, &ice);
    lobby.reopen(now);
}

/// Open the socket once the relay login is in (or didn't come in time).
fn open_when_ready(
    mut commands: Commands,
    mut lobby: ResMut<Lobby>,
    mut log: ResMut<NetLog>,
    time: Res<Time<Real>>,
    launch: Res<NetLaunchParams>,
    signal: Res<SignalingOverride>,
    ice: Res<IceOverride>,
    open_battle: Res<battle::Battle>,
) {
    let now = time.elapsed_secs_f64();
    let Some(since) = lobby.open_since else { return };
    if !netplay::relay_settled(&ice) && now - since < RELAY_WAIT_S {
        return;
    }
    lobby.open_since = None;
    lobby.opened_at = now;
    diag::reset();
    let (socket, relay) = netplay::open_room(&signal, &ice, &launch, open_battle.code.as_deref(), lobby.tries % 2 == 1);
    commands.insert_resource(socket);
    lobby.relay = relay;
    let room = match (&open_battle.code, &launch.room) {
        (Some(c), _) => format!("battle {c}"),
        (_, Some(r)) => format!("room {r}"),
        _ => "the public room".to_string(),
    };
    log.add(now, format!("Joining {room} (relay: {relay})"));
}

fn send(socket: &mut MatchboxSocket, to: impl IntoIterator<Item = PeerId>, msg: &Msg) {
    let bytes = encode(msg);
    if let Ok(ch) = socket.get_channel_mut(1) {
        for p in to {
            let _ = ch.try_send(bytes.clone(), p);
        }
    }
}

fn receive(socket: &mut MatchboxSocket) -> Vec<(PeerId, Option<Msg>)> {
    match socket.get_channel_mut(1) {
        Ok(ch) => ch.receive().into_iter().map(|(p, b)| (p, decode(&b))).collect(),
        Err(_) => Vec::new(),
    }
}

/// Take in a hello, logging what's new about that player.
fn hear(lobby: &mut Lobby, log: &mut NetLog, now: f64, from: PeerId, msg: Option<&Presence>) {
    let Some(r) = lobby.remotes.get_mut(&from) else { return };
    r.heard_at = now;
    let Some(p) = msg else {
        if !r.wrong_version {
            r.wrong_version = true;
            log.add(now, "A player here runs a different version of the game");
        }
        return;
    };
    let mut p = p.clone();
    p.name = clean_name(&p.name);
    if r.hello.is_none() {
        log.add(now, format!("{} joined ({:.0}s to link)", p.name, now - r.first_seen));
        if p.build != BUILD {
            log.add(now, format!("{} runs a different version: both reload the page", p.name));
        }
    }
    r.hello = Some(p);
}

/// Bring the list of players up to date with the connection layer.
fn sync_links(lobby: &mut Lobby, log: &mut NetLog, now: f64, d: &diag::Diag) {
    // Links: everything the connection layer knows about, up or not.
    for (id, l) in &d.peers {
        let r = lobby.remotes.entry(*id).or_insert_with(|| {
            Remote { first_seen: now, heard_at: now, hello: None, wrong_version: false, linked: false, ice: String::new(), we_retry: l.we_joined_later }
        });
        if l.open && !r.linked {
            r.heard_at = now;
        }
        r.linked = l.open;
        r.ice = l.ice.clone();
    }
    let gone: Vec<PeerId> = lobby.remotes.keys().filter(|id| !d.peers.contains_key(id)).copied().collect();
    for id in gone {
        let linked = lobby.remotes[&id].linked || lobby.remotes[&id].hello.is_some();
        if linked {
            let n = lobby.name_of(id);
            log.add(now, format!("{n} left"));
        }
        lobby.remotes.remove(&id);
    }
}

#[allow(clippy::too_many_arguments)]
fn lobby_tick(
    mut commands: Commands,
    socket: Option<ResMut<MatchboxSocket>>,
    mut lobby: ResMut<Lobby>,
    mut log: ResMut<NetLog>,
    time: Res<Time<Real>>,
    mut handoff: netplay::Handoff,
) {
    let now = time.elapsed_secs_f64();
    let lobby = &mut *lobby;
    if lobby.open_since.is_some() {
        return;
    }
    let Some(mut socket) = socket else { return };

    // The lobby server can't be reached, or was lost: keep trying.
    let d = diag::snapshot();
    let closed = socket.try_update_peers().is_err();
    if closed || d.signaling_lost {
        if !lobby.failed {
            lobby.failed = true;
            lobby.opened_at = now;
            log.add(now, if d.signaling_up { "Lost the lobby server, rejoining" } else { "Can't reach the lobby server, trying again" });
        } else if now - lobby.opened_at > 3.0 {
            commands.remove_resource::<MatchboxSocket>();
            lobby.reopen(now);
        }
        return;
    }
    if lobby.my_id.is_none() {
        let Some(id) = socket.id() else { return };
        lobby.my_id = Some(id);
        lobby.id_at = now;
        log.add(now, "In the room");
    }

    sync_links(lobby, &mut log, now, &d);

    let mut begin: Option<Plan> = None;
    for (from, msg) in receive(&mut socket) {
        match msg {
            None => hear(lobby, &mut log, now, from, None),
            Some(Msg::Hello(p)) => hear(lobby, &mut log, now, from, Some(&p)),
            Some(Msg::Start(plan)) => {
                let missing = plan
                    .members
                    .iter()
                    .find(|m| Some(**m) != lobby.my_id && !lobby.remotes.get(m).is_some_and(|r| r.linked));
                let refuse = if lobby.pending.is_some() {
                    "is already starting another match".to_string()
                } else if let Some(m) = missing {
                    format!("can't reach {}", lobby.name_of(*m))
                } else {
                    String::new()
                };
                if refuse.is_empty() {
                    log.add(now, format!("{} is starting the match", lobby.name_of(from)));
                    lobby.pending = Some(Pending { plan: plan.clone(), at: now, accepted: Vec::new(), ours: false });
                }
                send(&mut socket, [from], &Msg::Answer { id: plan.id, refuse });
            }
            Some(Msg::Enter { .. }) => {}
            Some(Msg::Answer { id, refuse }) => {
                let Some(p) = lobby.pending.as_mut().filter(|p| p.ours && p.plan.id == id) else { continue };
                if refuse.is_empty() {
                    if !p.accepted.contains(&from) {
                        p.accepted.push(from);
                    }
                } else {
                    let to = p.plan.members.clone();
                    lobby.pending = None;
                    let me = lobby.my_id;
                    send(&mut socket, to.into_iter().filter(|m| Some(*m) != me), &Msg::Cancel(id));
                    log.add(now, format!("Start cancelled: {} {refuse}", lobby.name_of(from)));
                }
            }
            Some(Msg::Go(id)) => {
                if lobby.pending.as_ref().is_some_and(|p| !p.ours && p.plan.id == id) {
                    begin = lobby.pending.take().map(|p| p.plan);
                }
            }
            Some(Msg::Cancel(id)) => {
                if lobby.pending.as_ref().is_some_and(|p| !p.ours && p.plan.id == id) {
                    lobby.pending = None;
                    log.add(now, "The start was cancelled");
                }
            }
        }
    }

    // The host says go once everyone accepted; a start nobody finishes is
    // called off.
    if let Some(p) = &lobby.pending {
        let others: Vec<PeerId> = p.plan.members.iter().copied().filter(|m| Some(*m) != lobby.my_id).collect();
        if p.ours && others.iter().all(|m| p.accepted.contains(m)) {
            send(&mut socket, others, &Msg::Go(p.plan.id));
            begin = lobby.pending.take().map(|p| p.plan);
        } else if now - p.at > START_TIMEOUT_S + if p.ours { 0.0 } else { 3.0 } {
            if p.ours {
                let silent: Vec<String> =
                    others.iter().filter(|m| !p.accepted.contains(m)).map(|m| lobby.name_of(*m)).collect();
                send(&mut socket, others, &Msg::Cancel(p.plan.id));
                log.add(now, format!("Start cancelled: no answer from {}", silent.join(", ")));
            } else {
                log.add(now, "The start was called off (no go from the host)");
            }
            lobby.pending = None;
        }
    }

    if let Some(plan) = begin {
        let me = lobby.my_id.expect("in the room");
        let names: Vec<String> = plan.members.iter().map(|m| lobby.name_of(*m)).collect();
        // Tell anyone left behind right away.
        let bye = Msg::Hello(lobby.presence(now, true));
        let all: Vec<PeerId> = lobby.links().iter().map(|l| l.0).collect();
        send(&mut socket, all, &bye);
        lobby.contact = plan.members.iter().filter(|m| **m != me).map(|m| (*m, now)).collect();
        lobby.auto_humans = None;
        log.add(now, format!("Match started: {}", names.join(", ")));
        if let Err(e) = handoff.begin(&mut commands, &mut socket, &plan, names, me) {
            log.add(now, format!("Couldn't start: {e}"));
            lobby.reopen(now);
        }
        return;
    }

    let team = lobby.team(now);
    // Follow the host's choices, so they survive the host leaving.
    if let Some(h) = team.first().and_then(|h| lobby.remotes.get(h)).and_then(|r| r.hello.as_ref()) {
        (lobby.mode, lobby.ai) = (h.mode.min(2), h.ai.min(MAX_PLAYERS as u8 - 1));
    }
    if lobby.auto_humans.is_some_and(|n| team.len() >= n.max(1)) && team.first() == lobby.my_id.as_ref() {
        propose(lobby, &mut socket, &mut log, now, &handoff);
    }

    if now - lobby.last_hello >= HELLO_EVERY_S {
        lobby.last_hello = now;
        let hello = Msg::Hello(lobby.presence(now, false));
        let to: Vec<PeerId> = lobby.links().iter().map(|l| l.0).collect();
        send(&mut socket, to, &hello);
    }

    retry_links(lobby, &mut commands, &mut log, now);
}

/// Host: ask everyone who can play to start.
fn propose(lobby: &mut Lobby, socket: &mut MatchboxSocket, log: &mut NetLog, now: f64, handoff: &netplay::Handoff) {
    let mut members = lobby.team(now);
    if lobby.pending.is_some() || members.first() != lobby.my_id.as_ref() {
        return;
    }
    let ai = if lobby.mode == MODE_HEIST { 0 } else { (lobby.ai as usize).min(MAX_PLAYERS - members.len()) };
    if members.len() + ai < 2 && lobby.mode != MODE_HEIST {
        return;
    }
    members.sort();
    let (canon_arena, steering, ai_level) = handoff.my_rules();
    let plan = Plan { id: fastrand::u32(..), members, mode: lobby.mode, ai: ai as u8, ai_level, canon_arena, steering };
    log.add(now, format!("Starting with {} player(s)", plan.members.len()));
    let me = lobby.my_id;
    send(socket, plan.members.iter().copied().filter(|m| Some(*m) != me), &Msg::Start(plan.clone()));
    lobby.pending = Some(Pending { plan, at: now, accepted: Vec::new(), ours: true });
}

/// A link that hasn't come up in time: whoever joined later rejoins the
/// room, which makes both sides start over.
fn retry_links(lobby: &mut Lobby, commands: &mut Commands, log: &mut NetLog, now: f64) {
    if lobby.pending.is_some() || lobby.gave_up {
        return;
    }
    let my_age = lobby.age_ms(now);
    let patience = LINK_PATIENCE_S[lobby.tries.min(LINK_PATIENCE_S.len() - 1)];
    let mut stuck = lobby
        .remotes
        .iter()
        .find(|(_, r)| !r.linked && r.we_retry && now - r.first_seen > patience)
        .map(|(id, _)| *id);
    // Players others are linked to but who never showed up here.
    if stuck.is_none() && now - lobby.id_at > patience {
        stuck = lobby
            .remotes
            .values()
            .filter(|r| r.linked)
            .filter_map(|r| r.hello.as_ref())
            .flat_map(|h| h.links.iter())
            .find(|l| Some(l.0) != lobby.my_id && !lobby.remotes.contains_key(&l.0) && l.2 > my_age)
            .map(|l| l.0);
    }
    let Some(id) = stuck else { return };
    let who = lobby.name_of(id);
    let ice = lobby.remotes.get(&id).map_or("never offered".to_string(), |r| r.ice.clone());
    if lobby.tries >= LINK_PATIENCE_S.len() {
        lobby.gave_up = true;
        log.add(now, format!("Couldn't link you to {who} ({ice}). A VPN or strict network can block this: try another network"));
        return;
    }
    lobby.tries += 1;
    log.add(now, format!("No link to {who} ({ice}), rejoining: try {}", lobby.tries));
    commands.remove_resource::<MatchboxSocket>();
    lobby.reopen(now);
}

/// Outside the lobby, with a match on: answer lobby messages, and give up
/// on the match if someone disappears before it begins.
fn stay_in_touch(
    mut socket: ResMut<MatchboxSocket>,
    mut commands: Commands,
    mut lobby: ResMut<Lobby>,
    mut log: ResMut<NetLog>,
    mut req: ResMut<LobbyRequest>,
    time: Res<Time<Real>>,
    state: Res<State<AppState>>,
    mut next: ResMut<NextState<AppState>>,
) {
    let now = time.elapsed_secs_f64();
    let lobby = &mut *lobby;
    let _ = socket.try_update_peers();
    for (from, msg) in receive(&mut socket) {
        if let Some(t) = lobby.contact.get_mut(&from) {
            *t = now;
        }
        if let Some(Msg::Start(plan)) = msg {
            send(&mut socket, [from], &Msg::Answer { id: plan.id, refuse: "is in a match".into() });
        }
    }
    let up: Vec<PeerId> = diag::snapshot().peers.iter().filter(|(_, l)| l.open).map(|(id, _)| *id).collect();
    if now - lobby.last_hello >= 1.0 {
        lobby.last_hello = now;
        let hello = Msg::Hello(lobby.presence(now, true));
        let mut to = up.clone();
        to.extend(lobby.contact.keys().filter(|id| !up.contains(id)));
        send(&mut socket, to, &hello);
    }
    if !matches!(state.get(), AppState::ShipSelect | AppState::TeamSelect) {
        return;
    }
    let lost = lobby
        .contact
        .iter()
        .find(|(id, t)| now - **t > if up.contains(id) { PREGAME_LOST_S } else { 5.0 })
        .map(|(id, _)| *id);
    if let Some(id) = lost {
        let text = format!("{} dropped out: back to the lobby", lobby.name_of(id));
        log.add(now, text.clone());
        commands.insert_resource(crate::rollnet::NetNotice::new(&text, now + 6.0));
        req.rejoin = true;
        next.set(AppState::MainMenu);
    }
}

// --------------------------------------------------------------------- UI

#[derive(Component)]
struct LobbyUi;

#[derive(Component, Clone, Copy)]
enum Label {
    Room,
    You,
    Name(usize),
    Status(usize),
    Mode,
    Ai,
    Start,
    Hint,
    Log(usize),
}

#[derive(Component, Clone, Copy)]
enum Act {
    NewRoom,
    EnterCode,
    CopyInvite,
    Rename,
    Mode,
    AiLess,
    AiMore,
    Start,
    Reconnect,
    CopyReport,
    Back,
}

fn despawn_ui(mut commands: Commands, q: Query<Entity, With<LobbyUi>>) {
    for e in &q {
        commands.entity(e).try_despawn();
    }
}

fn spawn_ui(mut commands: Commands, fonts: Res<th::UiFonts>, windows: Query<&Window>) {
    let portrait = th::is_portrait(&windows);
    // The panels must fit across a phone: 984 wide side by side, 590 stacked.
    let width = windows.single().map_or(1280.0, |w| w.width());
    let s = th::ui_scale(&windows).min(width / if portrait { 610.0 } else { 1004.0 });
    let px = |v: f32| Val::Px(v * s);
    let panel = |width: Val| {
        (
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(8.0),
                width,
                padding: UiRect::all(px(16.0)),
                border: UiRect::top(Val::Px(2.0)),
                border_radius: BorderRadius::all(px(10.0)),
                ..default()
            },
            BackgroundColor(th::PANEL),
            BorderColor::all(th::ACCENT),
        )
    };
    let label = |l: Label, font: TextFont, color: Color| (l, Text::new(""), font, TextColor(color));
    let row = || Node { column_gap: px(8.0), row_gap: px(8.0), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, ..default() };
    let (h, f) = (38.0 * s, 16.0 * s);
    commands
        .spawn((
            LobbyUi,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: px(12.0),
                ..default()
            },
            BackgroundColor(th::SCREEN_BG),
        ))
        .with_children(|root| {
            root.spawn((Text::new("ONLINE LOBBY"), fonts.display(34.0 * s), TextColor(th::TEXT)));
            root.spawn(Node {
                flex_direction: if portrait { FlexDirection::Column } else { FlexDirection::Row },
                align_items: AlignItems::Stretch,
                column_gap: px(14.0),
                row_gap: px(10.0),
                ..default()
            })
            .with_children(|cols| {
                cols.spawn(panel(px(590.0))).with_children(|p| {
                    p.spawn(label(Label::Room, fonts.bold(20.0 * s), th::ACCENT));
                    p.spawn(label(Label::You, fonts.body(15.0 * s), th::TEXT_DIM));
                    for i in 0..ROWS {
                        p.spawn(Node { column_gap: px(10.0), min_height: px(24.0), ..default() }).with_children(|r| {
                            r.spawn((
                                label(Label::Name(i), fonts.bold(18.0 * s), th::TEXT),
                                Node { width: px(210.0), ..default() },
                            ));
                            r.spawn(label(Label::Status(i), fonts.body(16.0 * s), th::TEXT_DIM));
                        });
                    }
                    for i in 0..LOG_LINES {
                        p.spawn((label(Label::Log(i), fonts.body(13.0 * s), th::TEXT_FAINT), Node { max_width: px(555.0), ..default() }));
                    }
                });
                cols.spawn(panel(px(if portrait { 590.0 } else { 380.0 }))).with_children(|p| {
                    p.spawn(row()).with_children(|r| {
                        th::spawn_text_button(r, &fonts, Act::NewRoom, "Private room", th::ACCENT, Val::Auto, h, f);
                        th::spawn_text_button(r, &fonts, Act::EnterCode, "Enter code", th::ACCENT, Val::Auto, h, f);
                        th::spawn_text_button(r, &fonts, Act::CopyInvite, "Copy invite", th::ACCENT, Val::Auto, h, f);
                        th::spawn_text_button(r, &fonts, Act::Rename, "My name", th::ACCENT, Val::Auto, h, f);
                    });
                    p.spawn(row()).with_children(|r| {
                        th::spawn_text_button(r, &fonts, Act::Mode, "Mode", th::ACCENT, Val::Auto, h, f);
                        r.spawn(label(Label::Mode, fonts.bold(18.0 * s), th::TEXT));
                    });
                    p.spawn(row()).with_children(|r| {
                        th::spawn_text_button(r, &fonts, Act::AiLess, "-", th::ACCENT, px(40.0), h, f);
                        r.spawn(label(Label::Ai, fonts.bold(18.0 * s), th::TEXT));
                        th::spawn_text_button(r, &fonts, Act::AiMore, "+", th::ACCENT, px(40.0), h, f);
                    });
                    p.spawn((
                        th::glow_button_bundle(
                            th::GlowButton::new(th::AMBER),
                            Node {
                                height: px(50.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border: UiRect::all(Val::Px(1.5)),
                                border_radius: BorderRadius::all(px(8.0)),
                                ..default()
                            },
                        ),
                        Act::Start,
                    ))
                    .with_children(|b| {
                        b.spawn(label(Label::Start, fonts.bold(20.0 * s), th::TEXT));
                    });
                    p.spawn((label(Label::Hint, fonts.body(14.0 * s), th::AMBER), Node { min_height: px(38.0), ..default() }));
                    p.spawn(row()).with_children(|r| {
                        th::spawn_text_button(r, &fonts, Act::Reconnect, "Reconnect", th::ACCENT, Val::Auto, h, f);
                        th::spawn_text_button(r, &fonts, Act::CopyReport, "Copy report", th::ACCENT, Val::Auto, h, f);
                        th::spawn_text_button(r, &fonts, Act::Back, "Back", th::ACCENT, Val::Auto, h, f);
                    });
                });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn buttons(
    mut commands: Commands,
    interactions: Query<(&Interaction, &Act), Changed<Interaction>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut lobby: ResMut<Lobby>,
    mut log: ResMut<NetLog>,
    socket: Option<ResMut<MatchboxSocket>>,
    mut handoff: netplay::Handoff,
    time: Res<Time<Real>>,
) {
    let now = time.elapsed_secs_f64();
    let mut acts: Vec<Act> =
        interactions.iter().filter(|(i, _)| **i == Interaction::Pressed).map(|(_, a)| *a).collect();
    if keys.just_pressed(KeyCode::Escape) {
        acts.push(Act::Back);
    }
    if keys.just_pressed(KeyCode::Enter) {
        acts.push(Act::Start);
    }
    let lobby = &mut *lobby;
    let mut socket = socket;
    for act in acts {
        let hosting = lobby.team(now).first() == lobby.my_id.as_ref();
        let mut rejoin = false;
        match act {
            Act::NewRoom => {
                handoff.launch.room = Some(new_code(4));
                rejoin = true;
            }
            Act::EnterCode => {
                if let Some(code) = ask("Room code (leave empty for the public room):", handoff.launch.room.as_deref().unwrap_or("")) {
                    handoff.launch.set_room(&code);
                    rejoin = true;
                }
            }
            Act::CopyInvite => match invite_link(handoff.launch.room.as_deref()) {
                Some(link) => {
                    copy(&link);
                    log.add(now, format!("Invite copied: {link}"));
                }
                None => log.add(now, "Invite links only work in the browser version"),
            },
            Act::Rename => {
                if let Some(n) = ask("Your name:", &lobby.name) {
                    let n = clean_name(&n);
                    if !n.is_empty() {
                        save_name(&n);
                        lobby.name = n;
                    }
                }
            }
            Act::Mode if hosting => lobby.mode = (lobby.mode + 1) % 3,
            Act::AiLess if hosting => lobby.ai = lobby.ai.saturating_sub(1),
            Act::AiMore if hosting => lobby.ai = (lobby.ai + 1).min(MAX_PLAYERS as u8 - 1),
            Act::Start if hosting => {
                if let Some(s) = socket.as_mut() {
                    propose(lobby, s, &mut log, now, &handoff);
                }
            }
            Act::Mode | Act::AiLess | Act::AiMore | Act::Start => {}
            Act::Reconnect => rejoin = true,
            Act::CopyReport => {
                copy(&report(lobby, &log, handoff.launch.room.as_deref(), now));
                log.add(now, "Report copied: paste it to whoever is fixing this");
            }
            Act::Back => handoff.next.set(AppState::MainMenu),
        }
        if rejoin {
            lobby.tries = 0;
            lobby.gave_up = false;
            lobby.auto_humans = None;
            commands.remove_resource::<MatchboxSocket>();
            lobby.reopen(now);
        }
    }
}

fn update_ui(
    lobby: Res<Lobby>,
    log: Res<NetLog>,
    launch: Res<NetLaunchParams>,
    time: Res<Time<Real>>,
    mut labels: Query<(&Label, &mut Text, &mut TextColor)>,
) {
    let now = time.elapsed_secs_f64();
    let team = lobby.team(now);
    let host = team.first().copied();
    let hosting = lobby.my_id.is_some() && host == lobby.my_id;
    let ai = if lobby.mode == MODE_HEIST { 0 } else { (lobby.ai as usize).min(MAX_PLAYERS - team.len().clamp(1, MAX_PLAYERS)) };

    // Everyone, host's team first: us, players we have a link or a try
    // with, then players only others can see.
    let mut rows: Vec<(PeerId, String, Color)> = Vec::new();
    if let Some(me) = lobby.my_id {
        rows.push((me, "You".into(), th::ACCENT));
    }
    for id in lobby.remotes.keys() {
        let (t, c) = lobby.status_of(*id, now);
        rows.push((*id, t, c));
    }
    for r in lobby.remotes.values().filter(|r| r.linked) {
        for l in r.hello.iter().flat_map(|h| h.links.iter()) {
            if !rows.iter().any(|x| x.0 == l.0) {
                rows.push((l.0, "Here, but not linked to you".into(), th::AMBER));
            }
        }
    }
    let left_out: Vec<String> = rows
        .iter()
        .filter(|r| !team.contains(&r.0) && r.1 != "In a match")
        .map(|r| lobby.name_of(r.0))
        .collect();
    let host_name = host.map(|h| lobby.name_of(h)).unwrap_or_default();

    let start = if lobby.pending.is_some() {
        "Starting...".to_string()
    } else if !hosting {
        if lobby.my_id.is_none() { "Connecting...".into() } else { format!("Waiting for {host_name} to start") }
    } else if team.len() + ai < 2 && lobby.mode != MODE_HEIST {
        "Waiting for players".into()
    } else {
        format!("START: {} player{}{}", team.len(), if team.len() == 1 { "" } else { "s" }, if ai > 0 { format!(" + {ai} AI") } else { String::new() })
    };
    let hint = if lobby.my_id.is_none() {
        "Reaching the lobby server...".to_string()
    } else if !left_out.is_empty() {
        format!("Not ready yet: {}. Starting now leaves them out.", left_out.join(", "))
    } else if rows.len() == 1 {
        "Nobody else here yet. Friends must be in the same room.".into()
    } else {
        String::new()
    };

    for (label, mut text, mut color) in &mut labels {
        let mut tint = None;
        let t = match *label {
            Label::Room => match &launch.room {
                Some(r) => format!("ROOM {r}"),
                None => "PUBLIC ROOM".into(),
            },
            Label::You => format!("{} here    relay: {}    version {}", rows.len(), lobby.relay, &BUILD[..BUILD.len().min(7)]),
            Label::Name(i) => rows.get(i).map_or(String::new(), |r| {
                format!("{}{}", lobby.name_of(r.0), if Some(r.0) == host { "  (host)" } else { "" })
            }),
            Label::Status(i) => rows.get(i).map_or(String::new(), |r| {
                tint = Some(r.2);
                r.1.clone()
            }),
            Label::Mode => MODES[lobby.mode as usize % 3].into(),
            Label::Ai => format!("{ai} AI"),
            Label::Start => {
                tint = Some(if hosting { th::TEXT } else { th::TEXT_DIM });
                start.clone()
            }
            Label::Hint => hint.clone(),
            Label::Log(i) => {
                let from = log.0.len().saturating_sub(LOG_LINES);
                log.0.get(from + i).map_or(String::new(), |l| l.1.clone())
            }
        };
        if text.0 != t {
            text.0 = t;
        }
        if let Some(c) = tint.filter(|c| *c != color.0) {
            color.0 = c;
        }
    }
}

fn report(lobby: &Lobby, log: &NetLog, room: Option<&str>, now: f64) -> String {
    let mut out = format!(
        "Starcon lobby report\nversion {BUILD}\nroom {}\nme {}\nrelay {}\n\nPlayers now:\n",
        room.unwrap_or("(public)"),
        lobby.name,
        lobby.relay
    );
    for (id, r) in &lobby.remotes {
        out += &format!("- {}: {} (ice {}, open {})\n", lobby.name_of(*id), lobby.status_of(*id, now).0, r.ice, r.linked);
    }
    out += "\nHistory (seconds ago):\n";
    for (t, l) in &log.0 {
        out += &format!("{:>6.0}  {l}\n", now - t);
    }
    out
}

// ---------------------------------------------------------------- browser

/// A random room code without lookalike characters.
pub fn new_code(len: usize) -> String {
    const ABC: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    (0..len).map(|_| ABC[fastrand::usize(..ABC.len())] as char).collect()
}

fn clean_name(s: &str) -> String {
    let s: String = s.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(16).collect();
    s.trim().to_string()
}

fn load_name() -> String {
    let given = crate::physics::url_param("name").or_else(stored_name).map(|n| clean_name(&n)).filter(|n| !n.is_empty());
    given.unwrap_or_else(|| {
        let n = format!("Pilot {}", fastrand::u32(100..1000));
        save_name(&n);
        n
    })
}

#[cfg(target_arch = "wasm32")]
const NAME_KEY: &str = "starcon.name";

#[cfg(target_arch = "wasm32")]
fn stored_name() -> Option<String> {
    web_sys::window()?.local_storage().ok().flatten()?.get_item(NAME_KEY).ok().flatten()
}

#[cfg(target_arch = "wasm32")]
fn save_name(n: &str) {
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.set_item(NAME_KEY, n);
    }
}

/// The browser's own text box: works with phone keyboards too.
#[cfg(target_arch = "wasm32")]
fn ask(question: &str, current: &str) -> Option<String> {
    web_sys::window()?.prompt_with_message_and_default(question, current).ok().flatten()
}

#[cfg(target_arch = "wasm32")]
fn copy(text: &str) {
    let f = js_sys::Function::new_with_args(
        "t",
        "if (navigator.clipboard) navigator.clipboard.writeText(t).catch(() => window.prompt('Copy this:', t)); else window.prompt('Copy this:', t);",
    );
    let _ = f.call1(&wasm_bindgen::JsValue::NULL, &text.into());
}

#[cfg(target_arch = "wasm32")]
fn invite_link(room: Option<&str>) -> Option<String> {
    let href = web_sys::window()?.location().href().ok()?;
    let base = href.split(['?', '#']).next()?.to_string();
    Some(match room {
        Some(r) => format!("{base}?room={r}&join=1"),
        None => format!("{base}?join=1"),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn stored_name() -> Option<String> {
    None
}
#[cfg(not(target_arch = "wasm32"))]
fn save_name(_: &str) {}
#[cfg(not(target_arch = "wasm32"))]
fn ask(_: &str, _: &str) -> Option<String> {
    None
}
#[cfg(not(target_arch = "wasm32"))]
fn copy(text: &str) {
    info!("{text}");
}
#[cfg(not(target_arch = "wasm32"))]
fn invite_link(_: Option<&str>) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PeerId from a small number (its uuid is 16 bytes on the wire).
    fn id(n: u8) -> PeerId {
        let mut b = vec![16u8];
        b.extend([n; 16]);
        bincode::serde::decode_from_slice(&b, bincode::config::standard()).unwrap().0
    }
    fn seat(n: u8, age: u32, links: &[u8]) -> Seat {
        Seat { id: id(n), age_ms: age, ready: true, links: links.iter().map(|l| id(*l)).collect() }
    }

    #[test]
    fn lobby_systems_have_no_query_conflict() {
        let mut world = World::new();
        let mut sched = Schedule::default();
        sched.add_systems((enter_lobby, spawn_ui, buttons, open_when_ready, lobby_tick, update_ui, stay_in_touch));
        let _ = sched.initialize(&mut world);
    }

    #[test]
    fn full_mesh_starts_with_everyone_oldest_first() {
        let s = [seat(1, 10, &[2, 3]), seat(2, 30, &[1, 3]), seat(3, 20, &[1, 2])];
        for me in 1..=3 {
            assert_eq!(eligible(id(me), &s), vec![id(2), id(3), id(1)]);
        }
    }

    #[test]
    fn a_broken_pair_never_starts_together() {
        // 1 and 3 can't reach each other: the later one is left out.
        let s = [seat(1, 30, &[2]), seat(2, 20, &[1, 3]), seat(3, 10, &[2])];
        assert_eq!(eligible(id(1), &s), vec![id(1), id(2)]);
        // A link only one side believes in doesn't count.
        let s = [seat(1, 30, &[2]), seat(2, 20, &[])];
        assert_eq!(eligible(id(1), &s), vec![id(1)]);
    }

    #[test]
    fn silent_and_extra_players_are_left_out() {
        let mut s: Vec<Seat> =
            (1..=5).map(|n| seat(n, 100 - n as u32, &(1..=5).filter(|m| *m != n).collect::<Vec<_>>())).collect();
        assert_eq!(eligible(id(1), &s).len(), MAX_PLAYERS);
        s[1].ready = false;
        assert!(!eligible(id(1), &s).contains(&id(2)));
    }

    #[test]
    fn messages_round_trip_and_old_versions_are_noticed() {
        let plan = Plan { id: 7, members: vec![id(1), id(2)], mode: 1, ai: 2, ai_level: 2, canon_arena: true, steering: 2 };
        match decode(&encode(&Msg::Start(plan.clone()))) {
            Some(Msg::Start(p)) => assert_eq!(p, plan),
            other => panic!("{other:?}"),
        }
        assert!(decode(b"garbage").is_none());
    }
}
