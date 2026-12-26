//! In-match HUD: per-player crew + battery readouts pinned to the
//! right edge of the screen, plus a centred status banner that shows
//! the running score and the rematch prompt between rounds.
//!
//! Both the bars and the numeric readouts are kept simple Bevy UI
//! nodes (no custom shaders). Each frame the relevant `update_*`
//! system measures the current/max ratio for the ship in that slot
//! and resizes the bar's foreground Node accordingly.

use bevy::prelude::*;

use crate::ship::{Battery, Crew, Ship};

#[derive(Component, Clone)]
struct CrewBarFill {
    slot: usize,
}

#[derive(Component, Clone)]
struct BatteryBarFill {
    slot: usize,
}

#[derive(Component, Clone)]
struct MeterBarFill {
    slot: usize,
}
impl InsertMarker for MeterBarFill {}

/// A bar's empty part. The crew one is as long as the ship is tough.
#[derive(Component, Clone)]
struct BarTrack {
    slot: usize,
    kind: StatKind,
}

/// A whole row, or its text line: what a phone leaves out when it is
/// crowded (`compact_hud_for_touch`).
#[derive(Component, Clone)]
struct StatRow {
    slot: usize,
    kind: StatKind,
    line: bool,
}

#[derive(Component, Clone)]
struct StatLabel {
    slot: usize,
    kind: StatKind,
}

#[derive(Clone, Copy, PartialEq)]
enum StatKind {
    Name,
    Crew,
    Battery,
    /// Hyper meter (open battle).
    Meter,
}

#[derive(Component, Clone)]
struct StatusBanner;

/// Whose turn it is in the match loop. Restarts go Live → PostMatch
/// (waiting for R) → Live.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum MatchPhase {
    #[default]
    Live,
    PostMatch,
}

/// Per-slot match scores. Index = player_slot (0..=3). The
/// length is fixed at 4 even when fewer players are in the
/// match — unused slots just stay at 0.
#[derive(Resource, Default, Clone)]
pub struct MatchOutcome {
    pub winner: Option<usize>,
    pub wins: [u32; 4],
    /// Boss co-op result: `Some(true)` = fighters destroyed the core,
    /// `Some(false)` = the whole fleet was wiped out. `None` while live.
    pub boss_victory: Option<bool>,
}

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MatchOutcome>()
            .init_resource::<MatchPhase>()
            // The HUD is rebuilt every time we enter a match so
            // the per-slot panel count tracks the current
            // `MatchConfig.slot_count()` — going from 2-player
            // local to a 4-player online match without restarting
            // the app needs to add two more panels.
            // Every match starts live. The rematch path cleared this in
            // `resume_from_reset`, but going back to the menu and starting
            // a new match didn't, so the last match's "P_ WINS" banner and
            // Rematch button greeted the next one.
            .add_systems(OnEnter(crate::AppState::InMatch), (reset_match_phase, setup_hud))
            // A fresh session from the menu starts the score at 0-0.
            .add_systems(OnEnter(crate::AppState::MainMenu), |mut o: ResMut<MatchOutcome>| {
                *o = MatchOutcome::default();
            })
            .add_systems(OnExit(crate::AppState::InMatch), despawn_hud)
            // Death + winner detection ride in `GgrsSchedule` so they
            // tick once per confirmed GGRS frame on BOTH peers — same
            // schedule that mutates `Crew`. In `Update` they fired at
            // render-rate (different on each peer) with a non-rollback
            // `commands.try_despawn` that left the ship dead even when
            // rollback restored its `Crew>0`, so the local death felt
            // permanent and the remote peer's later despawn produced
            // a divergent world.
            // Both run on every peer in netplay. Crew is reconciled
            // from the host's snapshot, so the guest's crew-0 check
            // fires the same tick as the host's ship dies —
            // both peers reach the same despawn + winner decision
            // independently from the same authoritative data. No
            // `role_is_authoritative` gate: gating despawn would leave
            // a zombie ship on the guest (there's no
            // "ship row missing from snapshot → despawn" reconcile
            // sweep), and gating winner detection would leave the
            // guest stuck in `MatchPhase::Live` forever (which would
            // also break the post-match Ready toggle).
            .add_systems(
                FixedUpdate,
                (
                    keep_invuln_topped_up,
                    kill_on_cue,
                    destroy_zero_crew_ships,
                    detect_winner,
                    detect_boss_outcome,
                )
                    .chain()
                    .run_if(in_state(crate::AppState::InMatch)),
            )
            // Pure visuals — keep in Update so the HUD stays responsive
            // at render-rate without burdening the deterministic loop.
            .add_systems(
                Update,
                (
                    update_stat_labels,
                    update_bar_fills,
                    update_status_banner,
                    compact_hud_for_touch,
                )
                    .run_if(in_state(crate::AppState::InMatch)),
            );
    }
}

const BAR_HEIGHT_PX: f32 = 8.0;
const PANEL_BG: Color = Color::srgba(0.035, 0.060, 0.120, 0.80);
/// HUD column width: full when playing with keyboard, compact when the
/// on-screen touch controls are showing (so it doesn't crowd a phone).
const HUD_WIDTH_FULL: f32 = 220.0;
const HUD_WIDTH_COMPACT: f32 = 132.0;
/// Panel background when compact — more transparent so it stays out of
/// the way of the play area on mobile.
const PANEL_BG_COMPACT: Color = Color::srgba(0.08, 0.10, 0.16, 0.45);
const BAR_BG: Color = Color::srgb(0.12, 0.14, 0.18);
const CREW_COLOR: Color = Color::srgb(0.35, 0.95, 0.50);
const BATT_COLOR: Color = Color::srgb(0.45, 0.75, 1.00);
const METER_COLOR: Color = Color::srgb(0.95, 0.58, 0.16);
/// Crew that makes a full-length bar (the toughest classic ships). A weaker
/// ship's bar is shorter, but never under a quarter.
const CREW_PER_BAR: i32 = 42;
/// More crew than that wraps onto another layer in the next colour, drawn
/// over the last one, like a fighting game boss.
const CREW_LAYERS: [Color; 4] =
    [CREW_COLOR, Color::srgb(0.20, 0.80, 0.95), Color::srgb(0.70, 0.50, 1.00), Color::srgb(1.00, 0.80, 0.30)];

/// The crew bar: length of the whole bar, length of the filled part within
/// it, and which layer of crew is on top.
fn crew_bar(current: i32, max: i32) -> (f32, f32, usize) {
    let track = (max as f32 / CREW_PER_BAR as f32).clamp(0.25, 1.0);
    if current <= 0 || max <= 0 {
        return (track, 0.0, 0);
    }
    if max <= CREW_PER_BAR {
        return (track, (current as f32 / max as f32).min(1.0), 0);
    }
    let layer = (current - 1) / CREW_PER_BAR;
    (track, (current - layer * CREW_PER_BAR) as f32 / CREW_PER_BAR as f32, layer as usize)
}

/// Marker on the root HUD nodes so OnExit can despawn them in
/// one recursive pass without having to remember each child id.
#[derive(Component, Clone)]
struct HudNode;

/// The right-edge stat column; `compact_hud_for_touch` resizes it.
#[derive(Component, Clone)]
struct HudColumn;

/// A per-player stat panel; goes more transparent in compact mode.
#[derive(Component, Clone)]
struct HudPanel;

/// Shrink + fade the stat HUD whenever the on-screen touch controls are
/// showing (i.e. the player is on a phone), so the bars don't eat the
/// right edge of a small screen. Reverts to the full panel for
/// keyboard play.
fn compact_hud_for_touch(
    touch: Res<crate::mobile_controls::TouchButtonsVisible>,
    mut columns: Query<&mut Node, With<HudColumn>>,
    mut panels: Query<(&mut BackgroundColor, &mut Node), (With<HudPanel>, Without<HudColumn>, Without<StatRow>)>,
    mut rows: Query<(&StatRow, &mut Node), (Without<HudColumn>, Without<HudPanel>)>,
    battle: Res<crate::netlobby::battle::Battle>,
    local: Option<Res<crate::netcode::LocalHandle>>,
) {
    // A battle of three or four on a phone: opponents show their name, crew
    // and a bare meter; only our own panel has everything.
    let crowded = touch.0 && battle.active() && panels.iter().len() > 2;
    let me = local.map_or(0, |l| l.0);
    for (row, mut node) in &mut rows {
        let hide = crowded
            && if row.line { row.kind == StatKind::Meter } else { row.kind == StatKind::Battery && row.slot != me };
        let show = if hide { Display::None } else { Display::Flex };
        if node.display != show {
            node.display = show;
        }
    }
    let pad = UiRect::all(Val::Px(if crowded { 5.0 } else { 10.0 }));
    // Runs every frame but only writes on an actual change, so it picks
    // up both toggles and the initial state when the HUD first spawns
    // without re-triggering a layout pass each frame.
    let width = Val::Px(if touch.0 { HUD_WIDTH_COMPACT } else { HUD_WIDTH_FULL });
    for mut node in &mut columns {
        if node.width != width {
            node.width = width;
        }
    }
    let bg = if touch.0 { PANEL_BG_COMPACT } else { PANEL_BG };
    for (mut color, mut node) in &mut panels {
        if node.padding != pad {
            node.padding = pad;
        }
        if color.0 != bg {
            color.0 = bg;
        }
    }
}

fn setup_hud(mut commands: Commands, config: Res<crate::ship::MatchConfig>, battle: Res<crate::netlobby::battle::Battle>, fonts: Res<crate::ui_theme::UiFonts>) {
    // Right-edge column with one panel per active slot stacked
    // vertically. Slot count comes from `MatchConfig` — the
    // current match's player count.
    // Co-op modes can be solo; versus always has at least two sides.
    let min = if config.heist || config.boss || battle.active() { 1 } else { 2 };
    let n = config.slot_count().clamp(min, 4);
    commands
        .spawn((
            HudNode,
            HudColumn,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(0.0),
                right: Val::Px(0.0),
                bottom: Val::Px(0.0),
                width: Val::Px(HUD_WIDTH_FULL),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceBetween,
                padding: UiRect::all(Val::Px(12.0)),
                row_gap: Val::Px(12.0),
                ..default()
            },
        ))
        .with_children(|column| {
            for slot in 0..n {
                spawn_player_panel(column, slot, battle.active(), &fonts);
            }
        });

    // Centred banner overlay used between rounds.
    commands
        .spawn((
            HudNode,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(0.0),
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .with_children(|root| {
            root.spawn((
                Text::new(""),
                fonts.display(36.0),
                TextColor(crate::ui_theme::TEXT),
                TextShadow { offset: Vec2::new(0.0, 3.0), color: Color::srgba(0.0, 0.3, 0.55, 0.85) },
                TextLayout::new_with_justify(Justify::Center),
                StatusBanner,
            ));
        });
}

fn despawn_hud(mut commands: Commands, q: Query<Entity, With<HudNode>>) {
    for e in &q {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }
}

fn spawn_player_panel(parent: &mut ChildSpawnerCommands, slot: usize, meter: bool, fonts: &crate::ui_theme::UiFonts) {
    let player_label = crate::ui_theme::player_color(slot);

    parent
        .spawn((
            HudPanel,
            Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(10.0)),
                row_gap: Val::Px(6.0),
                border: UiRect::left(Val::Px(3.0)),
                border_radius: BorderRadius::all(Val::Px(7.0)),
                ..default()
            },
            BackgroundColor(PANEL_BG),
            BorderColor::all(player_label),
        ))
        .with_children(|panel| {
            // Heading: e.g. "P1  Earthling Cruiser"
            panel.spawn((
                Text::new(format!("P{} -", slot + 1)),
                fonts.bold(17.0),
                TextColor(player_label),
                StatLabel {
                    slot,
                    kind: StatKind::Name,
                },
            ));

            // Crew row
            spawn_stat_row(
                panel,
                slot,
                StatKind::Crew,
                "CREW",
                CREW_COLOR,
                |bar| CrewBarFill { slot }.insert_marker(bar),
            );

            // Battery row
            spawn_stat_row(
                panel,
                slot,
                StatKind::Battery,
                "BATTERY",
                BATT_COLOR,
                |bar| BatteryBarFill { slot }.insert_marker(bar),
            );

            if meter {
                spawn_stat_row(
                    panel,
                    slot,
                    StatKind::Meter,
                    "HYPER",
                    METER_COLOR,
                    |bar| MeterBarFill { slot }.insert_marker(bar),
                );
            }
        });
}

fn spawn_stat_row<F>(
    panel: &mut ChildSpawnerCommands,
    slot: usize,
    kind: StatKind,
    label_text: &str,
    fill_color: Color,
    mut tag_fill: F,
) where
    F: FnMut(&mut EntityCommands),
{
    panel
        .spawn((StatRow { slot, kind, line: false }, Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            ..default()
        }))
        .with_children(|row| {
            // Top: "Crew  18/18"
            row.spawn((StatRow { slot, kind, line: true }, Node {
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            }))
            .with_children(|line| {
                line.spawn((
                    Text::new(label_text),
                    TextFont::from_font_size(12.0),
                    TextColor(Color::srgb(0.75, 0.82, 0.92)),
                ));
                line.spawn((
                    Text::new("--/--"),
                    TextFont::from_font_size(13.0),
                    TextColor(Color::srgb(0.92, 0.95, 1.00)),
                    StatLabel { slot, kind },
                ));
            });

            // Bottom: the bar (BG + fill child)
            row.spawn((
                BarTrack { slot, kind },
                Node {
                    // Track the column width (it shrinks in compact mode)
                    // instead of a fixed pixel width.
                    width: Val::Percent(100.0),
                    height: Val::Px(BAR_HEIGHT_PX),
                    border_radius: BorderRadius::all(Val::Px(BAR_HEIGHT_PX / 2.0)),
                    ..default()
                },
                BackgroundColor(BAR_BG),
            ))
            .with_children(|bar| {
                let mut fill = bar.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        border_radius: BorderRadius::all(Val::Px(BAR_HEIGHT_PX / 2.0)),
                        ..default()
                    },
                    BackgroundColor(fill_color),
                ));
                tag_fill(&mut fill);
            });
        });
}

// Tiny trait so each marker can be inserted via a closure that
// receives an EntityCommands. Reduces boilerplate at the call site.
trait InsertMarker: Component + Sized {
    fn insert_marker(self, ec: &mut EntityCommands) {
        ec.insert(self);
    }
}
impl InsertMarker for CrewBarFill {}
impl InsertMarker for BatteryBarFill {}

fn update_stat_labels(
    ships: Query<(&Ship, &Crew, &Battery), Without<crate::ultimate::PkunkClone>>,
    meter: Res<crate::hypermeter::HyperMeter>,
    touch: Res<crate::mobile_controls::TouchButtonsVisible>,
    battle: Res<crate::netlobby::battle::Battle>,
    mut labels: Query<(&mut Text, &StatLabel)>,
) {
    for (mut text, label) in &mut labels {
        let ship_data = ships.iter().find(|(s, _, _)| s.player_slot == label.slot);
        text.0 = match (ship_data, label.kind) {
            // A phone in a battle has no room for the long name.
            (Some((ship, _, _)), StatKind::Name) if touch.0 && battle.active() => {
                format!("P{}  {}", label.slot + 1, crate::melee::short_name(&ship.stats.name))
            }
            (Some((ship, _, _)), StatKind::Name) => {
                format!("P{}  {}", label.slot + 1, ship.stats.name)
            }
            (_, StatKind::Meter) if meter.ready(label.slot) => "READY".into(),
            (_, StatKind::Meter) => {
                format!("{}%", meter.level.get(label.slot).map_or(0, |l| l / (crate::hypermeter::FULL / 100)))
            }
            (Some((_, crew, _)), StatKind::Crew) => {
                format!("{:>2}/{:>2}", crew.current, crew.max)
            }
            (Some((_, _, batt)), StatKind::Battery) => {
                format!("{:>2}/{:>2}", batt.current, batt.max)
            }
            (None, StatKind::Name) => format!("P{}  -", label.slot + 1),
            (None, _) => "-".into(),
        };
    }
}

#[allow(clippy::type_complexity)]
fn update_bar_fills(
    ships: Query<(&Ship, &Crew, &Battery), Without<crate::ultimate::PkunkClone>>,
    meter: Res<crate::hypermeter::HyperMeter>,
    time: Res<Time<Real>>,
    mut fills: ParamSet<(
        Query<(&mut Node, &mut BackgroundColor, &BarTrack)>,
        Query<(&mut Node, &mut BackgroundColor, &CrewBarFill)>,
        Query<(&mut Node, &BatteryBarFill)>,
        Query<(&mut Node, &mut BackgroundColor, &MeterBarFill)>,
    )>,
) {
    let of = |slot: usize| ships.iter().find(|(s, _, _)| s.player_slot == slot);
    let crew = |slot: usize| of(slot).map_or((1.0, 0.0, 0), |(_, c, _)| crew_bar(c.current, c.max));
    let colour = |layer: usize| CREW_LAYERS[layer % CREW_LAYERS.len()];
    for (mut node, mut bg, track) in &mut fills.p0() {
        if track.kind == StatKind::Crew {
            let (length, _, layer) = crew(track.slot);
            node.width = Val::Percent(length * 100.0);
            bg.set_if_neq(BackgroundColor(if layer > 0 { colour(layer - 1) } else { BAR_BG }));
        }
    }
    for (mut node, mut bg, fill) in &mut fills.p1() {
        let (_, full, layer) = crew(fill.slot);
        node.width = Val::Percent(full * 100.0);
        bg.set_if_neq(BackgroundColor(colour(layer)));
    }
    for (mut node, fill) in &mut fills.p2() {
        let ratio = of(fill.slot)
            .filter(|(_, _, b)| b.max > 0)
            .map_or(0.0, |(_, _, b)| (b.current as f32 / b.max as f32).clamp(0.0, 1.0));
        node.width = Val::Percent(ratio * 100.0);
    }
    for (mut node, mut bg, fill) in &mut fills.p3() {
        let level = meter.level.get(fill.slot).copied().unwrap_or(0);
        node.width = Val::Percent(level as f32 / crate::hypermeter::FULL as f32 * 100.0);
        // Full: breathes between amber and white gold.
        let k = if meter.ready(fill.slot) { 0.5 + 0.5 * (time.elapsed_secs() * 5.0).sin() } else { 0.0 };
        bg.set_if_neq(BackgroundColor(METER_COLOR.mix(&Color::srgb(1.0, 0.93, 0.66), k)));
    }
}

fn destroy_zero_crew_ships(
    mut commands: Commands,
    // A Rogue Squadron's crew is its count of fighters alive; it dies when
    // the last fighter does (`crate::rogsq::tick_rogsq`), never because
    // something hit the untouchable leader's crew value.
    //
    // Level-triggered (every live ship, every tick), NOT `Changed<Crew>`:
    // change ticks aren't part of a rollback snapshot. This system isn't
    // ordered after every damage system, so a lethal hit can land after
    // it in tick T and the death happens in T+1 — leaving a snapshot of
    // tick T with a crew-0 ship still alive. Restoring that snapshot
    // keeps the old change tick, so on re-simulation `Changed<Crew>`
    // never fired again and the ship lived on at 0 crew (a SyncTest
    // mismatch that only showed when a rollback happened to land on
    // exactly that tick, i.e. depended on frame pacing).
    q: Query<(Entity, &Ship, &Crew), Without<crate::ship::RogsqState>>,
) {
    for (entity, ship, crew) in &q {
        if crew.current <= 0 {
            info!("ship destroyed: P{} ({})", ship.player_slot + 1, ship.stats.name);
            crate::rollback::SimDespawnExt::sim_despawn(&mut commands.entity(entity));
        }
    }
}

fn reset_match_phase(mut outcome: ResMut<MatchOutcome>, mut phase: ResMut<MatchPhase>) {
    outcome.winner = None;
    outcome.boss_victory = None;
    *phase = MatchPhase::Live;
}

fn detect_winner(
    ships: Query<&Ship>,
    config: Res<crate::ship::MatchConfig>,
    fleet: Res<crate::melee::FleetMatch>,
    mut outcome: ResMut<MatchOutcome>,
    mut phase: ResMut<MatchPhase>,
) {
    if *phase == MatchPhase::PostMatch {
        return;
    }
    // Boss co-op has its own win/lose (`detect_boss_outcome`) — the human
    // slots are allies, so the normal "last slot standing" logic doesn't
    // apply.
    if config.boss || config.heist || fleet.endless {
        return;
    }
    // Track which slots are still in play. In a melee a slot stays in
    // play while it has ships in reserve — its ship being momentarily
    // dead (mid-respawn or choosing) doesn't lose the match; only an
    // emptied fleet (`eliminated`) does. Quick matches use the plain
    // "has a living ship" rule.
    let active_slots = config.slot_count().min(4);
    let mut alive = [false; 4];
    for ship in &ships {
        if ship.player_slot < 4 {
            alive[ship.player_slot] = true;
        }
    }
    if fleet.active {
        for slot in 0..4 {
            if !fleet.eliminated[slot] {
                alive[slot] = true;
            }
        }
    }
    let live_count = alive[..active_slots].iter().filter(|a| **a).count();
    // Match ends when at most one slot has a ship left. Sole
    // survivor wins; double-KO (zero alive) is a draw.
    if live_count > 1 {
        return;
    }
    let winner = alive[..active_slots].iter().position(|a| *a);
    outcome.winner = winner;
    if let Some(w) = winner {
        outcome.wins[w] = outcome.wins[w].saturating_add(1);
        info!(
            "WINNER: Player {} (scores {:?})",
            w + 1,
            &outcome.wins[..active_slots]
        );
    } else {
        info!("DRAW (scores {:?})", &outcome.wins[..active_slots]);
    }
    *phase = MatchPhase::PostMatch;
}

/// Test mode: pin player ships' crew + battery to max each tick so they
/// can't die or run out of energy. Honoured only in boss mode (the
/// "invincible Chmmr" test option). Runs BEFORE `destroy_zero_crew_ships`
/// in the chain, so a would-be-lethal hit is undone before the death
/// check sees it.
fn kill_on_cue(
    launch: Option<Res<crate::netplay::NetLaunchParams>>,
    tick: Res<crate::rollback::SimTick>,
    config: Res<crate::ship::MatchConfig>,
    mut q: Query<(&crate::ship::Ship, &mut crate::ship::Crew)>,
) {
    let Some(at) = launch.and_then(|l| l.kill_at) else {
        return;
    };
    if tick.0 != at {
        return;
    }
    let last = config.slot_count().saturating_sub(1);
    for (ship, mut crew) in &mut q {
        if ship.player_slot == last {
            crew.current = 0;
        }
    }
}

fn keep_invuln_topped_up(
    config: Res<crate::ship::MatchConfig>,
    launch: Option<Res<crate::netplay::NetLaunchParams>>,
    det: Option<Res<crate::detcheck::DetCheck>>,
    mut q: Query<(&mut crate::ship::Crew, &mut crate::ship::Battery), With<crate::ship::Ship>>,
) {
    // Net-harness soak tests (`god=1` launch param): crew only, so ships
    // stay alive but weapons still drain/recharge normally.
    // Ship tests measure damage, so they skip the refill (the target is
    // given 999 crew instead); so do AI-vs-AI runs (`detai=`), which
    // play the match out.
    let shiptest = det.as_ref().is_some_and(|d| d.shiptest || d.ai.is_some());
    if !shiptest && (launch.is_some_and(|l| l.god) || det.is_some_and(|d| d.active())) {
        for (mut crew, _) in &mut q {
            crew.current = crew.max;
        }
        return;
    }
    if !(config.invuln && config.boss) {
        return;
    }
    for (mut crew, mut batt) in &mut q {
        crew.current = crew.max;
        batt.current = batt.max;
    }
}

/// Boss co-op win/lose. Win when the dreadnought's core is gone; lose
/// when every player fighter has been destroyed. Runs only in boss mode.
fn detect_boss_outcome(
    config: Res<crate::ship::MatchConfig>,
    cores: Query<(), With<crate::ship::CapitalCore>>,
    ships: Query<(), With<crate::ship::Ship>>,
    mut outcome: ResMut<MatchOutcome>,
    mut phase: ResMut<MatchPhase>,
) {
    if !config.boss || *phase == MatchPhase::PostMatch {
        return;
    }
    if cores.is_empty() {
        outcome.boss_victory = Some(true);
        *phase = MatchPhase::PostMatch;
        info!("BOSS CO-OP: VICTORY — core destroyed");
    } else if ships.is_empty() {
        outcome.boss_victory = Some(false);
        *phase = MatchPhase::PostMatch;
        info!("BOSS CO-OP: DEFEAT — fleet wiped out");
    }
}

fn update_status_banner(
    phase: Res<MatchPhase>,
    outcome: Res<MatchOutcome>,
    config: Res<crate::ship::MatchConfig>,
    slot_inputs: Res<crate::input::SlotInputs>,
    session: Option<Res<crate::rollnet::OnlineMatch>>,
    tour: Res<crate::tour::ShipTour>,
    catalog: Option<Res<crate::ship::ShipCatalog>>,
    mut q: Query<&mut Text, With<StatusBanner>>,
) {
    let n = config.slot_count().min(4);
    let score_str = outcome.wins[..n]
        .iter()
        .map(|w| w.to_string())
        .collect::<Vec<_>>()
        .join("-");
    for mut text in &mut q {
        text.0 = match *phase {
            // Hide the running score during play — it sat in the
            // middle of the screen and got in the way. The
            // post-match banner still shows the winner + score.
            MatchPhase::Live => String::new(),
            MatchPhase::PostMatch => {
                // Boss co-op: VICTORY / DEFEAT instead of a per-slot score.
                if let Some(won) = outcome.boss_victory {
                    let head = if won { "VICTORY!" } else { "DEFEAT" };
                    text.0 = format!("{head}\n[R] retry");
                    continue;
                }
                let head = match outcome.winner {
                    Some(w) => format!("P{} WINS  ({})", w + 1, score_str),
                    None => format!("DRAW  ({})", score_str),
                };
                if session.is_some() {
                    // Netplay: show the per-slot Ready vote + class
                    // pick so each peer can see what the OTHER side
                    // has chosen and whether they're ready. The class
                    // index must be read from `SlotInputs` (the
                    // GGRS-synced source) not `MatchConfig` — the
                    // local peer's Tab cycle updates `MatchConfig`
                    // locally, but the REMOTE peer's Tab presses only
                    // arrive through `SlotInputs.held[remote].class`.
                    // `MatchConfig` is the post-match-restart target,
                    // not the live picker view.
                    let mut lines = String::new();
                    for (i, _) in config.slots.iter().enumerate().take(n) {
                        let ready = slot_inputs.flag(i, crate::input::FLAG_READY);
                        let mark = if ready { "READY" } else { "..." };
                        let class = crate::ship::class_from_index(
                            slot_inputs.held[i].class,
                        );
                        lines.push_str(&format!(
                            "\nP{}: {:?}  {}",
                            i + 1,
                            class,
                            mark
                        ));
                    }
                    format!(
                        "{head}{lines}\n[Tab] change ship   [R] toggle ready"
                    )
                } else if tour.active {
                    let next = match (catalog.as_ref(), config.first(0)) {
                        (Some(c), Some(cur)) => {
                            let nx = crate::tour::next_ship(c, cur);
                            c.stats_of(nx).map(|s| s.name.clone()).unwrap_or_else(|| format!("{nx:?}"))
                        }
                        _ => String::new(),
                    };
                    let left = (crate::tour::TOUR_PAUSE_S - tour.waited_s).ceil().max(0.0);
                    format!("{head}\nShip Tour — next: {next} in {left:.0}\n[R] go now")
                } else {
                    format!("{head}\n[R] rematch")
                }
            }
        };
    }
}


/// Rollback registration for this module's simulation state (see
/// `crate::rollback`). Generated from every `Component`/`Resource` here;
/// new sim types must be added or SyncTest will flag them.
pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app
        .rollback_resource::<MatchPhase>()
        .rollback_resource::<MatchOutcome>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crew_bar_shows_how_tough_a_ship_is() {
        assert_eq!(crew_bar(42, 42), (1.0, 1.0, 0));
        assert_eq!(crew_bar(21, 21).0, 0.5);
        // Never under a quarter, but still filled in proportion.
        assert_eq!(crew_bar(3, 6), (0.25, 0.5, 0));
        // More than a bar: a second layer, then back to the first.
        assert_eq!(crew_bar(63, 84), (1.0, 0.5, 1));
        assert_eq!(crew_bar(42, 84), (1.0, 1.0, 0));
        assert_eq!(crew_bar(0, 84).1, 0.0);
    }

    #[test]
    fn hud_systems_have_no_query_conflict() {
        let mut world = World::new();
        let mut sched = Schedule::default();
        sched.add_systems((update_bar_fills, compact_hud_for_touch, update_stat_labels));
        let _ = sched.initialize(&mut world);
    }
}
