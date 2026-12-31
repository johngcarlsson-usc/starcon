//! Network play plumbing: page URL parameters, the signaling server, relay
//! (TURN) logins, opening the matchbox WebRTC socket, and handing a room
//! that agreed to start over to the match ([`Handoff`]). The lobby itself
//! (who is here, who can start) is `crate::netlobby`; the match runs in
//! `crate::rollnet`, or `crate::netcode` with `?net=host`.

use bevy::prelude::*;
use bevy_matchbox::matchbox_socket::RtcIceServerConfig;
use bevy_matchbox::prelude::*;

use crate::AppState;

/// Maximum players per match (humans + AI): the canonical Super Melee cap.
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
    /// Open battle (`netlobby::battle`) with this code: no lobby, straight
    /// into a fight that others drop into.
    pub battle: Option<String>,
    /// Go straight back into the lobby from the main menu (someone dropped
    /// out before the match began).
    pub rejoin: bool,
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
/// - `?room=CODE`  — private room: only players with the same code meet.
///   Without it you get the public room.
/// - `?join=1`     — skip the menus and go straight to the online lobby.
///   Together with `room` this is an invite link:
///   `…/?room=ABCD&join=1`.
/// - `?humans=N&ai=M` — with `join`: start by itself once N humans are
///   ready, with M AI ships.
/// - `?name=NAME`  — the name others see (`netlobby`).
/// - `?battle=CODE` — open battle: straight into the fight.
/// - `?melee=1`    — auto-join as a fleet melee (team select first).
/// - `?netsim=LAT,JIT,LOSS` — debug network simulator: delay every
///   outgoing packet by LAT±JIT ms and drop LOSS percent of them. Lets
///   you feel (and test) 100–200 ms play on a LAN or a single machine.
#[derive(Resource, Default, Debug, Clone)]
pub struct NetLaunchParams {
    pub room: Option<String>,
    pub join: bool,
    /// `?battle=CODE`: the open battle's invite link.
    pub battle: Option<String>,
    /// `?meter=PERCENT`: hyper meter to enter an open battle with (tests).
    pub meter: u16,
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
    /// Room codes go into the signaling room name: keep them to a safe,
    /// case-insensitive alphabet. Empty = the public room.
    pub fn set_room(&mut self, val: &str) {
        self.room = Self::code(val);
    }

    fn code(val: &str) -> Option<String> {
        let code: String = val.chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect::<String>().to_ascii_uppercase();
        (!code.is_empty()).then_some(code)
    }

    /// Apply one `key=value` pair (already URL-decoded).
    fn apply(&mut self, key: &str, val: &str) {
        match key {
            "room" => self.set_room(val),
            "meter" => self.meter = val.parse().unwrap_or(0).min(100),
            "battle" => {
                self.battle = Self::code(val);
                self.join |= self.battle.is_some();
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

/// Signaling room: just the room code. Mode, AI count, arena and steering
/// are the host's choice, sent with the start, so nobody has to match
/// settings to meet. The number is the lobby protocol's generation.
pub fn room_path(room: Option<&str>, battle: Option<&str>, host_mode: bool) -> String {
    if let Some(code) = battle {
        return format!("starcon-lobby1-b{code}");
    }
    let kind = if host_mode { "-host" } else { "" };
    match room {
        Some(code) => format!("starcon-lobby1{kind}-r{code}"),
        None => format!("starcon-lobby1{kind}"),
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
    /// `Date.now()` of the last fetch, and whether it is still running.
    static TURN_FETCH: std::cell::Cell<(f64, bool)> = const { std::cell::Cell::new((0.0, false)) };
}

/// Relay logins last 6 h; get a new one when ours is older than an hour
/// (or never came).
#[cfg(target_arch = "wasm32")]
pub fn refresh_relay(signal: &SignalingOverride, ice: &IceOverride) {
    let (at, busy) = TURN_FETCH.with(|t| t.get());
    let old = js_sys::Date::now() - at > 3_600_000.0;
    if ice.turn_url.is_none() && !busy && (old || fetched_turn().is_none()) {
        prefetch_turn(&pick_signaling_url(signal));
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn refresh_relay(_: &SignalingOverride, _: &IceOverride) {}

/// No relay login is on its way.
#[cfg(target_arch = "wasm32")]
pub fn relay_settled(ice: &IceOverride) -> bool {
    ice.turn_url.is_some() || !TURN_FETCH.with(|t| t.get()).1
}

#[cfg(not(target_arch = "wasm32"))]
pub fn relay_settled(_: &IceOverride) -> bool {
    true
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
    TURN_FETCH.with(|t| t.set((js_sys::Date::now(), true)));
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
        TURN_FETCH.with(|t| t.set((t.get().0, false)));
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
///
/// `backup` skips the Cloudflare relay (used on every second retry).
/// Also returns the relay's name for the lobby screen.
fn build_ice_config(over: &IceOverride, backup: bool) -> (RtcIceServerConfig, &'static str) {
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
        return (RtcIceServerConfig { urls, username: None, credential: None }, "none");
    }
    if let Some(turn) = &over.turn_url {
        urls.push(turn.clone());
        (RtcIceServerConfig { urls, username: over.turn_user.clone(), credential: over.turn_cred.clone() }, "custom")
    } else if let Some((turn_urls, user, cred)) = fetched_turn().filter(|_| !backup) {
        // Short-lived Cloudflare TURN credentials minted by our signaling
        // Worker (`GET /turn`), fetched at startup.
        urls.extend(turn_urls);
        (RtcIceServerConfig { urls, username: Some(user), credential: Some(cred) }, "Cloudflare")
    } else {
        // Fallback: a metered.ca account (rotated per launch on WASM).
        let (user, cred) = next_turn_account()
            .or_else(|| TURN_ACCOUNTS.first().copied())
            .unwrap_or(("", ""));
        urls.push(TURN_HOST.to_string());
        (RtcIceServerConfig { urls, username: Some(user.to_string()), credential: Some(cred.to_string()) }, "backup")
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
pub(crate) fn capture_signal_override(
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
pub(crate) fn capture_signal_override(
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
        ("STARCON_BATTLE", "battle"),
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

pub struct NetplayPlugin;

impl Plugin for NetplayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LobbyRequest>()
            .init_resource::<SignalingOverride>()
            .init_resource::<IceOverride>()
            .init_resource::<NetLaunchParams>()
            .add_systems(Startup, capture_signal_override)
            .add_systems(Update, auto_join_from_menu.run_if(in_state(AppState::MainMenu)))
            // The socket must outlive the lobby: the match's channel dies
            // with it. It is dropped on the way back to the menu.
            .add_systems(OnEnter(AppState::MainMenu), drop_socket)
            .add_plugins(crate::netlobby::NetLobbyPlugin);
    }
}

/// Open the matchbox socket on this room. Two channels: 0 unreliable (the
/// match: high volume, latency sensitive), 1 reliable and ordered (the
/// lobby). Also returns the relay's name.
pub fn open_room(
    signal: &SignalingOverride,
    ice: &IceOverride,
    launch: &NetLaunchParams,
    battle: Option<&str>,
    backup_relay: bool,
) -> (MatchboxSocket, &'static str) {
    let url = format!("{}/{}", pick_signaling_url(signal), room_path(launch.room.as_deref(), battle, launch.host_mode));
    info!("netplay: opening matchbox socket → {url}");
    let (ice, relay) = build_ice_config(ice, backup_relay);
    info!("netplay: ICE servers: {:?}", ice.urls);
    let socket = MatchboxSocket::from(
        WebRtcSocketBuilder::new(url)
            .ice_server(ice)
            .add_channel(ChannelConfig::unreliable())
            .add_channel(ChannelConfig::reliable()),
    );
    (socket, relay)
}

/// `?join=1` (once per page load) or a match that fell apart before it
/// began: from the main menu straight into the lobby.
fn auto_join_from_menu(
    mut launch: ResMut<NetLaunchParams>,
    mut req: ResMut<LobbyRequest>,
    mut next: ResMut<NextState<AppState>>,
) {
    if launch.join {
        req.melee = launch.melee;
        req.heist = launch.heist;
        req.battle = launch.battle.take();
    } else if !req.rejoin {
        return;
    }
    req.rejoin = false;
    req.requested = true;
    next.set(AppState::LobbyOnline);
}

/// This player's own arena and steering, while a match uses the host's.
#[derive(Resource)]
struct OwnRules(bool, Option<crate::ship::AngularControl>);

/// Back on the main menu: done with that socket and everything built on it.
fn drop_socket(
    mut commands: Commands,
    own: Option<Res<OwnRules>>,
    mut arena: ResMut<crate::physics::ArenaSetting>,
    mut steering: ResMut<crate::ship::AngularControlOverride>,
    mut ai_level: ResMut<crate::ai::AiSlotDifficulty>,
) {
    commands.remove_resource::<crate::netcode::NetSocket>();
    commands.remove_resource::<crate::melee::RosterSync>();
    commands.remove_resource::<crate::ship_select::OnlineSelect>();
    // NetRole, LocalHandle and NetIdAllocator are read by always-on
    // systems: reset them to the solo defaults instead of removing them.
    commands.insert_resource(crate::netcode::NetRole::Solo);
    commands.insert_resource(crate::netcode::LocalHandle(0));
    commands.insert_resource(crate::netcode::NetIdAllocator::default());
    commands.remove_resource::<MatchboxSocket>();
    if let Some(own) = own {
        arena.bypass_change_detection().canon = own.0;
        *ai_level = default();
        steering.0 = own.1;
        commands.remove_resource::<OwnRules>();
    }
}

/// Same members, same plan: same seed everywhere.
fn plan_seed(plan: &crate::netlobby::Plan) -> u64 {
    use std::hash::{BuildHasher, Hash, Hasher};
    let mut hasher = bevy::platform::hash::FixedHasher::default().build_hasher();
    plan.members.hash(&mut hasher);
    plan.id.hash(&mut hasher);
    hasher.finish()
}

/// Everything needed to turn an agreed [`Plan`](crate::netlobby::Plan)
/// into a match.
#[derive(bevy::ecs::system::SystemParam)]
pub struct Handoff<'w> {
    difficulty: Res<'w, crate::ai::AiDifficulty>,
    ai_level: ResMut<'w, crate::ai::AiSlotDifficulty>,
    config: ResMut<'w, crate::ship::MatchConfig>,
    seed: ResMut<'w, crate::rng::MatchSeed>,
    pub next: ResMut<'w, NextState<AppState>>,
    pub launch: ResMut<'w, NetLaunchParams>,
    team_builder: ResMut<'w, crate::melee::TeamBuilder>,
    arena: ResMut<'w, crate::physics::ArenaSetting>,
    steering: ResMut<'w, crate::ship::AngularControlOverride>,
}

impl Handoff<'_> {
    /// Our arena (canon?), steering and AI difficulty, for a match we host.
    pub fn my_rules(&self) -> (bool, u8, u8) {
        (self.arena.canon, crate::ship::steering_key(), self.difficulty.key())
    }

    fn use_rules(&mut self, plan: &crate::netlobby::Plan) {
        use crate::ship::AngularControl;
        self.arena.bypass_change_detection().canon = plan.canon_arena;
        // Every peer flies the AI ships, so they must agree on the level.
        self.ai_level.0 = [Some(crate::ai::AiDifficulty::from_key(plan.ai_level)); 4];
        self.steering.0 = match plan.steering {
            0 => None,
            1 => Some(AngularControl::Classic),
            _ => Some(AngularControl::Inertial),
        };
    }

    /// An open battle (`netlobby::battle`) goes on with these players: the
    /// first time with the socket's match channel, later on the same one.
    pub fn begin_battle(
        &mut self,
        commands: &mut Commands,
        channel: std::sync::Arc<std::sync::Mutex<crate::rollnet::Mux>>,
        first: bool,
        plan: &crate::netlobby::Plan,
        epoch: u32,
        names: Vec<String>,
        our_id: PeerId,
        fleet: Vec<crate::ship::ShipClass>,
    ) {
        use crate::ship::{PlayerKind, SlotConfig};
        let Some(local_handle) = plan.members.iter().position(|p| *p == our_id) else { return };
        if first {
            commands.insert_resource(OwnRules(self.arena.canon, self.steering.0));
            commands.insert_resource(crate::rollnet::OnlineMatch);
            commands.insert_resource(crate::netcode::NetRole::Solo);
        }
        self.use_rules(plan);
        commands.insert_resource(crate::netcode::NetIdAllocator::default());
        commands.insert_resource(crate::rollnet::RollChannel {
            channel,
            peers: plan.members.clone(),
            names,
            local_handle,
            netsim: self.launch.netsim,
            // The session counts itself up by one when it starts.
            epoch: epoch.wrapping_sub(1),
            open: true,
        });
        commands.insert_resource(crate::netcode::LocalHandle(local_handle));
        let config = &mut *self.config;
        (config.boss, config.heist, config.invuln, config.melee) = (false, false, false, true);
        // Humans take the lowest slots, the AI ship comes after them.
        let humans = plan.members.len();
        config.slots = (0..(humans + plan.ai as usize).min(MAX_PLAYERS))
            .map(|i| SlotConfig {
                fleet: fleet.clone(),
                kind: if i == local_handle {
                    PlayerKind::Human
                } else if i < humans {
                    PlayerKind::Remote
                } else {
                    PlayerKind::Ai
                },
            })
            .collect();
        self.seed.0 = plan_seed(plan);
        // `Resetting` clears the field, then the match starts again.
        self.next.set(AppState::Resetting);
    }

    /// Set up the match. Every member runs this with the same `plan`.
    pub fn begin(
        &mut self,
        commands: &mut Commands,
        socket: &mut MatchboxSocket,
        plan: &crate::netlobby::Plan,
        names: Vec<String>,
        our_id: PeerId,
    ) -> Result<(), &'static str> {
        use crate::ship::{PlayerKind, ShipClass, SlotConfig};
        let peer_ids = plan.members.clone();
        let humans = peer_ids.len();
        let (melee, heist) = (plan.mode == 1, plan.mode == 2);
        let local_handle = peer_ids.iter().position(|p| *p == our_id).ok_or("not in the match")?;
        let net_channel = socket.take_channel(0).map_err(|_| "no match channel")?;
        let rollback_mode = !self.launch.host_mode;

        // The host's arena and steering, for this match only: skipping
        // change detection keeps the arena out of the saved settings.
        commands.insert_resource(OwnRules(self.arena.canon, self.steering.0));
        self.use_rules(plan);

        if self.launch.netsim.enabled() {
            info!("netplay: network simulator ON: {:?}", self.launch.netsim);
        }
        let role = crate::netcode::elect_role(our_id, &peer_ids);
        commands.insert_resource(crate::netcode::NetIdAllocator::default());
        commands.insert_resource(crate::rollnet::OnlineMatch);
        if rollback_mode {
            // Every peer simulates everything (role Solo); only inputs
            // cross the wire, via a GGRS session per match.
            commands.insert_resource(crate::rollnet::RollChannel {
                channel: std::sync::Arc::new(std::sync::Mutex::new(crate::rollnet::Mux::new(net_channel))),
                peers: peer_ids.clone(),
                names,
                local_handle,
                netsim: self.launch.netsim,
                epoch: 0,
                open: false,
            });
            commands.insert_resource(crate::netcode::NetRole::Solo);
        } else {
            let remotes = peer_ids.iter().copied().filter(|p| *p != our_id).collect();
            commands.insert_resource(role);
            commands.insert_resource(crate::netcode::NetSocket::new(net_channel, remotes, peer_ids.clone(), self.launch.netsim));
        }
        commands.insert_resource(crate::netcode::LocalHandle(local_handle));

        // Humans take the lowest slots (peer i = slot i), AI the rest.
        let ai_count = if heist { 0 } else { (plan.ai as usize).min(MAX_PLAYERS.saturating_sub(humans)) };
        let config = &mut *self.config;
        config.boss = false;
        config.heist = heist;
        if heist {
            config.invuln = false;
        }
        let palette = [ShipClass::Earcr, ShipClass::Spael, ShipClass::Yehte, ShipClass::Chmav];
        config.slots = (0..humans + ai_count)
            .map(|i| SlotConfig {
                fleet: vec![palette[i.min(3)]],
                kind: if i == local_handle {
                    PlayerKind::Human
                } else if i < humans {
                    PlayerKind::Remote
                } else {
                    PlayerKind::Ai
                },
            })
            .collect();

        // Same members, same plan: same seed everywhere.
        self.seed.0 = plan_seed(plan);
        info!(
            "netplay: session up — role = {:?}, {} humans + {} AI, local handle = {}, seed = {:#x}, mode = {}",
            role,
            humans,
            ai_count,
            local_handle,
            self.seed.0,
            if rollback_mode { "rollback" } else { "host" }
        );
        // Fleet melee builds fleets first, everything else picks one ship;
        // both are exchanged before the match starts.
        config.melee = false;
        if melee {
            self.team_builder.begin_online(local_handle);
            self.next.set(AppState::TeamSelect);
        } else if rollback_mode {
            commands.insert_resource(crate::ship_select::OnlineSelect { local: local_handle });
            commands.insert_resource(crate::melee::RosterSync { local: local_handle, ..default() });
            self.next.set(AppState::ShipSelect);
        } else {
            self.next.set(AppState::InMatch);
        }
        Ok(())
    }
}
