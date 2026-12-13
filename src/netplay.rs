//! Network play: matchbox WebRTC peer discovery + the lobby that
//! hands a connected match off to the host-authoritative netcode in
//! `crate::netcode`.
//!
//! GGRS rollback was the original design but never achieved
//! cross-peer determinism; it was replaced by an authoritative-host
//! + state-snapshot model. The full rationale and wire format live
//! in `NETCODE_REFACTOR.md`; this module only owns lobby discovery
//! and the handoff. The `bevy_matchbox` `ggrs` feature is still
//! enabled because it pulls in the `WebRtcChannel` transport we
//! reuse — no GGRS session is built.
//!
//! Flow:
//!
//!   1. Player picks "Online" in the title menu → `AppState`
//!      moves to `LobbyOnline`.
//!   2. `connect_to_matchbox` opens a `MatchboxSocket` on a
//!      variant-specific room URL (`starcon-h{H}-a{A}?next=H`) so
//!      peers picking the same humans/AI combo land in the same
//!      signaling bucket.
//!   3. Each Update tick `update_lobby` pumps `update_peers()`.
//!      When `target_humans` peers are connected it:
//!        - sorts the PeerId list (same order on every machine),
//!        - elects host/guest via `netcode::elect_role` (lowest
//!          PeerId = Host),
//!        - takes matchbox channel 0 and installs it as
//!          `netcode::NetSocket` (the `NetMessage` transport for
//!          inputs + snapshots); channel 1 (reliable) is left in
//!          the socket for the future lobby-vote path,
//!        - seeds `MatchSeed` from a `FixedHasher` of the sorted
//!          PeerId list so any host-side RNG draws (planet
//!          quadrant, asteroid spawns) match across peers,
//!        - writes `MatchConfig.slots` (human slots first, AI
//!          slots filling the rest) and transitions to `InMatch`.
//!   4. In `InMatch`, `crate::netcode` runs the host-authoritative
//!      loop: the host simulates and broadcasts snapshots; the
//!      guest forwards its input and renders the snapshots. Guest
//!      input forwarding rides `NetMessage::Input`; the host reads
//!      its own keyboard through the existing `gather_slot_inputs`
//!      local-handle path.
//!
//! On WASM (the primary deployment target), WebRTC peer
//! connections work out of the box. On native, you'll need a
//! self-hosted matchbox signaling server reachable from both
//! peers; the public test server at `match.helsing.studio` is
//! intermittently up but fine for development.

use bevy::prelude::*;
use bevy_matchbox::matchbox_socket::RtcIceServerConfig;
use bevy_matchbox::prelude::*;

use crate::AppState;

/// Maximum players per match. The lobby waits for exactly the
/// number of HUMANS in `LobbyState.target_humans` (any remaining
/// slots up to `target_humans + target_ai` are filled with
/// stub-AI ships when the match starts). 4 is the canonical
/// Super Melee cap.
pub const MAX_PLAYERS: usize = 4;

/// Matchbox signaling server URL base. The full URL appended
/// to this includes the lobby variant + `?next=N` so peers who
/// picked the same "N humans + M AI" preset land in the same
/// room.
///
/// **You must run your own matchbox server** for online play.
/// The public test servers at `match.helsing.studio` /
/// `matchbox.helsing.gg` are origin-restricted to Johan
/// Helsing's own demos and reject our requests with
/// `x-deny-reason: host_not_allowed`.
///
/// Quick local setup (both peers on same LAN):
///   1. `cargo install matchbox_server`
///   2. `matchbox_server` (listens on `0.0.0.0:3536` by default)
///   3. Pass `?signal=ws://YOUR_IP:3536` in the game URL so
///      both browsers use your server: e.g.
///      `https://...starcon/?signal=ws://192.168.1.50:3536`
///
/// For internet play, expose your local server with a tunnel:
///   - `cloudflared tunnel --url http://localhost:3536` → wss URL
///   - or `ngrok http 3536` → wss URL
///   Then both peers use that URL: `?signal=wss://abc.ngrok.io`.
///
/// Default signaling server: our Cloudflare Worker (`signal/`). CI
/// deploys the Worker first and bakes its URL in via the
/// `STARCON_SIGNAL_URL` build env var, so the plain GitHub Pages URL works
/// online with no query string. Override with `?signal=ws(s)://host` for
/// local dev (`ws://localhost:8787` under `wrangler dev`, or a
/// `matchbox_server` on `ws://localhost:3536`).
pub const SIGNALING_URL: &str = match option_env!("STARCON_SIGNAL_URL") {
    Some(url) if !url.is_empty() => url,
    _ => "ws://127.0.0.1:8787",
};

/// Set by `menu.rs` when the player picks "Online". Read on
/// OnEnter(LobbyOnline) to decide whether to open a socket.
/// Allows a future "Resume online match" flow to enter
/// LobbyOnline without re-running the connection.
#[derive(Resource, Default)]
pub struct LobbyRequest {
    pub requested: bool,
    /// The match should be a fleet melee — route through TeamSelect +
    /// roster exchange after connecting instead of straight to InMatch.
    pub melee: bool,
    /// The match is the co-op heist mission (humans only, no AI slots).
    pub heist: bool,
}

/// Optional override for the matchbox signaling server URL.
/// Populated from the browser URL's `?signal=...` query
/// parameter at startup (WASM only); on native it stays None
/// and the default `SIGNALING_URL` is used.
#[derive(Resource, Default, Debug, Clone)]
pub struct SignalingOverride(pub Option<String>);

/// Optional override for the WebRTC TURN relay, from the browser URL's
/// `?turn=`, `?turn_user=`, `?turn_cred=` query params. Lets you point
/// at your own (or a signed-up metered.ca) TURN server WITHOUT a client
/// rebuild — paste creds into the URL and reload. When `turn_url` is
/// unset we fall back to the best-effort public OpenRelay endpoints.
#[derive(Resource, Default, Debug, Clone)]
pub struct IceOverride {
    pub turn_url: Option<String>,
    pub turn_user: Option<String>,
    pub turn_cred: Option<String>,
    /// STUN override from `?stun=`. A value of `none` disables STUN
    /// entirely (relay-only) — useful when STUN servers your network
    /// can't reach would otherwise stall matchbox's non-trickle ICE
    /// gathering. Unset → default Google STUN.
    pub stun_url: Option<String>,
}

/// Launch parameters read from the page URL (WASM) or env vars (native):
///
/// - `?room=CODE`  — private room. Peers that use the same code (and the
///   same humans/AI mix) are matched together; nobody else is. Without
///   it you get the old public bucket keyed only by humans/AI counts.
/// - `?join=1`     — skip the menus and join straight into the online
///   lobby with "Find Match" already pressed. Together with `room` this
///   is an invite link: send a friend `…/?room=ABCD&join=1`.
/// - `?humans=N&ai=M` — lobby picker values for an auto-join.
/// - `?melee=1`    — auto-join as a fleet melee (team select first).
/// - `?netsim=LAT,JIT,LOSS` — debug network simulator: delay every
///   outgoing packet by LAT±JIT ms and drop LOSS percent of them. Lets
///   you feel (and test) 100–200 ms play on a LAN or a single machine.
#[derive(Resource, Default, Debug, Clone)]
pub struct NetLaunchParams {
    pub room: Option<String>,
    pub join: bool,
    pub humans: Option<usize>,
    pub ai: Option<usize>,
    pub melee: bool,
    /// `?mission=heist`: auto-join the co-op heist instead of versus.
    pub heist: bool,
    pub netsim: crate::netcode::NetSimConfig,
    /// Netcode mode: rollback (default) or the older host-authoritative
    /// snapshot path (`net=host`).
    pub host_mode: bool,
    /// Test-harness only (`god=1`): crew can't drop below 1, so soak
    /// tests aren't cut short by a match ending.
    pub god: bool,
    /// Test-harness only (`killat=TICK`): at that tick of every match the
    /// last slot's ship is destroyed, so matches end on cue (rematch
    /// tests). Same param on every peer, so it stays deterministic.
    pub kill_at: Option<u64>,
    /// Test-harness only (`ships=code,code,...`): online quick matches
    /// skip choosing — slot i starts as entry i — and every rematch
    /// moves all slots on along the list, so one session can sweep
    /// the whole roster (`ships=all`).
    pub ships: Vec<crate::ship::ShipClass>,
}

impl NetLaunchParams {
    /// Apply one `key=value` pair (already URL-decoded).
    fn apply(&mut self, key: &str, val: &str) {
        match key {
            "room" => {
                // Room codes go into the signaling room name: keep them
                // to a safe, case-insensitive alphabet.
                let code: String = val
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .take(16)
                    .collect::<String>()
                    .to_ascii_uppercase();
                if !code.is_empty() {
                    self.room = Some(code);
                }
            }
            "join" => self.join = matches!(val, "1" | "true" | "yes"),
            "humans" => self.humans = val.parse().ok().map(|n: usize| n.clamp(1, MAX_PLAYERS)),
            "ai" => self.ai = val.parse().ok().map(|n: usize| n.min(MAX_PLAYERS - 1)),
            "melee" => self.melee = matches!(val, "1" | "true" | "yes"),
            "mission" => self.heist = val.eq_ignore_ascii_case("heist"),
            "netsim" => self.netsim = crate::netcode::NetSimConfig::parse(val),
            "god" => self.god = val == "1",
            "killat" => self.kill_at = val.parse().ok(),
            "ships" => {
                self.ships = if val.eq_ignore_ascii_case("all") {
                    crate::ship::ALL_CLASSES.to_vec()
                } else {
                    val.split(',')
                        .filter_map(|c| crate::ship::ALL_CLASSES.iter().copied().find(|k| k.code().eq_ignore_ascii_case(c.trim())))
                        .collect()
                };
            }
            "net" => self.host_mode = val.eq_ignore_ascii_case("host"),
            _ => {}
        }
    }
}

/// Signaling room path for a lobby. Private rooms are namespaced by
/// their code; the public bucket is keyed by the humans/AI mix only.
pub fn room_path(room: Option<&str>, humans: usize, ai: usize, heist: bool) -> String {
    // Heist players only ever meet other heist players.
    // Peers must agree on the arena layout, so it's part of the key.
    let mode = if heist {
        "-heist"
    } else if crate::physics::arena_pref_canon() {
        "-canon"
    } else {
        ""
    };
    // Likewise the steering model (Inertial, the default, keeps the old key).
    let steer = match crate::ship::steering_key() {
        0 => "-sd",
        1 => "-sc",
        _ => "",
    };
    match room {
        Some(code) => format!("starcon-r{code}-h{humans}-a{ai}{mode}{steer}"),
        None => format!("starcon-h{humans}-a{ai}{mode}{steer}"),
    }
}

/// metered.ca TCP relay host — same for every free account; only the
/// per-account username/credential differ.
const TURN_HOST: &str = "turn:global.relay.metered.ca:80?transport=tcp";

/// Free metered.ca relay accounts. We rotate through them once per launch
/// (persisted in localStorage) so each account's 500 MB free-trial pool
/// drains evenly instead of burning one out. Add a `(username,
/// credential)` line for each account you register — regenerate them in
/// the metered dashboard if abused. These ship in the public build, which
/// is fine for a tiny private game.
const TURN_ACCOUNTS: &[(&str, &str)] = &[
    ("a6c88029d884fc61f4607daa", "4cJdlCmAI4qGgnwo"),
    // ("USERNAME_2", "CREDENTIAL_2"),
    // ("USERNAME_3", "CREDENTIAL_3"),
];

/// Pick the next relay account, advancing a persisted rotation index so
/// each browser launch uses the following account in `TURN_ACCOUNTS`.
/// Falls back to the first account if localStorage is unavailable.
#[cfg(target_arch = "wasm32")]
fn next_turn_account() -> Option<(&'static str, &'static str)> {
    let n = TURN_ACCOUNTS.len();
    if n == 0 {
        return None;
    }
    let idx = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .map(|storage| {
            let cur: usize = storage
                .get_item("turn_rot")
                .ok()
                .flatten()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let _ = storage.set_item("turn_rot", &cur.wrapping_add(1).to_string());
            cur
        })
        .unwrap_or(0);
    Some(TURN_ACCOUNTS[idx % n])
}

#[cfg(not(target_arch = "wasm32"))]
fn next_turn_account() -> Option<(&'static str, &'static str)> {
    None
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static FETCHED_TURN: std::cell::RefCell<Option<(Vec<String>, String, String)>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
fn fetched_turn() -> Option<(Vec<String>, String, String)> {
    FETCHED_TURN.with(|t| t.borrow().clone())
}

#[cfg(not(target_arch = "wasm32"))]
fn fetched_turn() -> Option<(Vec<String>, String, String)> {
    None
}

/// Fetch `{urls, username, credential}` from the signaling Worker's
/// `/turn` endpoint (http(s) twin of the ws(s) signaling URL) in the
/// background and stash it for `build_ice_config`.
#[cfg(target_arch = "wasm32")]
fn prefetch_turn(signal_base: &str) {
    use wasm_bindgen::JsCast;
    let http = signal_base
        .replacen("wss://", "https://", 1)
        .replacen("ws://", "http://", 1);
    let url = format!("{}/turn", http.trim_end_matches('/'));
    wasm_bindgen_futures::spawn_local(async move {
        let result: Result<(Vec<String>, String, String), String> = async {
            let window = web_sys::window().ok_or("no window")?;
            let resp = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(&url))
                .await
                .map_err(|e| format!("{e:?}"))?;
            let resp: web_sys::Response = resp.dyn_into().map_err(|_| "not a Response")?;
            if !resp.ok() {
                return Err(format!("HTTP {}", resp.status()));
            }
            let json = wasm_bindgen_futures::JsFuture::from(
                resp.json().map_err(|e| format!("{e:?}"))?,
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
            let get = |k: &str| js_sys::Reflect::get(&json, &k.into()).ok();
            let urls: Vec<String> = get("urls")
                .map(|v| js_sys::Array::from(&v).iter().filter_map(|u| u.as_string()).collect())
                .unwrap_or_default();
            let user = get("username").and_then(|v| v.as_string()).ok_or("no username")?;
            let cred = get("credential").and_then(|v| v.as_string()).ok_or("no credential")?;
            if urls.is_empty() {
                return Err("no urls".into());
            }
            Ok((urls, user, cred))
        }
        .await;
        match result {
            Ok(t) => {
                info!("netplay: Cloudflare TURN ready: {:?}", t.0);
                FETCHED_TURN.with(|f| *f.borrow_mut() = Some(t));
            }
            Err(e) => warn!("netplay: TURN fetch from {url} failed ({e}); using fallback relay"),
        }
    });
}

/// Build the ICE server list for the matchbox socket.
///
/// Defaults (tuned for this game's players, who sit behind symmetric
/// NAT and thus always relay): NO STUN, and a single TCP TURN relay.
/// matchbox 0.14 gathers ICE NON-trickle — each side blocks until the
/// browser finishes gathering before sending its offer/answer, with no
/// timeout cap — so any listed server the network can't reach (or a
/// lossy UDP path that makes the TURN Allocate retransmit) stalls the
/// connect ~40s per side. We measured exactly that: STUN and UDP/TLS
/// relays stalled ~90s; the TCP relay connects in a couple of seconds.
///
/// Overrides (URL query params): `?stun=` adds a STUN server (or
/// `none`); `?turn=`/`?turn_user=`/`?turn_cred=` swap the relay (e.g.
/// for a self-hosted coturn).
fn build_ice_config(over: &IceOverride) -> RtcIceServerConfig {
    let mut urls = Vec::new();
    // STUN is opt-in only — see the non-trickle stall note above.
    match over.stun_url.as_deref() {
        Some("none") | Some("") | None => {}
        Some(s) => urls.push(s.to_string()),
    }
    if over.turn_url.as_deref() == Some("none") {
        // Relay disabled (LAN / single-machine testing): host candidates
        // only, plus any explicit STUN above. Our vendored matchbox sends
        // an empty ICE-server list when `urls` is empty.
        return RtcIceServerConfig { urls, username: None, credential: None };
    }
    if let Some(turn) = &over.turn_url {
        urls.push(turn.clone());
        RtcIceServerConfig {
            urls,
            username: over.turn_user.clone(),
            credential: over.turn_cred.clone(),
        }
    } else if let Some((turn_urls, user, cred)) = fetched_turn() {
        // Short-lived Cloudflare TURN credentials minted by our signaling
        // Worker (`GET /turn`), fetched at startup.
        urls.extend(turn_urls);
        RtcIceServerConfig {
            urls,
            username: Some(user),
            credential: Some(cred),
        }
    } else {
        // Fallback: a metered.ca account (rotated per launch on WASM).
        let (user, cred) = next_turn_account()
            .or_else(|| TURN_ACCOUNTS.first().copied())
            .unwrap_or(("", ""));
        urls.push(TURN_HOST.to_string());
        RtcIceServerConfig {
            urls,
            username: Some(user.to_string()),
            credential: Some(cred.to_string()),
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn pick_signaling_url(over: &SignalingOverride) -> String {
    if let Some(url) = &over.0 {
        return url.clone();
    }
    SIGNALING_URL.to_string()
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_signaling_url(over: &SignalingOverride) -> String {
    if let Some(url) = &over.0 {
        return url.clone();
    }
    SIGNALING_URL.to_string()
}

/// One-shot Startup system that reads the browser URL on WASM
/// and stuffs any `?signal=...` value into `SignalingOverride`.
/// On native it's a no-op (no browser URL to read).
#[cfg(target_arch = "wasm32")]
fn capture_signal_override(
    mut over: ResMut<SignalingOverride>,
    mut ice: ResMut<IceOverride>,
    mut launch: ResMut<NetLaunchParams>,
) {
    let Some(window) = web_sys::window() else { return };
    let Ok(location) = window.location().search() else { return };
    let q = location.trim_start_matches('?');
    let decode = |rest: &str| -> String {
        js_sys::decode_uri_component(rest)
            .map(|v| v.as_string().unwrap_or_else(|| rest.to_string()))
            .unwrap_or_else(|_| rest.to_string())
    };
    for pair in q.split('&') {
        if let Some(rest) = pair.strip_prefix("signal=") {
            let decoded = decode(rest);
            info!("netplay: signaling override from URL: {}", decoded);
            over.0 = Some(decoded);
        } else if let Some(rest) = pair.strip_prefix("turn=") {
            let decoded = decode(rest);
            info!("netplay: TURN override from URL: {}", decoded);
            ice.turn_url = Some(decoded);
        } else if let Some(rest) = pair.strip_prefix("turn_user=") {
            ice.turn_user = Some(decode(rest));
        } else if let Some(rest) = pair.strip_prefix("turn_cred=") {
            ice.turn_cred = Some(decode(rest));
        } else if let Some(rest) = pair.strip_prefix("stun=") {
            let decoded = decode(rest);
            info!("netplay: STUN override from URL: {}", decoded);
            ice.stun_url = Some(decoded);
        } else if let Some((k, v)) = pair.split_once('=') {
            launch.apply(k, &decode(v));
        }
    }
    if launch.room.is_some() || launch.join || launch.netsim.enabled() {
        info!("netplay: launch params from URL: {:?}", *launch);
    }
    // `?turn=none` → no relay at all (LAN / same-machine testing, where
    // host candidates connect directly and an unreachable relay would
    // only stall matchbox's non-trickle ICE gathering).
    if ice.turn_url.as_deref() == Some("none") {
        return;
    }
    // No explicit `?turn=` → ask the signaling Worker for fresh Cloudflare
    // TURN credentials now, so they're ready by the time the player opens
    // the online lobby. If that fails we fall back to metered.ca.
    if ice.turn_url.is_none() {
        prefetch_turn(&pick_signaling_url(&over));
    }
}

/// Native: the same knobs as env vars (`STARCON_SIGNAL`, `STARCON_TURN`
/// = url or `none`, `STARCON_ROOM`, `STARCON_JOIN`, `STARCON_HUMANS`,
/// `STARCON_AI`, `STARCON_MELEE`, `STARCON_NETSIM`).
#[cfg(not(target_arch = "wasm32"))]
fn capture_signal_override(
    mut over: ResMut<SignalingOverride>,
    mut ice: ResMut<IceOverride>,
    mut launch: ResMut<NetLaunchParams>,
) {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if let Some(s) = env("STARCON_SIGNAL") {
        over.0 = Some(s);
    }
    if let Some(t) = env("STARCON_TURN") {
        ice.turn_url = Some(t);
    }
    for (var, key) in [
        ("STARCON_ROOM", "room"),
        ("STARCON_JOIN", "join"),
        ("STARCON_HUMANS", "humans"),
        ("STARCON_AI", "ai"),
        ("STARCON_MELEE", "melee"),
        ("STARCON_NETSIM", "netsim"),
        ("STARCON_NET", "net"),
    ] {
        if let Some(v) = env(var) {
            launch.apply(key, &v);
        }
    }
}

/// Live lobby state. Owns the matchbox socket while we're in
/// `AppState::LobbyOnline`; the socket is dropped on OnExit so
/// the WebRTC channels are released.
///
/// `target_humans` + `target_ai` are pickers — the user adjusts
/// them via the setup UI before pressing "Find Match", at which
/// point the lobby opens a matchbox socket and waits for
/// `target_humans` peers. AI slots are filled in locally on
/// every peer when the match starts; since they're driven by
/// deterministic state-only inputs, no GGRS handles are needed.
#[derive(Resource)]
pub struct LobbyState {
    pub status: LobbyStatus,
    /// Last known connected-peer count, including the local
    /// player. Updated by `update_lobby` so the UI can render
    /// "Waiting for players: 2/3".
    pub connected: usize,
    /// Number of human slots in this match (1..=4). The lobby
    /// waits for this many peers (including ourselves).
    pub target_humans: usize,
    /// Number of AI slots in this match. Total ship count =
    /// target_humans + target_ai, capped at MAX_PLAYERS.
    pub target_ai: usize,
}

impl Default for LobbyState {
    fn default() -> Self {
        Self {
            status: LobbyStatus::Setup,
            connected: 0,
            target_humans: 2,
            target_ai: 0,
        }
    }
}

impl LobbyState {
    pub fn total_slots(&self) -> usize {
        (self.target_humans + self.target_ai).min(MAX_PLAYERS)
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LobbyStatus {
    /// Pre-connection: pickers visible, user choosing the
    /// match size + AI mix.
    #[default]
    Setup,
    /// Opening the WebSocket to the signaling server.
    Connecting,
    /// Connected to the signaling server; waiting for the room
    /// to fill up to `target_humans`.
    WaitingForPeers,
    /// All peers connected; handing off to GGRS. Transitional —
    /// the next tick should bring us into InMatch.
    SessionReady,
    /// Something went wrong (socket disconnected, server
    /// rejected the join). UI shows the message; user can back
    /// out to the main menu.
    Failed(&'static str),
}

/// Marker on the lobby-screen UI tree so OnExit can despawn it
/// with one recursive call.
#[derive(Component)]
struct LobbyUi;

/// Marker on the status-text node — updated each tick by
/// `update_lobby_ui` so the player sees "Connecting…",
/// "Waiting 2/4", etc.
#[derive(Component)]
struct LobbyStatusText;

/// Marker on the text node that shows "Humans: N" — updated
/// when the picker buttons mutate `LobbyState.target_humans`.
#[derive(Component)]
struct HumansCountText;

/// Marker on the text node that shows "AI: N".
#[derive(Component)]
struct AiCountText;

/// Marker on the entire setup-pickers sub-tree (the picker
/// rows + the "Find Match" button). Hidden when status leaves
/// Setup so the post-setup status text isn't occluded.
#[derive(Component)]
struct LobbySetupPanel;

/// Per-button discriminator for the in-lobby setup controls.
#[derive(Component, Clone, Copy)]
enum SetupAction {
    HumansDec,
    HumansInc,
    AiDec,
    AiInc,
    FindMatch,
}

pub struct NetplayPlugin;

impl Plugin for NetplayPlugin {
    fn build(&self, app: &mut App) {
        // GGRS rollback is gone — see `NETCODE_REFACTOR.md`. Gameplay
        // now ticks on plain `FixedUpdate`, and the
        // `netcode::NetSocket` host/guest path syncs state instead of
        // re-simulating from a shared deterministic seed. The matchbox
        // socket setup + lobby UI stay; everything that's downstream
        // of "are we connected to a peer?" is unchanged.
        app.init_resource::<LobbyRequest>()
            .init_resource::<LobbyState>()
            .init_resource::<SignalingOverride>()
            .init_resource::<IceOverride>()
            .init_resource::<NetLaunchParams>()
            .add_systems(Startup, capture_signal_override)
            .add_systems(
                Update,
                auto_join_from_menu.run_if(in_state(AppState::MainMenu)),
            )
            .add_systems(
                OnEnter(AppState::LobbyOnline),
                (reset_lobby, spawn_lobby_ui, auto_find_match).chain(),
            )
            .add_systems(OnExit(AppState::LobbyOnline), despawn_lobby_ui)
            // The matchbox socket has to outlive `LobbyOnline` —
            // `take_channel(0)` hands us a `WebRtcChannel` whose
            // underlying WebRTC peer connection is owned by the
            // `MatchboxSocket` runtime. Dropping the socket tears
            // down that runtime and the channel goes Disconnected,
            // which panics the next `channel.send()` call. So we
            // hold onto the socket through `InMatch` and only drop
            // it on the way back to `MainMenu`.
            .add_systems(OnEnter(AppState::MainMenu), drop_socket)
            .add_systems(
                Update,
                (
                    handle_setup_buttons,
                    update_lobby,
                    update_lobby_ui,
                    update_setup_visibility,
                    lobby_back_to_menu,
                )
                    .run_if(in_state(AppState::LobbyOnline)),
            )
            ;
        // `read_local_inputs` + `net_inputs_bridge` (the old GGRS
        // input pipeline) are now dead code under the new netcode.
        // Guest input forwarding goes through `netcode::NetMessage::
        // Input` instead; host reads its own keyboard via the
        // existing `gather_slot_inputs` local-handle path.
    }
}

/// On entry to LobbyOnline: blow away any prior connection
/// state, start fresh in Setup. Status defaults to Setup so
/// the setup UI is visible.
fn reset_lobby(mut state: ResMut<LobbyState>) {
    state.status = LobbyStatus::Setup;
    state.connected = 0;
}

fn spawn_lobby_ui(mut commands: Commands, state: Res<LobbyState>, fonts: Res<crate::ui_theme::UiFonts>, lobby_req: Res<LobbyRequest>) {
    use crate::ui_theme as th;
    commands
        .spawn((
            LobbyUi,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(0.0),
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(16.0),
                ..default()
            },
            BackgroundColor(th::SCREEN_BG),
        ))
        .with_children(|root| {
            root.spawn((
                Text::new("ONLINE"),
                fonts.display(44.0),
                TextColor(th::TEXT),
                TextShadow { offset: Vec2::new(0.0, 3.0), color: Color::srgba(0.0, 0.35, 0.6, 0.8) },
            ));
            root.spawn((
                Text::new(if lobby_req.heist {
                    "CO-OP HEIST  -  EVERYONE VS THE STATION"
                } else if lobby_req.melee {
                    "FLEET MELEE"
                } else {
                    "QUICK MATCH  -  ROLLBACK NETCODE"
                }),
                fonts.display_light(12.0),
                TextColor(th::player_color(2)),
            ));

            // --- Setup panel (visible while in Setup status) ---
            root.spawn((
                LobbySetupPanel,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(14.0),
                    margin: UiRect::vertical(Val::Px(12.0)),
                    padding: UiRect::all(Val::Px(22.0)),
                    border: UiRect::top(Val::Px(3.0)),
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    ..default()
                },
                BackgroundColor(th::PANEL),
                BorderColor::all(th::player_color(2)),
            ))
            .with_children(|panel| {
                spawn_picker_row(
                    panel,
                    "Humans",
                    state.target_humans,
                    SetupAction::HumansDec,
                    SetupAction::HumansInc,
                    PickerKind::Humans,
                );
                spawn_picker_row(
                    panel,
                    "AI opponents",
                    state.target_ai,
                    SetupAction::AiDec,
                    SetupAction::AiInc,
                    PickerKind::Ai,
                );
                spawn_setup_button(panel, SetupAction::FindMatch, "Find Match");
                panel.spawn((
                    Text::new(
                        "Both peers must pick the same combination AND use the\n\
                         same signaling server (default: ws://localhost:3536).\n\
                         Override via ?signal=ws://your.server in the URL.",
                    ),
                    fonts.body(13.0),
                    TextColor(th::TEXT_FAINT),
                    Node {
                        margin: UiRect::top(Val::Px(8.0)),
                        ..default()
                    },
                ));
            });

            // --- Status text (visible once Setup is finished) ---
            root.spawn((
                LobbyStatusText,
                Text::new(""),
                fonts.bold(22.0),
                TextColor(th::TEXT),
                th::Pulse { speed: 2.5, min: 0.55 },
            ));

            root.spawn((
                Text::new("[Esc] back to menu"),
                TextFont::from_font_size(14.0),
                TextColor(Color::srgba(0.55, 0.62, 0.75, 0.75)),
                Node {
                    margin: UiRect::top(Val::Px(24.0)),
                    ..default()
                },
            ));
        });
}

#[derive(Copy, Clone)]
enum PickerKind {
    Humans,
    Ai,
}

fn spawn_picker_row(
    parent: &mut ChildSpawnerCommands,
    label: &str,
    initial: usize,
    dec: SetupAction,
    inc: SetupAction,
    kind: PickerKind,
) {
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(12.0),
            ..default()
        })
        .with_children(|row| {
            row.spawn((
                Text::new(format!("{label}:")),
                TextFont::from_font_size(20.0),
                TextColor(Color::srgba(0.85, 0.90, 1.0, 0.95)),
                Node {
                    width: Val::Px(160.0),
                    ..default()
                },
            ));
            spawn_setup_button(row, dec, "-");
            // The counter cell is wide enough that single-digit
            // values don't jump around as they change.
            let mut counter = row.spawn((
                Text::new(format!("{}", initial)),
                TextFont::from_font_size(22.0),
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.95)),
                Node {
                    width: Val::Px(36.0),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ));
            match kind {
                PickerKind::Humans => {
                    counter.insert(HumansCountText);
                }
                PickerKind::Ai => {
                    counter.insert(AiCountText);
                }
            }
            spawn_setup_button(row, inc, "+");
        });
}

fn spawn_setup_button(parent: &mut ChildSpawnerCommands, action: SetupAction, label: &str) {
    parent
        .spawn((
            crate::ui_theme::glow_button_bundle(
                crate::ui_theme::GlowButton::new(if matches!(action, SetupAction::FindMatch) {
                    crate::ui_theme::AMBER
                } else {
                    crate::ui_theme::ACCENT
                }),
                Node {
                    min_width: Val::Px(if matches!(action, SetupAction::FindMatch) { 200.0 } else { 44.0 }),
                    height: Val::Px(40.0),
                    padding: UiRect::horizontal(Val::Px(12.0)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..default()
                },
            ),
            action,
        ))
        .with_children(|btn| {
            btn.spawn((
                Text::new(label.to_string()),
                TextFont::from_font_size(20.0),
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.95)),
            ));
        });
}

fn despawn_lobby_ui(mut commands: Commands, q: Query<Entity, With<LobbyUi>>) {
    for e in &q {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }
}

/// Handle clicks on the setup-screen pickers + "Find Match"
/// button. The pickers mutate `LobbyState.target_humans` /
/// `target_ai` with sensible bounds; Find Match opens the
/// matchbox socket on the variant-specific room URL.
fn handle_setup_buttons(
    mut commands: Commands,
    mut state: ResMut<LobbyState>,
    signal_override: Res<SignalingOverride>,
    ice_override: Res<IceOverride>,
    launch: Res<NetLaunchParams>,
    lobby_req: Res<LobbyRequest>,
    interactions: Query<(&Interaction, &SetupAction), Changed<Interaction>>,
) {
    for (interaction, action) in &interactions {
        if !matches!(interaction, Interaction::Pressed) {
            continue;
        }
        // Picker bounds: at least 1 human, total ≤ MAX_PLAYERS,
        // AI ≥ 0. Adjustments respect both axes.
        match action {
            SetupAction::HumansDec => {
                if state.target_humans > 1 {
                    state.target_humans -= 1;
                }
            }
            SetupAction::HumansInc => {
                if state.target_humans + state.target_ai < MAX_PLAYERS {
                    state.target_humans += 1;
                }
            }
            SetupAction::AiDec => {
                if state.target_ai > 0 {
                    state.target_ai -= 1;
                }
            }
            SetupAction::AiInc => {
                // The heist is humans against the station: no AI slots.
                if !lobby_req.heist && state.target_humans + state.target_ai < MAX_PLAYERS {
                    state.target_ai += 1;
                }
            }
            SetupAction::FindMatch => {
                open_socket(&mut commands, &mut state, &signal_override, &ice_override, &launch, lobby_req.heist);
            }
        }
    }
}

/// Open the matchbox socket for the lobby's current humans/AI picks.
///
/// The room path encodes the room code (if any) plus BOTH human and AI
/// counts, so only peers who picked the same combination meet. `?next=N`
/// is the human count — matchbox waits for N peers in the room before
/// connecting them. The base URL comes from `SignalingOverride` (the
/// browser's `?signal=`) or the compiled-in `SIGNALING_URL`.
///
/// Two channels: 0 unreliable (inputs + snapshots: high volume, latency
/// sensitive, drop tolerant), 1 reliable+ordered (lobby/session events
/// that must arrive exactly once).
fn open_socket(
    commands: &mut Commands,
    state: &mut LobbyState,
    signal_override: &SignalingOverride,
    ice_override: &IceOverride,
    launch: &NetLaunchParams,
    heist: bool,
) {
    if heist {
        state.target_ai = 0;
    }
    let base = pick_signaling_url(signal_override);
    let url = format!(
        "{}/{}?next={}",
        base,
        room_path(launch.room.as_deref(), state.target_humans, state.target_ai, heist),
        state.target_humans
    );
    info!("netplay: opening matchbox socket → {}", url);
    let ice = build_ice_config(ice_override);
    info!("netplay: ICE servers: {:?}", ice.urls);
    let socket = MatchboxSocket::from(
        WebRtcSocketBuilder::new(url)
            .ice_server(ice)
            .add_channel(ChannelConfig::unreliable())
            .add_channel(ChannelConfig::reliable()),
    );
    commands.insert_resource(socket);
    state.status = LobbyStatus::Connecting;
    state.connected = 0;
}

/// `?join=1`: once the game reaches the main menu, jump straight into the
/// online lobby (once per page load).
fn auto_join_from_menu(
    launch: Res<NetLaunchParams>,
    mut req: ResMut<LobbyRequest>,
    mut next: ResMut<NextState<AppState>>,
) {
    // `launch.join` stays set until `auto_find_match` consumes it on
    // entering the lobby, so this fires once per page load.
    if !launch.join {
        return;
    }
    req.requested = true;
    req.melee = launch.melee;
    req.heist = launch.heist;
    next.set(AppState::LobbyOnline);
}

/// `?join=1`: on entering the lobby, apply the URL's humans/AI picks and
/// press "Find Match" automatically. Consumes the flag so backing out to
/// the lobby later doesn't re-trigger it.
fn auto_find_match(
    mut commands: Commands,
    mut state: ResMut<LobbyState>,
    mut launch: ResMut<NetLaunchParams>,
    signal_override: Res<SignalingOverride>,
    ice_override: Res<IceOverride>,
    lobby_req: Res<LobbyRequest>,
) {
    if !launch.join {
        return;
    }
    launch.join = false;
    if let Some(h) = launch.humans {
        state.target_humans = h;
    }
    if let Some(a) = launch.ai {
        state.target_ai = a.min(MAX_PLAYERS.saturating_sub(state.target_humans));
    }
    open_socket(&mut commands, &mut state, &signal_override, &ice_override, &launch, lobby_req.heist);
}

/// Show / hide the setup picker panel based on lobby status.
/// In Setup we show pickers; once Find Match has been pressed
/// (Connecting / Waiting / Ready / Failed) we hide them so the
/// status text takes center stage.
fn update_setup_visibility(
    state: Res<LobbyState>,
    mut panels: Query<&mut Visibility, With<LobbySetupPanel>>,
) {
    if !state.is_changed() {
        return;
    }
    let target = if matches!(state.status, LobbyStatus::Setup | LobbyStatus::Failed(_)) {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut v in &mut panels {
        if *v != target {
            *v = target;
        }
    }
}

/// Drop the matchbox socket + all derived netcode resources when
/// we land back on the main menu. We deliberately do NOT do this on
/// `OnExit(LobbyOnline)` — the `NetSocket.channel` we extract from
/// the socket via `take_channel(0)` keeps its WebRTC peer connection
/// alive via the `MatchboxSocket` runtime, so dropping the socket
/// while a match is running disconnects the channel and panics the
/// next `channel.send()`. By the time we're back at `MainMenu` we're
/// genuinely done with that peer connection, so the cleanup is safe.
fn drop_socket(mut commands: Commands, mut state: ResMut<LobbyState>) {
    commands.remove_resource::<crate::netcode::NetSocket>();
    // NetRole, LocalHandle and NetIdAllocator are `init_resource`'d at
    // startup and read by always-on systems (`apply_player_input` takes
    // `Res<LocalHandle>`; `role_is_authoritative` reads `NetRole`). A
    // missing `Res` makes those systems silently skip — which is exactly
    // how solo input broke. Reset to the Solo defaults instead of
    // removing them.
    commands.insert_resource(crate::netcode::NetRole::Solo);
    commands.insert_resource(crate::netcode::LocalHandle(0));
    commands.insert_resource(crate::netcode::NetIdAllocator::default());
    commands.remove_resource::<MatchboxSocket>();
    state.status = LobbyStatus::Setup;
    state.connected = 0;
}

/// Each tick while in LobbyOnline:
///   - In Setup status: no-op (waiting for the user to press
///     Find Match). `handle_setup_buttons` owns that path.
///   - Otherwise: drive the matchbox socket, count peers,
///     and once we've reached `target_humans` build the GGRS
///     session + apply the (humans + AI) slot config to
///     `MatchConfig` so `spawn_match` knows what to spawn.
fn update_lobby(
    mut commands: Commands,
    socket: Option<ResMut<MatchboxSocket>>,
    mut state: ResMut<LobbyState>,
    mut config: ResMut<crate::ship::MatchConfig>,
    mut seed: ResMut<crate::rng::MatchSeed>,
    mut next: ResMut<NextState<AppState>>,
    lobby_req: Res<LobbyRequest>,
    launch: Res<NetLaunchParams>,
    mut team_builder: ResMut<crate::melee::TeamBuilder>,
) {
    if matches!(state.status, LobbyStatus::Setup) {
        return;
    }
    let Some(mut socket) = socket else {
        return;
    };
    // Pump WebRTC and log each peer state change so the browser
    // console shows exactly how far a connection gets: a `CONNECTED`
    // line means WebRTC (ICE) succeeded; if you only ever see
    // "waiting" with no CONNECTED, the two peers never reached each
    // other (different rooms, or NAT/firewall blocking even TURN).
    for (peer, peer_state) in socket.update_peers() {
        match peer_state {
            PeerState::Connected => {
                info!("netplay: peer {peer:?} CONNECTED");
            }
            PeerState::Disconnected => {
                info!("netplay: peer {peer:?} disconnected");
            }
        }
    }
    let remote_count = socket.connected_peers().count();
    let total = remote_count + 1; // +1 for the local player
    let humans = state.target_humans;
    if total != state.connected {
        info!("netplay: players {total}/{humans} connected");
    }
    state.connected = total;

    state.status = match state.status {
        LobbyStatus::Failed(msg) => LobbyStatus::Failed(msg),
        _ if total >= humans => LobbyStatus::SessionReady,
        _ if total >= 1 => LobbyStatus::WaitingForPeers,
        _ => LobbyStatus::Connecting,
    };

    if !matches!(state.status, LobbyStatus::SessionReady) {
        return;
    }

    // Build a deterministic player list — sorted by PeerId so
    // every machine assigns the same handle (0..=humans-1) to
    // the same physical player. Can't use `socket.players()`
    // because its return type is the ggrs 0.11 `PlayerType` and
    // our bevy_ggrs needs the 0.12 type.
    let Some(our_id) = socket.id() else {
        return;
    };
    let mut peer_ids: Vec<PeerId> = socket
        .connected_peers()
        .chain(std::iter::once(our_id))
        .collect();
    peer_ids.sort();

    // Elect host / guest from the sorted PeerId list. Lower id = Host.
    // Same answer on both peers because they both see the same sort.
    let role = crate::netcode::elect_role(our_id, &peer_ids);
    commands.insert_resource(role);
    info!("netplay: role elected = {:?}", role);
    // Reset the NetId allocator so id 1 is the first ship of the new
    // match. Lives on the host; guests don't allocate but resetting
    // is harmless and keeps the resource consistent.
    commands.insert_resource(crate::netcode::NetIdAllocator::default());

    if peer_ids.len() < humans {
        return;
    }

    // Local-handle = position of `our_id` in the sorted PeerId list.
    // Host is index 0; guest is 1+.
    let local_handle: usize = peer_ids
        .iter()
        .position(|&p| p == our_id)
        .unwrap_or(0);

    // Channel 0 used to go to GGRS; now it's the host/guest
    // `NetMessage` path. Cache the remote peer list alongside the
    // channel because `WebRtcChannel` doesn't expose connected
    // peers directly.
    let remote_peers: Vec<PeerId> = peer_ids
        .iter()
        .copied()
        .filter(|id| *id != our_id)
        .collect();
    let net_channel = match socket.take_channel(0) {
        Ok(c) => c,
        Err(e) => {
            warn!("netplay: take_channel(0) failed: {e:?}");
            state.status = LobbyStatus::Failed("matchbox channel unavailable");
            return;
        }
    };
    if launch.netsim.enabled() {
        info!("netplay: network simulator ON: {:?}", launch.netsim);
    }
    let rollback_mode = !launch.host_mode;
    commands.insert_resource(crate::rollnet::OnlineMatch);
    if rollback_mode {
        // Rollback: every peer simulates everything (role Solo); only
        // inputs cross the wire, via a GGRS session per match.
        commands.insert_resource(crate::rollnet::RollChannel {
            channel: std::sync::Arc::new(std::sync::Mutex::new(crate::rollnet::Mux::new(net_channel))),
            peers: peer_ids[..humans].to_vec(),
            local_handle,
            netsim: launch.netsim,
            epoch: 0,
        });
        commands.insert_resource(crate::netcode::NetRole::Solo);
        let _ = remote_peers;
    } else {
        commands.insert_resource(crate::netcode::NetSocket::new(
            net_channel,
            remote_peers,
            peer_ids.clone(),
            launch.netsim,
        ));
    }
    // Channel 1 (the reliable one) stays in the socket for now. The
    // lobby-vote re-routing in step 5 of NETCODE_REFACTOR.md will
    // take it via `socket.take_channel(1)` when it's wired up.
    // Important: do NOT take-and-drop it here just to claim ownership —
    // the dropped WebRtcChannel takes its tx + rx with it, and the
    // matchbox message loop closes the per-channel sender side when
    // it sees the receiver gone, which can cascade into the channel 0
    // outbound queue going Disconnected mid-match.
    commands.insert_resource(crate::netcode::LocalHandle(local_handle));

    // Apply the chosen humans/AI mix to MatchConfig so
    // `spawn_match` knows what to spawn. Human slots take the
    // lowest indices (so peer 0..humans map to slots 0..humans),
    // then AI slots fill the rest.
    use crate::ship::{PlayerKind, ShipClass, SlotConfig};
    let ai_count = if lobby_req.heist { 0 } else { state.target_ai.min(MAX_PLAYERS.saturating_sub(humans)) };
    config.heist = lobby_req.heist;
    if lobby_req.heist {
        config.boss = false;
        config.invuln = false;
    }
    let class_palette = [
        ShipClass::Earcr,
        ShipClass::Spael,
        ShipClass::Yehte,
        ShipClass::Chmav,
    ];
    let mut slots = Vec::with_capacity(humans + ai_count);
    for i in 0..humans {
        slots.push(SlotConfig {
            fleet: vec![class_palette[i.min(3)]],
            kind: PlayerKind::Remote,
        });
    }
    if let Some(slot) = slots.get_mut(local_handle) {
        slot.kind = PlayerKind::Human;
    }
    for i in 0..ai_count {
        slots.push(SlotConfig {
            fleet: vec![class_palette[(humans + i).min(3)]],
            kind: PlayerKind::Ai,
        });
    }
    config.slots = slots;

    // Per-match seed still derives from the sorted PeerId list —
    // host + guest both compute the same `GameRng` start so any
    // single-machine RNG draws (planet quadrant, asteroid spawns)
    // come out identical on both sides without explicit sync.
    {
        use std::hash::{BuildHasher, Hash, Hasher};
        let mut hasher = bevy::platform::hash::FixedHasher::default().build_hasher();
        peer_ids.hash(&mut hasher);
        seed.0 = hasher.finish();
    }

    info!(
        "netplay: session up — role = {:?}, {} humans + {} AI, local handle = {}, seed = {:#x}, mode = {}",
        role,
        humans,
        ai_count,
        local_handle,
        seed.0,
        if rollback_mode { "rollback" } else { "host" }
    );
    // Online melee: build the local fleet first, then exchange rosters
    // (online_roster_exchange) before entering the match. Plain online
    // goes straight in with the default one-ship-per-slot config.
    config.melee = false;
    if lobby_req.melee {
        team_builder.begin_online(local_handle);
        next.set(AppState::TeamSelect);
    } else if rollback_mode {
        // Everyone picks a ship on the selector (blind pick, exchanged
        // as control packets) before the match starts.
        commands.insert_resource(crate::ship_select::OnlineSelect { local: local_handle });
        commands.insert_resource(crate::melee::RosterSync { local: local_handle, ..default() });
        next.set(AppState::ShipSelect);
    } else {
        next.set(AppState::InMatch);
    }
}

// `read_local_inputs` + `net_inputs_bridge` removed — the GGRS
// input pipeline they fed is gone. Guest input forwarding lives
// in `netcode::NetMessage::Input` now; host reads its own keyboard
// via the existing `gather_slot_inputs` local-handle path.

/// Render the current lobby status + picker counts into their
/// respective text nodes. Pulled out from `update_lobby` so the
/// text update is idempotent w.r.t. state transitions.
fn update_lobby_ui(
    state: Res<LobbyState>,
    mut status_q: Query<
        &mut Text,
        (
            With<LobbyStatusText>,
            Without<HumansCountText>,
            Without<AiCountText>,
        ),
    >,
    mut humans_q: Query<
        &mut Text,
        (
            With<HumansCountText>,
            Without<LobbyStatusText>,
            Without<AiCountText>,
        ),
    >,
    mut ai_q: Query<
        &mut Text,
        (
            With<AiCountText>,
            Without<LobbyStatusText>,
            Without<HumansCountText>,
        ),
    >,
) {
    if !state.is_changed() {
        return;
    }
    for mut text in &mut humans_q {
        text.0 = format!("{}", state.target_humans);
    }
    for mut text in &mut ai_q {
        text.0 = format!("{}", state.target_ai);
    }
    let humans = state.target_humans;
    for mut text in &mut status_q {
        text.0 = match state.status {
            LobbyStatus::Setup => String::new(),
            LobbyStatus::Connecting => "Connecting to signaling server...".to_string(),
            LobbyStatus::WaitingForPeers => format!(
                "Waiting for players: {}/{}",
                state.connected, humans
            ),
            LobbyStatus::SessionReady => format!(
                "All {} humans connected — starting match.",
                humans
            ),
            LobbyStatus::Failed(msg) => format!("Connection failed: {}", msg),
        };
    }
}

/// Escape backs out to the main menu — useful when the room is
/// empty and the player doesn't want to wait.
fn lobby_back_to_menu(
    keys: Res<ButtonInput<KeyCode>>,
    mut next: ResMut<NextState<AppState>>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
    }
}

// `net_inputs_bridge` removed with the GGRS pipeline. Guest input
// arrives via `netcode::drain_messages` and gets written into
// `NetInputs.current[guest_slot]` from there.

