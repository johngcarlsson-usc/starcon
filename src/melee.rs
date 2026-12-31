//! Fleet/team melee mode.
//!
//! Two flavours of UI:
//!  - **Team builder** (`AppState::TeamSelect`): each player assembles a
//!    team of ships from the full roster. There's no point budget (honor
//!    system) — just a live counter of ship count and total TWCost. Local
//!    melee builds every player's team in sequence on one screen.
//!  - **Mid-match pick** (`AppState::InMatch`, melee only): when your
//!    active ship dies and you still have ships in reserve, the sim pauses
//!    and you pick your next ship from the survivors (SC2 super-melee
//!    style). Picking deploys it and removes it from your pool; a player
//!    whose pool empties is eliminated. Last team standing wins.
//!
//! Works on touch (tap the ship buttons / on-screen turn+fire) and on the
//! keyboard (arrows + Space/Enter in the builder; each player's own
//! turn/fire keys drive their mid-match pick).

use bevy::prelude::*;

use crate::collider::ShipColliders;
use crate::input::{INPUT_BACKWARD, INPUT_THRUST, INPUT_FIRE, INPUT_LEFT, INPUT_RIGHT, INPUT_SPECIAL};
use crate::ship::{
    spawn_class, MatchConfig, PlayerKind, Ship, ShipCatalog, ShipClass, SlotConfig, ALL_CLASSES,
};
use crate::AppState;

pub struct MeleePlugin;

impl Plugin for MeleePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TeamBuilder>()
            .init_resource::<FleetMatch>()
            // Team builder screen.
            .add_systems(
                OnEnter(AppState::TeamSelect),
                (spawn_team_builder_ui, |mut c: Commands| c.insert_resource(RosterSync::default())),
            )
            // Keep answering roster packets briefly after the match
            // starts, for a peer that hasn't seen our acknowledgement.
            .add_systems(
                Update,
                roster_linger.run_if(in_state(AppState::InMatch)).run_if(resource_exists::<RosterSync>),
            )
            .add_systems(OnExit(AppState::TeamSelect), despawn_team_builder_ui)
            .add_systems(
                Update,
                (
                    tb_handle_buttons,
                    tb_handle_keyboard,
                    online_roster_exchange,
                    rollback_roster_exchange,
                    tb_update_ui,
                )
                    .run_if(in_state(AppState::TeamSelect)),
            )
            // In-match fleet logic.
            .add_systems(OnEnter(AppState::InMatch), (init_fleet_pools, spawn_melee_hud))
            // Authoritative (host / solo): detect deaths and drive the
            // pick from SlotInputs, which already merges local keys, touch,
            // and forwarded network input per slot. On FixedUpdate so the
            // just-pressed edges line up with the input producer.
            .add_systems(
                FixedUpdate,
                (melee_manage_respawn, melee_pick_input)
                    .chain()
                    .after(crate::input::SlotInputProducerSet)
                    .run_if(in_state(AppState::InMatch))
                    .run_if(crate::netcode::role_is_authoritative),
            )
            // Guest mirrors the host's melee state + swaps ships from
            // snapshots; rendering runs on both peers.
            .add_systems(
                Update,
                (
                    guest_melee_apply,
                    melee_picker_ui,
                    melee_picker_click,
                    update_melee_hud,
                )
                    .chain()
                    .run_if(in_state(AppState::InMatch)),
            )
            .add_systems(OnExit(AppState::InMatch), melee_cleanup);
    }
}

// ===========================================================================
//  Resources
// ===========================================================================

/// State of the team-builder screen.
#[derive(Resource, Default, Clone)]
pub struct TeamBuilder {
    pub active: bool,
    /// Number of teams to build (local melee builds them in sequence).
    pub num_players: usize,
    /// Online melee: only the local team is built here (phase 2).
    pub online: bool,
    /// Which player (0-based) is currently building.
    pub current: usize,
    /// The assembled fleet for each player.
    pub fleets: Vec<Vec<ShipClass>>,
    /// Keyboard highlight into `ALL_CLASSES`.
    pub cursor: usize,
    /// Online: the local peer's match slot (where its fleet goes).
    pub local_slot: usize,
    /// Online: the local fleet is locked in and being exchanged.
    pub submitted: bool,
    /// Solo fleet melee: one human fleet vs a random AI fleet of about
    /// the same point total.
    pub vs_ai: bool,
}

impl TeamBuilder {
    /// Begin a fresh local team-build for `num_players` teams.
    pub fn begin(&mut self, num_players: usize, online: bool) {
        self.active = true;
        self.num_players = num_players.max(1);
        self.online = online;
        self.current = 0;
        self.fleets = vec![Vec::new(); self.num_players];
        self.cursor = 0;
        self.local_slot = 0;
        self.submitted = false;
        self.vs_ai = false;
    }
    /// Begin an online build: just the local peer's one fleet, destined
    /// for match slot `local_slot`. Roster exchange fills the rest.
    pub fn begin_online(&mut self, local_slot: usize) {
        self.begin(1, true);
        self.local_slot = local_slot;
    }
}

/// Runtime state of a melee match: each slot's not-yet-deployed pool plus
/// the per-slot "choosing next ship" / "eliminated" flags.
#[derive(Resource, Default, Clone)]
pub struct FleetMatch {
    pub active: bool,
    /// Open battle: every ship is always available and nobody is ever out.
    pub endless: bool,
    /// Ships lost per slot (counted in an open battle).
    pub lost: [u16; 4],
    /// Ships still in reserve per slot (the deployed ship is not here).
    pub pool: [Vec<ShipClass>; 4],
    /// Slot is currently choosing its next ship (sim is paused).
    pub choosing: [bool; 4],
    /// Selection cursor into `pool[slot]` for the choosing player.
    pub cursor: [usize; 4],
    /// Slot has run out of ships (its last ship died with an empty pool).
    pub eliminated: [bool; 4],
    /// We've observed a living ship for this slot at least once — guards
    /// the startup frame before `spawn_match`'s ships exist.
    pub seen_alive: [bool; 4],
    /// A ship was just deployed for this slot; ignore its momentary
    /// absence until the new entity actually appears.
    pub deploying: [bool; 4],
    /// Held button bits seen last tick for a choosing slot, used to
    /// derive press edges locally. We can't use `SlotInputs.just_pressed`
    /// for a *remote* slot: `NetInputs.previous` is rotated before the
    /// remote slot's `current` is filled (in a later schedule), so its
    /// edge is always zero. `held` is reliable, so we edge-detect here.
    pub pick_prev: [u8; 4],
    /// False until we've captured a baseline `pick_prev` for the current
    /// choice — so a fire button still held from the moment of death
    /// doesn't instantly deploy the next ship.
    pub pick_armed: [bool; 4],
}

// ===========================================================================
//  Spawn geometry (mirror of spawn_match's compass table)
// ===========================================================================

fn compass(slot: usize) -> (Vec2, f32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    match slot % 4 {
        0 => (Vec2::new(-740.0, 0.0), -FRAC_PI_2),
        1 => (Vec2::new(740.0, 0.0), FRAC_PI_2),
        2 => (Vec2::new(0.0, -740.0), 0.0),
        _ => (Vec2::new(0.0, 740.0), PI),
    }
}

// ===========================================================================
//  Team-builder UI
// ===========================================================================

#[derive(Component, Clone)]
struct TeamBuilderRoot;
#[derive(Component, Clone)]
struct TbTitle;
#[derive(Component, Clone)]
struct TbStatus;
#[derive(Component, Clone)]
struct TbFleetList;
#[derive(Component, Clone, Copy)]
struct PickShip(ShipClass);
#[derive(Component, Clone, Copy)]
enum TbAction {
    Done,
    Clear,
}

/// Fleet strip under the detail panel (rebuilt when the fleet changes).
#[derive(Component, Clone)]
struct TbFleetStrip;

fn spawn_team_builder_ui(
    mut commands: Commands,
    catalog: Res<ShipCatalog>,
    windows: Query<&Window>,
    fonts: Res<crate::ui_theme::UiFonts>,
    assets: Res<AssetServer>,
) {
    use crate::ui_theme as th;
    let s = th::ui_scale(&windows).min(1.0);
    let portrait = windows.single().map(|w| w.width() < w.height()).unwrap_or(false);

    commands
        .spawn((
            TeamBuilderRoot,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(0.0),
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(12.0 * s),
                padding: UiRect::all(Val::Px(18.0 * s)),
                ..default()
            },
            BackgroundColor(th::SCREEN_BG),
        ))
        .with_children(|root| {
            // Header: title + live ship count / points.
            root.spawn(Node {
                margin: UiRect::left(Val::Px(46.0 * s)),
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::FlexEnd,
                flex_wrap: FlexWrap::Wrap,
                ..default()
            })
            .with_children(|h| {
                h.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|t| {
                    t.spawn((Text::new("BUILD YOUR FLEET"), TbTitle, fonts.display(28.0 * s), TextColor(th::TEXT)));
                    t.spawn((Text::new("FLEET MELEE"), fonts.display_light(12.0 * s), TextColor(th::ACCENT)));
                });
                h.spawn((Text::new(""), TbStatus, fonts.bold(20.0 * s), TextColor(th::AMBER)));
            });

            // Fleet strip: the ships added so far.
            root.spawn((
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(10.0 * s),
                    min_height: Val::Px(52.0 * s),
                    padding: UiRect::axes(Val::Px(12.0 * s), Val::Px(4.0 * s)),
                    border: UiRect::left(Val::Px(3.0)),
                    border_radius: BorderRadius::all(Val::Px(8.0 * s)),
                    ..default()
                },
                BackgroundColor(th::PANEL),
                BorderColor::all(th::ACCENT),
            ))
            .with_children(|f| {
                f.spawn((Text::new("YOUR FLEET"), fonts.display_light(11.0 * s), TextColor(th::ACCENT)));
                f.spawn((
                    TbFleetStrip,
                    Node {
                        flex_wrap: FlexWrap::Wrap,
                        column_gap: Val::Px(4.0 * s),
                        row_gap: Val::Px(4.0 * s),
                        ..default()
                    },
                ));
                f.spawn((Text::new(""), TbFleetList, fonts.body(14.0 * s), TextColor(th::TEXT_DIM)));
            });

            root.spawn(Node {
                flex_grow: 1.0,
                min_height: Val::Px(0.0),
                column_gap: Val::Px(16.0 * s),
                row_gap: Val::Px(12.0 * s),
                flex_direction: if portrait { FlexDirection::Column } else { FlexDirection::Row },
                ..default()
            })
            .with_children(|body| {
                body.spawn((
                    crate::ship_select::ScrollGrid,
                    Node {
                        flex_grow: 1.0,
                        min_height: Val::Px(0.0),
                        flex_wrap: FlexWrap::Wrap,
                        align_content: AlignContent::FlexStart,
                        justify_content: JustifyContent::FlexStart,
                        column_gap: Val::Px(6.0 * s),
                        row_gap: Val::Px(6.0 * s),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollPosition::default(),
                ))
                .with_children(|grid| {
                    crate::ship_select::spawn_grouped_cards(grid, &fonts, &assets, &catalog, s, PickShip);
                });
                body.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(10.0 * s),
                    width: if portrait { Val::Percent(100.0) } else { Val::Px(360.0 * s) },
                    flex_shrink: 0.0,
                    min_height: Val::Px(0.0),
                    ..default()
                })
                .with_children(|side| {
                    crate::ship_select::spawn_detail_panel(side, &fonts, &catalog, s, Val::Percent(100.0));
                });
            });

            // Footer.
            root.spawn(Node {
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(8.0 * s),
                ..default()
            })
            .with_children(|f| {
                f.spawn((
                    Text::new("Tap a ship, tap again to add    Tap a fleet ship to remove it    Arrows + Space: add    Backspace: remove last    Enter: done"),
                    fonts.body(13.0 * s),
                    TextColor(th::TEXT_FAINT),
                ));
                f.spawn(Node { column_gap: Val::Px(10.0 * s), ..default() }).with_children(|row| {
                    th::spawn_text_button(row, &fonts, TbAction::Clear, "CLEAR", th::TEXT_DIM, Val::Auto, 40.0 * s, 16.0 * s);
                    th::spawn_text_button(row, &fonts, TbAction::Done, "DONE", th::AMBER, Val::Px(140.0 * s), 40.0 * s, 18.0 * s);
                });
            });
        });
}

fn despawn_team_builder_ui(
    mut commands: Commands,
    q: Query<Entity, With<TeamBuilderRoot>>,
) {
    for e in &q {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }
}

/// A ship chip in the "YOUR FLEET" strip; clicking it removes that ship.
#[derive(Component)]
struct TbFleetChip(usize);

fn tb_handle_buttons(
    chips: Query<(&Interaction, &TbFleetChip), Changed<Interaction>>,
    picks: Query<(&Interaction, &PickShip), Changed<Interaction>>,
    actions: Query<(&Interaction, &TbAction), Changed<Interaction>>,
    catalog: Res<ShipCatalog>,
    mut tb: ResMut<TeamBuilder>,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
) {
    // First tap highlights a ship (and shows its details); tapping the
    // highlighted ship again adds it. A scroll drag that starts on a
    // card therefore can't add ships by accident.
    for (interaction, pick) in &picks {
        if matches!(interaction, Interaction::Pressed) {
            let idx = ALL_CLASSES.iter().position(|c| *c == pick.0).unwrap_or(0);
            if tb.cursor == idx {
                add_ship(&mut tb, pick.0);
            } else {
                tb.cursor = idx;
            }
        }
    }
    if !(tb.online && tb.submitted) {
        let mut remove: Option<usize> = None;
        for (interaction, chip) in &chips {
            if matches!(interaction, Interaction::Pressed) {
                remove = Some(chip.0);
            }
        }
        if let Some(i) = remove {
            let cur = tb.current;
            if let Some(f) = tb.fleets.get_mut(cur) {
                if i < f.len() {
                    f.remove(i);
                }
            }
        }
    }
    for (interaction, action) in &actions {
        if !matches!(interaction, Interaction::Pressed) {
            continue;
        }
        match action {
            TbAction::Clear => {
                let cur = tb.current;
                if let Some(f) = tb.fleets.get_mut(cur) {
                    f.clear();
                }
            }
            TbAction::Done => confirm_player(&mut tb, &mut config, &mut next, &catalog),
        }
    }
}

fn tb_handle_keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    catalog: Res<ShipCatalog>,
    cards: Query<(&crate::ship_select::ShipCard, &ComputedNode, &UiGlobalTransform)>,
    mut scroll: ResMut<crate::ship_select::ScrollToCard>,
    mut tb: ResMut<TeamBuilder>,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
) {
    let n = ALL_CLASSES.len();
    // Left/right walk the grid's (grouped) order; up/down go to the
    // nearest card in the row above/below.
    let order = crate::ship_select::grid_order(&catalog);
    let cur = ALL_CLASSES[tb.cursor.min(n - 1)];
    let pos = order.iter().position(|c| *c == cur).unwrap_or(0);
    let m = order.len().max(1);
    let mut to = None;
    if keys.just_pressed(KeyCode::ArrowRight) {
        to = order.get((pos + 1) % m).copied();
    }
    if keys.just_pressed(KeyCode::ArrowLeft) {
        to = order.get((pos + m - 1) % m).copied();
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        to = crate::ship_select::card_vertical(&cards, cur, true);
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        to = crate::ship_select::card_vertical(&cards, cur, false);
    }
    if let Some(class) = to {
        tb.cursor = ALL_CLASSES.iter().position(|c| *c == class).unwrap_or(0);
        scroll.0 = Some(class);
    }
    if keys.just_pressed(KeyCode::Space) {
        let class = ALL_CLASSES[tb.cursor.min(n - 1)];
        add_ship(&mut tb, class);
    }
    if keys.just_pressed(KeyCode::Backspace) {
        let cur = tb.current;
        if let Some(f) = tb.fleets.get_mut(cur) {
            f.pop();
        }
    }
    if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter) {
        confirm_player(&mut tb, &mut config, &mut next, &catalog);
    }
}

fn add_ship(tb: &mut TeamBuilder, class: ShipClass) {
    let cur = tb.current;
    if let Some(f) = tb.fleets.get_mut(cur) {
        f.push(class);
    }
}

/// Finish the current player's fleet: advance to the next player, or
/// start the match once everyone has a team. A fleet must have at least
/// one ship.
fn confirm_player(
    tb: &mut TeamBuilder,
    config: &mut MatchConfig,
    next: &mut NextState<AppState>,
    catalog: &ShipCatalog,
) {
    if tb.fleets.get(tb.current).map(|f| f.is_empty()).unwrap_or(true) {
        return;
    }
    if tb.online {
        // Lock in the local fleet; `online_roster_exchange` broadcasts it
        // and starts the match once both peers' rosters are in.
        tb.submitted = true;
        info!("melee: local fleet submitted, exchanging rosters");
        return;
    }
    if tb.current + 1 < tb.num_players {
        tb.current += 1;
        tb.cursor = 0;
        return;
    }
    // All teams built — assemble the match.
    let slots: Vec<SlotConfig> = tb
        .fleets
        .iter()
        .map(|f| {
            let fleet = if f.is_empty() {
                vec![ShipClass::Earcr]
            } else {
                f.clone()
            };
            SlotConfig::fleet_human(fleet)
        })
        .collect();
    let mut slots = slots;
    if tb.vs_ai {
        slots.push(SlotConfig::fleet_ai(random_fleet_like(&slots[0].fleet, catalog)));
    }
    *config = MatchConfig { slots, melee: true, boss: false, invuln: false, heist: false };
    tb.active = false;
    info!("melee: starting match with {} fleets", config.slots.len());
    next.set(AppState::InMatch);
}

/// A random fleet for the AI: the same number of ships as `like`, with
/// a point total close to it (best of a few random draws). Menu-time
/// only, so it uses a wall-clock seed, not the sim RNG.
fn random_fleet_like(like: &[ShipClass], catalog: &ShipCatalog) -> Vec<ShipClass> {
    #[cfg(target_arch = "wasm32")]
    let seed = (js_sys::Math::random() * u64::MAX as f64) as u64 ^ js_sys::Date::now() as u64;
    #[cfg(not(target_arch = "wasm32"))]
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(7);
    let mut h = seed;
    let mut next = || {
        h = crate::rng::mix64(h.wrapping_add(0x9e37_79b9_7f4a_7c15));
        h
    };
    let n = like.len().max(1);
    let target: i32 = like.iter().map(|c| catalog.cost_of(*c)).sum();
    let mut best: Option<(i32, Vec<ShipClass>)> = None;
    for _ in 0..200 {
        let fleet: Vec<ShipClass> =
            (0..n).map(|_| ALL_CLASSES[(next() % ALL_CLASSES.len() as u64) as usize]).collect();
        let off = (fleet.iter().map(|c| catalog.cost_of(*c)).sum::<i32>() - target).abs();
        if best.as_ref().is_none_or(|(b, _)| off < *b) {
            best = Some((off, fleet));
        }
    }
    best.map(|b| b.1).unwrap_or_else(|| vec![ShipClass::Spael])
}

/// Online-melee roster handshake (runs in TeamSelect). Once the local
/// fleet is submitted, broadcast it every frame (self-healing over the
/// unreliable channel), fold in peers' rosters as they arrive, and start
/// the match after a short grace once every remote slot's roster is in.
fn online_roster_exchange(
    tb: Res<TeamBuilder>,
    sock: Option<ResMut<crate::netcode::NetSocket>>,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
    mut grace: Local<u32>,
) {
    if !tb.online {
        return;
    }
    let Some(mut sock) = sock else {
        return;
    };

    // Fold in any rosters we've received into the match config.
    for slot in 0..config.slots.len().min(4) {
        if let Some(classes) = sock.received_rosters[slot].clone() {
            if !classes.is_empty() {
                config.slots[slot].fleet = classes
                    .iter()
                    .map(|i| crate::ship::class_from_index(*i))
                    .collect();
            }
        }
    }

    if !tb.submitted {
        *grace = 0;
        return;
    }

    // Put our own fleet into the config and broadcast it.
    let my_fleet: Vec<ShipClass> = match tb.fleets.first() {
        Some(f) if !f.is_empty() => f.clone(),
        _ => vec![ShipClass::Earcr],
    };
    if let Some(s) = config.slots.get_mut(tb.local_slot) {
        s.fleet = my_fleet.clone();
    }
    let classes: Vec<u8> = my_fleet
        .iter()
        .map(|c| crate::ship::class_to_index(*c))
        .collect();
    let msg = crate::netcode::NetMessage::FleetRoster {
        slot: tb.local_slot as u8,
        classes,
    };
    if let Ok(bytes) = bincode::serde::encode_to_vec(&msg, bincode::config::standard()) {
        sock.send_all(&bytes);
    }

    // Ready when every *remote* slot has sent a roster.
    let remotes_ready = config.slots.iter().enumerate().all(|(i, s)| {
        !matches!(s.kind, PlayerKind::Remote)
            || sock
                .received_rosters
                .get(i)
                .map(|r| r.is_some())
                .unwrap_or(false)
    });
    if remotes_ready {
        // Keep broadcasting a little longer so the peer reliably gets our
        // roster before we stop sending (no explicit ack on the
        // unreliable channel).
        *grace += 1;
        if *grace > 40 {
            config.melee = true;
            info!("melee: rosters exchanged, starting online match");
            next.set(AppState::InMatch);
        }
    } else {
        *grace = 0;
    }
}

/// Rollback-mode roster handshake state (control packets over the
/// shared channel; see `rollnet::Mux::send_control`).
#[derive(Resource, Default)]
pub struct RosterSync {
    /// Fleet (class indices) per human slot, as received / our own.
    pub rosters: [Option<Vec<u8>>; 4],
    /// Slot reported having every roster.
    pub has_all: [bool; 4],
    /// Real time at which we stop resending after the match started.
    pub linger_until: Option<f64>,
    /// Our own slot.
    pub local: usize,
}

/// Packet: [slot, has_all, n, classes…].
fn roster_packet(slot: usize, has_all: bool, classes: &[u8]) -> Vec<u8> {
    let mut v = vec![slot as u8, has_all as u8, classes.len().min(255) as u8];
    v.extend(classes.iter().take(255));
    v
}

pub(crate) fn roster_pump(sync: &mut RosterSync, chan: &crate::rollnet::RollChannel, local_slot: usize, submitted: bool) {
    let humans = chan.peers.len().min(4);
    let mut mux = chan.channel.lock().unwrap();
    for (_, pkt) in mux.recv_control() {
        if pkt.len() < 3 {
            continue;
        }
        let (slot, has_all, n) = (pkt[0] as usize, pkt[1] != 0, pkt[2] as usize);
        if slot >= humans || slot == local_slot || pkt.len() < 3 + n {
            continue;
        }
        sync.rosters[slot] = Some(pkt[3..3 + n].to_vec());
        sync.has_all[slot] |= has_all;
    }
    if !submitted {
        return;
    }
    let all_in = (0..humans).all(|i| sync.rosters[i].is_some());
    sync.has_all[local_slot] = all_in;
    if let Some(mine) = &sync.rosters[local_slot] {
        mux.send_control(&roster_packet(local_slot, all_in, mine), &chan.remotes());
    }
}

/// Online melee roster exchange in rollback mode. Each peer broadcasts
/// its fleet plus "I have every roster" until every peer says so; then
/// all start the match with identical fleets. Resent every frame, so it
/// survives packet loss without a reliable channel.
fn rollback_roster_exchange(
    tb: Res<TeamBuilder>,
    chan: Option<Res<crate::rollnet::RollChannel>>,
    sync: Option<ResMut<RosterSync>>,
    time: Res<Time<Real>>,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
) {
    let (Some(chan), Some(mut sync)) = (chan, sync) else {
        return;
    };
    if !tb.online {
        return;
    }
    let local = tb.local_slot;
    sync.local = local;
    if tb.submitted && sync.rosters[local].is_none() {
        let fleet: Vec<ShipClass> = match tb.fleets.first() {
            Some(f) if !f.is_empty() => f.clone(),
            _ => vec![ShipClass::Earcr],
        };
        sync.rosters[local] = Some(fleet.iter().map(|c| crate::ship::class_to_index(*c)).collect());
    }
    roster_pump(&mut sync, &chan, local, tb.submitted);
    let humans = chan.peers.len().min(4);
    if !tb.submitted || !(0..humans).all(|i| sync.has_all[i]) {
        return;
    }
    for slot in 0..humans {
        if let (Some(r), Some(s)) = (&sync.rosters[slot], config.slots.get_mut(slot)) {
            s.fleet = r.iter().map(|i| crate::ship::class_from_index(*i)).collect();
        }
    }
    config.melee = true;
    sync.linger_until = Some(time.elapsed_secs_f64() + 3.0);
    info!("melee: rosters exchanged (rollback), starting online match");
    next.set(AppState::InMatch);
}

fn roster_linger(
    mut commands: Commands,
    chan: Option<Res<crate::rollnet::RollChannel>>,
    mut sync: ResMut<RosterSync>,
    time: Res<Time<Real>>,
) {
    let Some(chan) = chan else {
        commands.remove_resource::<RosterSync>();
        return;
    };
    let local = sync.local;
    roster_pump(&mut sync, &chan, local, true);
    if sync.linger_until.is_none_or(|t| time.elapsed_secs_f64() > t) {
        commands.remove_resource::<RosterSync>();
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn tb_update_ui(
    tb: Res<TeamBuilder>,
    catalog: Res<ShipCatalog>,
    assets: Res<AssetServer>,
    fonts: Res<crate::ui_theme::UiFonts>,
    windows: Query<&Window>,
    mut commands: Commands,
    mut titles: Query<&mut Text, (With<TbTitle>, Without<TbStatus>, Without<TbFleetList>)>,
    mut status: Query<&mut Text, (With<TbStatus>, Without<TbTitle>, Without<TbFleetList>)>,
    mut fleet_list: Query<&mut Text, (With<TbFleetList>, Without<TbTitle>, Without<TbStatus>)>,
    mut tiles: Query<(&PickShip, &mut crate::ui_theme::GlowButton, &Interaction)>,
    strip: Query<Entity, With<TbFleetStrip>>,
    mut target: ResMut<crate::ship_select::ShipDetailTarget>,
    mut shown_fleet: Local<Option<(usize, Vec<ShipClass>)>>,
    (chan, sync): (Option<Res<crate::rollnet::RollChannel>>, Option<Res<RosterSync>>),
) {
    use crate::ui_theme as th;
    let fleet = tb.fleets.get(tb.current);
    let count = fleet.map(|f| f.len()).unwrap_or(0);
    let points: i32 = fleet
        .map(|f| f.iter().map(|c| catalog.cost_of(*c)).sum())
        .unwrap_or(0);
    let color = th::player_color(if tb.online { tb.local_slot } else { tb.current });

    let title = if tb.vs_ai {
        "BUILD YOUR FLEET  -  VS AI".to_string()
    } else {
        format!("PLAYER {}  -  BUILD YOUR FLEET", (if tb.online { tb.local_slot } else { tb.current }) + 1)
    };
    if let Ok(mut t) = titles.single_mut() {
        if t.0 != title {
            t.0 = title;
        }
    }
    let st = if tb.online && tb.submitted {
        let who: Vec<String> = chan.iter().zip(&sync).flat_map(|(c, s)| {
            (0..c.peers.len().min(4))
                .filter(|i| *i != tb.local_slot && s.rosters[*i].is_none())
                .map(|i| c.name_of(c.peers[i]))
                .collect::<Vec<_>>()
        }).collect();
        if who.is_empty() { "Launching...".to_string() } else { format!("Waiting for {}...", who.join(", ")) }
    } else {
        format!("{count} ships    {points} pts")
    };
    if let Ok(mut t) = status.single_mut() {
        if t.0 != st {
            t.0 = st;
        }
    }
    let hint = if count == 0 { "Empty - add at least one ship" } else { "" };
    if let Ok(mut t) = fleet_list.single_mut() {
        if t.0 != hint {
            t.0 = hint.to_string();
        }
    }

    // Cursor highlight + hover preview.
    let highlit = ALL_CLASSES.get(tb.cursor).copied();
    let mut hovered = None;
    for (pick, mut b, interaction) in &mut tiles {
        let sel = Some(pick.0) == highlit;
        if b.selected != sel || b.accent != color {
            b.selected = sel;
            b.accent = color;
        }
        if *interaction != Interaction::None {
            hovered = Some(pick.0);
        }
    }
    let want = crate::ship_select::ShipDetailTarget { class: hovered.or(highlit), slot: tb.current };
    if *target != want {
        *target = want;
    }

    // Fleet strip: small art chips for the ships added so far.
    let key = (tb.current, fleet.cloned().unwrap_or_default());
    if shown_fleet.as_ref() != Some(&key) {
        let s = th::ui_scale(&windows).min(1.0);
        if let Ok(strip) = strip.single() {
            commands.entity(strip).despawn_children();
            commands.entity(strip).with_children(|row| {
                for (i, class) in key.1.iter().enumerate() {
                    row.spawn((
                        Button,
                        TbFleetChip(i),
                        Node {
                            width: Val::Px(44.0 * s),
                            height: Val::Px(44.0 * s),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(6.0 * s)),
                            ..default()
                        },
                        BackgroundColor(th::PANEL_HI),
                        BorderColor::all(color.with_alpha(0.6)),
                    ))
                    .with_children(|c| {
                        c.spawn((
                            ImageNode::new(assets.load(crate::ship_select::ship_art_path(*class))),
                            Node { height: Val::Px(34.0 * s), max_width: Val::Px(40.0 * s), ..default() },
                        ));
                    });
                }
                if key.1.is_empty() {
                    row.spawn((Text::new(""), fonts.body(12.0 * s)));
                }
            });
        }
        *shown_fleet = Some(key);
    }
}

// ===========================================================================
//  In-match fleet logic
// ===========================================================================

/// True when this melee slot opens with a ship pick instead of deploying
/// `fleet[0]` straight away.
pub(crate) fn melee_opening_pick(cfg: &crate::ship::SlotConfig) -> bool {
    cfg.fleet.len() > 1
}

pub(crate) fn init_fleet_pools(
    config: Res<MatchConfig>,
    battle: Res<crate::netlobby::battle::Battle>,
    mut fleet: ResMut<FleetMatch>,
) {
    *fleet = FleetMatch::default();
    fleet.active = config.melee;
    fleet.endless = config.melee && battle.active();
    if !config.melee {
        return;
    }
    for (slot, cfg) in config.slots.iter().enumerate().take(4) {
        // SC2 super-melee: with more than one ship, the player picks the
        // opening ship from the whole fleet (spawn_match skips the slot).
        // A one-ship fleet just deploys it.
        if melee_opening_pick(cfg) {
            fleet.pool[slot] = cfg.fleet.clone();
            fleet.choosing[slot] = true;
            fleet.cursor[slot] = 0;
            fleet.pick_armed[slot] = false;
        } else {
            fleet.pool[slot] = cfg.fleet.iter().skip(1).copied().collect();
        }
    }
    info!(
        "melee: pools = {:?}",
        fleet.pool.iter().map(|p| p.len()).collect::<Vec<_>>()
    );
}

/// Detect a slot whose ship has died and either start its next-ship
/// choice (pool non-empty) or mark it eliminated (pool empty).
fn melee_manage_respawn(
    ships: Query<&Ship>,
    config: Res<MatchConfig>,
    mut fleet: ResMut<FleetMatch>,
) {
    if !fleet.active {
        return;
    }
    let mut has = [false; 4];
    for s in &ships {
        if s.player_slot < 4 {
            has[s.player_slot] = true;
        }
    }
    let n = config.slot_count().min(4);
    for slot in 0..n {
        if has[slot] {
            fleet.seen_alive[slot] = true;
            fleet.deploying[slot] = false;
            continue;
        }
        // No living ship in this slot right now.
        if !fleet.seen_alive[slot]
            || fleet.deploying[slot]
            || fleet.eliminated[slot]
            || fleet.choosing[slot]
        {
            continue;
        }
        if fleet.pool[slot].is_empty() {
            fleet.eliminated[slot] = true;
            info!("melee: P{} eliminated (fleet wiped)", slot + 1);
        } else {
            fleet.choosing[slot] = true;
            fleet.lost[slot] = fleet.lost[slot].saturating_add(1);
            if !fleet.endless {
                fleet.cursor[slot] = 0;
            }
            // Re-arm so the first pick tick captures a baseline instead
            // of acting on whatever's held at the instant of death.
            fleet.pick_armed[slot] = false;
            info!("melee: P{} choosing next ship", slot + 1);
        }
    }
}

/// Drive the next-ship pick for the lowest-index choosing slot. Human
/// slots steer with their own turn keys + fire to deploy; AI auto-picks.
#[allow(clippy::too_many_arguments)]
fn melee_pick_input(
    slot_inputs: Res<crate::input::SlotInputs>,
    config: Res<MatchConfig>,
    catalog: Res<ShipCatalog>,
    assets: Res<AssetServer>,
    colliders: Res<ShipColliders>,
    mut fleet: ResMut<FleetMatch>,
    mut commands: Commands,
    mut rng: ResMut<crate::rng::GameRng>,
    ships: Query<(&crate::ship::Ship, &avian2d::prelude::Position)>,
    planets: Query<&avian2d::prelude::Position, With<crate::ship::Planet>>,
) {
    if !fleet.active {
        return;
    }
    // Every choosing slot picks at once (SC2 super-melee: both players
    // choose simultaneously), in slot order so peers agree. Ships deployed
    // this tick count as occupied for the next spawn point.
    let mut occupied: Vec<(usize, Vec2)> = ships.iter().map(|(s, p)| (s.player_slot, p.0)).collect();
    occupied.sort_by_key(|(s, _)| *s);
    let mut occupied: Vec<Vec2> = occupied.into_iter().map(|(_, p)| p).collect();
    for slot in 0..4 {
    if !fleet.choosing[slot] {
        continue;
    }
    let len = fleet.pool[slot].len();
    if len == 0 {
        fleet.choosing[slot] = false;
        continue;
    }

    let is_ai = matches!(config.kind(slot), Some(PlayerKind::Ai));
    let mut deploy: Option<usize> = None;
    if is_ai {
        // In an open battle: a surprise from the whole fleet.
        deploy = Some(if fleet.endless { rng.usize_range(0..len) } else { 0 });
    } else {
        // Edge-detect from the HELD button state (reliable for both the
        // local and remote slots) rather than `just_pressed`, which is
        // always zero for a remote slot. The first tick of a choice just
        // captures the baseline so a held-from-death fire can't deploy.
        let held = slot_inputs.held[slot].buttons;
        if !fleet.pick_armed[slot] {
            fleet.pick_prev[slot] = held;
            fleet.pick_armed[slot] = true;
            continue;
        }
        let edge = held & !fleet.pick_prev[slot];
        fleet.pick_prev[slot] = held;
        if edge & INPUT_LEFT != 0 {
            fleet.cursor[slot] = (fleet.cursor[slot] + len - 1) % len;
        }
        if edge & INPUT_RIGHT != 0 {
            fleet.cursor[slot] = (fleet.cursor[slot] + 1) % len;
        }
        if fleet.endless {
            if edge & INPUT_THRUST != 0 && fleet.cursor[slot] >= GRID_COLS {
                fleet.cursor[slot] -= GRID_COLS;
            }
            if edge & INPUT_BACKWARD != 0 && fleet.cursor[slot] + GRID_COLS < len {
                fleet.cursor[slot] += GRID_COLS;
            }
        }
        if edge & (INPUT_FIRE | INPUT_SPECIAL) != 0 {
            deploy = Some(fleet.cursor[slot].min(len - 1));
        }
        // Mouse pick from the picker overlay (index rides in aim_x).
        let inp = slot_inputs.held[slot];
        if inp.flags & crate::input::FLAG_PICK != 0 && inp.aim_x >= 0 && (inp.aim_x as usize) < len {
            deploy = Some(inp.aim_x as usize);
        }
    }

    if let Some(idx) = deploy {
        let class = if fleet.endless { fleet.pool[slot][idx] } else { fleet.pool[slot].remove(idx) };
        let (pos, rot) = if fleet.endless {
            near_the_fight(&mut rng, &occupied, planets.iter().next().map(|p| p.0))
        } else if crate::physics::arena_canon() {
            // Canonical arena: reinforcements warp in at a random spot.
            crate::ship::canon_spawn_point(&mut rng, &occupied)
        } else {
            compass(slot)
        };
        occupied.push(pos);
        if let Some(entity) =
            spawn_class(&mut commands, &catalog, &assets, class, pos, rot, slot, &colliders)
        {
            if is_ai {
                commands
                    .entity(entity)
                    .try_insert((crate::ai::AiControlled, crate::ai::AiBrain::default()));
            }
        }
        fleet.choosing[slot] = false;
        fleet.deploying[slot] = true;
        fleet.cursor[slot] = if fleet.endless { idx } else { 0 };
        info!("melee: P{} deployed {:?}", slot + 1, class);
    }
    }
}

/// One word for a ship, for small tiles and panels.
pub(crate) fn short_name(name: &str) -> String {
    let mut words = name.split(' ');
    match words.next().unwrap_or("") {
        // Two of them: Kzer-Za and Kohr-Ah.
        "Urquan" => words.next().unwrap_or("Urquan").to_string(),
        "Arilouileelay" => "Arilou".into(),
        w => w.to_string(),
    }
}

/// Columns of the open battle's ship grid (up and down move a row).
const GRID_COLS: usize = 9;

/// Where a ship enters an open battle: clear of the planet, about 800 from
/// the nearest ship and facing it, so it is in the fight at once.
pub(crate) fn near_the_fight(rng: &mut crate::rng::GameRng, occupied: &[Vec2], planet: Option<Vec2>) -> (Vec2, f32) {
    let half = crate::physics::arena_half();
    let away = |p: Vec2, o: &Vec2| crate::physics::min_image(*o - p);
    let nearest = |p: Vec2| occupied.iter().map(|o| away(p, o)).min_by(|a, b| a.length().total_cmp(&b.length()));
    let (mut best, mut cost) = (Vec2::ZERO, f32::INFINITY);
    for _ in 0..32 {
        let p = Vec2::new(rng.signed_unit() * half, rng.signed_unit() * half);
        let near_planet = planet.map_or(0.0, |c| (500.0 - away(p, &c).length()).max(0.0));
        let c = near_planet * 4.0 + nearest(p).map_or(0.0, |d| (d.length() - 800.0).abs());
        if c < cost {
            (best, cost) = (p, c);
        }
    }
    let d = nearest(best).unwrap_or(Vec2::Y);
    let step = std::f32::consts::TAU / 64.0;
    (best, ((-d.x).atan2(d.y) / step).round() * step)
}

fn melee_cleanup(
    mut commands: Commands,
    mut fleet: ResMut<FleetMatch>,
    ui: Query<Entity, Or<(With<MeleePickerRoot>, With<MeleeHudRoot>)>>,
) {
    *fleet = FleetMatch::default();
    for e in &ui {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }
}

// ===========================================================================
//  Guest-side mirror: apply host melee state + swap ships
// ===========================================================================

/// On the guest, copy the host's melee projection (stashed on NetSocket
/// by `drain_messages`) into the local `FleetMatch` so the picker/HUD
/// render, and spawn/replace a slot's mirror ship when the host swaps it
/// mid-melee (the regular snapshot reconcile only updates a ship in
/// place — it can't change its class).
#[allow(clippy::too_many_arguments)]
fn guest_melee_apply(
    sock: Option<Res<crate::netcode::NetSocket>>,
    role: Res<crate::netcode::NetRole>,
    catalog: Res<ShipCatalog>,
    colliders: Res<ShipColliders>,
    assets: Res<AssetServer>,
    mut fleet: ResMut<FleetMatch>,
    ships: Query<(Entity, &Ship, &ShipClass)>,
    mut commands: Commands,
    mut cooldown: Local<[u8; 4]>,
) {
    if !role.is_guest() {
        return;
    }
    let Some(sock) = sock else {
        return;
    };
    let m = &sock.latest_melee;
    if !m.active {
        fleet.active = false;
        return;
    }
    fleet.active = true;
    for slot in 0..4 {
        fleet.choosing[slot] = (m.choosing >> slot) & 1 == 1;
        fleet.eliminated[slot] = (m.eliminated >> slot) & 1 == 1;
        fleet.cursor[slot] = m.cursor[slot] as usize;
        fleet.pool[slot] = m.pool[slot]
            .iter()
            .map(|i| crate::ship::class_from_index(*i))
            .collect();
    }

    // Which class (if any) currently occupies each slot on the guest.
    let mut present: [Option<(Entity, ShipClass)>; 4] = [None; 4];
    for (e, ship, class) in &ships {
        if ship.player_slot < 4 {
            present[ship.player_slot] = Some((e, *class));
        }
    }
    for c in cooldown.iter_mut() {
        *c = c.saturating_sub(1);
    }
    for slot in 0..4 {
        let Some(info) = sock.latest_ship_pose[slot] else {
            continue;
        };
        let want = crate::ship::class_from_index(info.class_idx);
        let pos = Vec2::new(info.pos_x, info.pos_y);
        let rot = info.rot_sin.atan2(info.rot_cos);
        let needs_spawn = match present[slot] {
            Some((_, cur)) if cur == want => false,
            Some((e, _)) => {
                // Slot's ship changed class — drop the stale mirror.
                if cooldown[slot] == 0 {
                    if let Ok(mut ec) = commands.get_entity(e) {
                        ec.try_despawn();
                    }
                    true
                } else {
                    false
                }
            }
            None => cooldown[slot] == 0,
        };
        if needs_spawn
            && spawn_class(&mut commands, &catalog, &assets, want, pos, rot, slot, &colliders)
                .is_some()
        {
            // Guard against re-spawning before the deferred spawn lands
            // in the query.
            cooldown[slot] = 4;
        }
    }
}

// ===========================================================================
//  In-match fleet counter (top of screen)
// ===========================================================================

#[derive(Component, Clone)]
struct MeleeHudRoot;
#[derive(Component, Clone)]
struct MeleeHudText;

fn spawn_melee_hud(mut commands: Commands, config: Res<MatchConfig>) {
    if !config.melee {
        return;
    }
    commands
        .spawn((
            MeleeHudRoot,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(6.0),
                left: Val::Percent(50.0),
                margin: UiRect {
                    left: Val::Px(-220.0),
                    ..default()
                },
                width: Val::Px(440.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|root| {
            root.spawn((
                Text::new(""),
                MeleeHudText,
                TextFont::from_font_size(15.0),
                TextColor(Color::srgba(0.85, 0.95, 1.0, 0.9)),
            ));
        });
}

fn update_melee_hud(
    fleet: Res<FleetMatch>,
    config: Res<MatchConfig>,
    ships: Query<&Ship>,
    mut text: Query<&mut Text, With<MeleeHudText>>,
) {
    // An open battle has its own list (`netlobby::battle`).
    if !fleet.active || fleet.endless {
        return;
    }
    let mut has = [false; 4];
    for s in &ships {
        if s.player_slot < 4 {
            has[s.player_slot] = true;
        }
    }
    let n = config.slot_count().min(4);
    let parts: Vec<String> = (0..n)
        .map(|slot| {
            // Ships left = reserve pool + the one currently flying.
            let left = fleet.pool[slot].len() + usize::from(has[slot]);
            if fleet.eliminated[slot] {
                format!("P{}: OUT", slot + 1)
            } else {
                format!("P{}: {} left", slot + 1, left)
            }
        })
        .collect();
    if let Ok(mut t) = text.single_mut() {
        *t = Text::new(parts.join("    "));
    }
}

// ===========================================================================
//  Mid-match picker overlay
// ===========================================================================

#[derive(Component, Clone)]
struct MeleePickerRoot;

/// Rebuild the picker overlay to match the current choosing slot + cursor.
/// Cheap to rebuild (only happens while paused), so we despawn + respawn
/// whenever the displayed (slot, cursor, pool-len) changes.
/// One ship tile in the in-match picker overlay.
#[derive(Component)]
struct MeleePickTile {
    slot: usize,
    index: usize,
}

/// A clicked picker tile queues the pick on that slot's input; it is
/// applied only if that slot is one this machine controls.
fn melee_picker_click(
    tiles: Query<(&Interaction, &MeleePickTile), Changed<Interaction>>,
    keys: Res<ButtonInput<KeyCode>>,
    fleet: Res<FleetMatch>,
    local: Option<Res<crate::netcode::LocalHandle>>,
) {
    // Open battle: people reach for Enter or Space, whatever they fire with.
    if let (true, Some(slot)) = (fleet.endless, local.map(|l| l.0.min(3))) {
        if fleet.choosing[slot] && keys.any_just_pressed([KeyCode::Enter, KeyCode::Space]) {
            info!("melee: Enter picks {}", fleet.cursor[slot]);
            crate::input::request_pick(slot, fleet.cursor[slot]);
        }
    }
    for slot in 0..4 {
        if !fleet.choosing[slot] {
            crate::input::pick_done(slot);
        }
    }
    for (i, t) in &tiles {
        if *i == Interaction::Pressed {
            crate::input::request_pick(t.slot, t.index);
        }
    }
}

fn melee_picker_ui(
    mut commands: Commands,
    fleet: Res<FleetMatch>,
    catalog: Res<ShipCatalog>,
    fonts: Res<crate::ui_theme::UiFonts>,
    assets: Res<AssetServer>,
    existing: Query<Entity, With<MeleePickerRoot>>,
    mut last: Local<Option<(usize, usize, usize)>>,
    config: Res<MatchConfig>,
    windows: Query<&Window>,
) {
    // Online, an opponent's fleet stays secret: only local slots get the
    // picker. If only a remote player is choosing, show a waiting note.
    let remote = |slot: usize| matches!(config.kind(slot), Some(PlayerKind::Remote));
    let active = if fleet.active {
        fleet.choosing.iter().enumerate().position(|(i, c)| *c && !remote(i))
    } else {
        None
    };
    let waiting = active.is_none() && fleet.active && !fleet.endless && fleet.choosing.iter().enumerate().any(|(i, c)| *c && remote(i));
    if waiting {
        if *last != Some((usize::MAX, 0, 0)) {
            *last = Some((usize::MAX, 0, 0));
            for e in &existing {
                if let Ok(mut ec) = commands.get_entity(e) {
                    ec.try_despawn();
                }
            }
            commands
                .spawn((
                    MeleePickerRoot,
                    GlobalZIndex(200),
                    Node {
                        position_type: PositionType::Absolute,
                        bottom: Val::Px(60.0),
                        width: Val::Percent(100.0),
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ))
                .with_children(|o| {
                    o.spawn((
                        Text::new("Opponent is choosing a ship\u{2026}"),
                        TextFont { font: fonts.body.clone(), font_size: 20.0, ..default() },
                        TextColor(Color::srgba(0.85, 0.95, 1.0, 0.85)),
                    ));
                });
        }
        return;
    }

    let Some(slot) = active else {
        // Not choosing — tear the overlay down.
        if !existing.is_empty() {
            for e in &existing {
                if let Ok(mut ec) = commands.get_entity(e) {
                    ec.try_despawn();
                }
            }
            *last = None;
        }
        return;
    };

    let pool = &fleet.pool[slot];
    let cursor = fleet.cursor[slot].min(pool.len().saturating_sub(1));
    let key = (slot, cursor, pool.len());
    if *last == Some(key) && !existing.is_empty() {
        return; // unchanged
    }
    *last = Some(key);

    for e in &existing {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }

    use crate::ui_theme as th;
    let color = th::player_color(slot);
    // The open battle offers 25 ships at once: small tiles that fit a phone
    // either way up.
    let big = fleet.endless;
    let (win_w, win_h) = windows.single().map_or((1280.0, 720.0), |w| (w.width(), w.height()));
    let cols = if win_w > win_h { GRID_COLS } else { 5 } as f32;
    let rows = (pool.len() as f32 / cols).ceil();
    let cell_w = if big { ((win_w - 24.0) / cols - 5.0).min(96.0) } else { 92.0 };
    let cell_h = ((win_h * 0.72 - 40.0) / rows - 5.0).clamp(44.0, 84.0);
    commands
        .spawn((
            MeleePickerRoot,
            GlobalZIndex(200),
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(if big { 10.0 } else { 36.0 }),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|outer| {
            outer
                .spawn((
                    Node {
                        max_width: Val::Px(if big { (cell_w + 5.0) * cols + 16.0 } else { 680.0 }),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: Val::Px(if big { 6.0 } else { 10.0 }),
                        padding: UiRect::all(Val::Px(if big { 6.0 } else { 14.0 })),
                        border: UiRect::top(Val::Px(3.0)),
                        border_radius: BorderRadius::all(Val::Px(10.0)),
                        ..default()
                    },
                    BackgroundColor(th::PANEL),
                    BorderColor::all(color),
                    th::glow(color, 16.0),
                ))
                .with_children(|root| {
                    root.spawn((
                        Text::new(if big { "CHOOSE YOUR SHIP".into() } else { format!("PLAYER {}  -  CHOOSE YOUR NEXT SHIP", slot + 1) }),
                        fonts.display_light(15.0),
                        TextColor(color),
                    ));
                    root.spawn(Node {
                        flex_wrap: FlexWrap::Wrap,
                        justify_content: JustifyContent::Center,
                        column_gap: Val::Px(if big { 5.0 } else { 8.0 }),
                        row_gap: Val::Px(if big { 5.0 } else { 8.0 }),
                        ..default()
                    })
                    .with_children(|row| {
                        for (i, &class) in pool.iter().enumerate() {
                            let hl = i == cursor;
                            row.spawn((
                                Button,
                                MeleePickTile { slot, index: i },
                                Node {
                                    width: Val::Px(cell_w),
                                    height: if big { Val::Px(cell_h) } else { Val::Auto },
                                    justify_content: JustifyContent::Center,
                                    flex_direction: FlexDirection::Column,
                                    align_items: AlignItems::Center,
                                    row_gap: Val::Px(2.0),
                                    padding: UiRect::all(Val::Px(if big { 2.0 } else { 6.0 })),
                                    border: UiRect::all(Val::Px(1.5)),
                                    border_radius: BorderRadius::all(Val::Px(7.0)),
                                    ..default()
                                },
                                BackgroundColor(if hl { th::PANEL_HI } else { th::PANEL }),
                                BorderColor::all(if hl { color } else { th::LINE }),
                                if hl { th::glow(color, 12.0) } else { th::no_glow() },
                            ))
                            .with_children(|tile| {
                                tile.spawn((
                                    ImageNode::new(assets.load(crate::ship_select::ship_art_path(class))),
                                    Node { height: Val::Px(if big { cell_h - 22.0 } else { 48.0 }), max_width: Val::Px(if big { cell_w - 6.0 } else { 76.0 }), ..default() },
                                ));
                                if big {
                                    let name = short_name(&catalog.name_of(class));
                                    tile.spawn((
                                        Text::new(name),
                                        fonts.body(11.0),
                                        TextColor(th::TEXT),
                                    ));
                                    return;
                                }
                                tile.spawn((
                                    Text::new(catalog.name_of(class)),
                                    fonts.body(13.0),
                                    TextColor(th::TEXT),
                                    TextLayout::new_with_justify(Justify::Center),
                                ));
                                tile.spawn((
                                    Text::new(format!("{} pts", catalog.cost_of(class))),
                                    fonts.bold(12.0),
                                    TextColor(th::AMBER),
                                ));
                            });
                        }
                    });
                    if big {
                        return;
                    }
                    root.spawn((
                        Text::new("Click a ship to deploy it    or Turn keys: select, Fire: deploy"),
                        fonts.body(13.0),
                        TextColor(th::TEXT_FAINT),
                    ));
                });
        });
}


/// Rollback registration for this module's simulation state (see
/// `crate::rollback`). Generated from every `Component`/`Resource` here;
/// new sim types must be added or SyncTest will flag them.
pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app
        .rollback_resource::<FleetMatch>();
}
