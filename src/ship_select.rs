//! Ship selector: a grid of ship cards (art, name, fleet cost) plus a
//! detail panel with a slowly rotating ship, its origin, stat bars and
//! what its weapons do.
//!
//! Used two ways:
//! - `AppState::ShipSelect`, before local matches: every local player
//!   moves their own coloured cursor with their own keys (or taps a
//!   card) and locks in; the match starts once everyone is locked.
//! - The fleet builder (`melee`) reuses [`spawn_ship_card`],
//!   [`spawn_detail_panel`] and [`ShipDetailTarget`].

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;

use crate::ship::{rotation_frame_filename, MatchConfig, PlayerKind, ShipCatalog, ShipClass, ALL_CLASSES};
use crate::ui_theme::{self, GlowButton, UiFonts};
use crate::AppState;

pub struct ShipSelectPlugin;

impl Plugin for ShipSelectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShipDetailTarget>()
            .init_resource::<SelectState>()
            .add_systems(OnEnter(AppState::ShipSelect), (begin_select, spawn_select_ui).chain())
            .add_systems(OnExit(AppState::ShipSelect), despawn_select_ui)
            .add_systems(
                Update,
                (select_keyboard, select_pointer, select_buttons, style_select_cards, update_chips, launch_countdown)
                    .chain()
                    .run_if(in_state(AppState::ShipSelect)),
            )
            // Shared by the selector and the fleet builder.
            .add_systems(Update, (update_detail_panel, scroll_grids));
    }
}

// ---------------------------------------------------------------------------
// Shared pieces: art paths, stats, cards, detail panel
// ---------------------------------------------------------------------------

/// Asset path of a ship's north-facing sprite.
pub fn ship_art_path(class: ShipClass) -> String {
    format!("ships/{}/sprites/{}", class.code(), rotation_frame_filename(class, 0))
}

/// Short "what does it do" lines pulled from the ship's `.txt` notes:
/// the first paragraph under a heading mentioning the weapon/primary and
/// under one mentioning the special/secondary.
pub fn weapon_blurbs(description: &str) -> (String, String) {
    fn section(desc: &str, keys: &[&str]) -> String {
        let lines: Vec<&str> = desc.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let low = l.trim().to_ascii_lowercase();
            if low.is_empty() || low.len() > 40 || !keys.iter().any(|k| low.starts_with(k)) {
                continue;
            }
            // Same-line text after a colon ("Weapon: Fusion blast").
            let mut out = String::new();
            if let Some((_, rest)) = l.split_once(':') {
                out.push_str(rest.trim());
            }
            for l2 in lines.iter().skip(i + 1) {
                let t = l2.trim();
                if t.chars().all(|c| c == '-' || c == '=') && !t.is_empty() {
                    continue;
                }
                if t.is_empty() {
                    if out.is_empty() {
                        continue;
                    }
                    break;
                }
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(t);
                if out.len() > 220 {
                    break;
                }
            }
            if out.len() > 200 {
                let cut = out.char_indices().take_while(|(i, _)| *i < 197).last().map(|(i, c)| i + c.len_utf8()).unwrap_or(0);
                out.truncate(cut);
                out.push_str("...");
            }
            if !out.is_empty() {
                return out;
            }
        }
        String::new()
    }
    // Prose notes ("The main weapon fires ... / Its special ...") have no
    // headings: take the first paragraph that talks about each.
    fn paragraph(desc: &str, want: &[&str], avoid: &[&str]) -> String {
        let mut para = String::new();
        let mut found = String::new();
        let flush = |para: &mut String, found: &mut String| {
            let low = para.to_ascii_lowercase();
            if found.is_empty()
                && want.iter().any(|w| low.contains(w))
                && !avoid.iter().any(|a| low.contains(a))
            {
                *found = para.clone();
            }
            para.clear();
        };
        for l in desc.lines() {
            let t = l.trim();
            if t.is_empty() {
                flush(&mut para, &mut found);
            } else {
                if !para.is_empty() {
                    para.push(' ');
                }
                para.push_str(t);
            }
        }
        flush(&mut para, &mut found);
        if found.len() > 200 {
            let cut = found.char_indices().take_while(|(i, _)| *i < 197).last().map(|(i, c)| i + c.len_utf8()).unwrap_or(0);
            found.truncate(cut);
            found.push_str("...");
        }
        found
    }
    let mut weapon = section(description, &["weapon", "primary", "main weapon"]);
    if weapon.is_empty() {
        weapon = paragraph(
            description,
            &["main weapon", "primary weapon", "primary", "weapon", "main gun", "gun", "cannon", "fires"],
            &["special"],
        );
    }
    let mut special = section(description, &["special", "secondary"]);
    if special.is_empty() {
        special = paragraph(description, &["special"], &[]);
    }
    (weapon, special)
}

/// Per-stat maxima over the roster, for normalising the bars.
#[derive(Clone, Copy, Default)]
pub struct StatMax {
    crew: f32,
    batt: f32,
    speed: f32,
    accel: f32,
    agility: f32,
    damage: f32,
}

fn agility(turn_rate: f32) -> f32 {
    1.0 / (turn_rate.max(0.0) + 1.0)
}

pub fn stat_max(catalog: &ShipCatalog) -> StatMax {
    let mut m = StatMax::default();
    for c in ALL_CLASSES {
        if let Some(s) = catalog.stats_of(c) {
            m.crew = m.crew.max(s.crew_max as f32);
            m.batt = m.batt.max(s.batt_max as f32);
            m.speed = m.speed.max(s.speed_max);
            m.accel = m.accel.max(s.accel_rate);
            m.agility = m.agility.max(agility(s.turn_rate));
            m.damage = m.damage.max(s.weapon_damage as f32);
        }
    }
    m
}

/// A card in a ship grid.
#[derive(Component, Clone, Copy)]
pub struct ShipCard(pub ShipClass);

/// Coloured player markers on a card (index = player slot).
#[derive(Component)]
struct CardDot(usize);

/// Spawn one ship card (a [`GlowButton`]): art, name and cost badge.
pub fn spawn_ship_card(
    parent: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    assets: &AssetServer,
    catalog: &ShipCatalog,
    class: ShipClass,
    s: f32,
    extra: impl Bundle,
) {
    let name = catalog.name_of(class);
    let cost = catalog.cost_of(class);
    parent
        .spawn((
            ui_theme::glow_button_bundle(
                GlowButton::new(ui_theme::ACCENT),
                Node {
                    width: Val::Px(84.0 * s),
                    height: Val::Px(86.0 * s),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    padding: UiRect::new(Val::Px(3.0 * s), Val::Px(3.0 * s), Val::Px(7.0 * s), Val::Px(3.0 * s)),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(7.0 * s)),
                    ..default()
                },
            ),
            ShipCard(class),
            extra,
        ))
        .with_children(|card| {
            card.spawn((
                ImageNode::new(assets.load(ship_art_path(class))),
                Node { height: Val::Px(42.0 * s), max_width: Val::Px(66.0 * s), flex_shrink: 0.0, ..default() },
            ));
            let name_size = if name.len() > 20 { 11.0 } else { 12.5 };
            card.spawn((
                Text::new(name),
                fonts.body(name_size * s),
                TextColor(ui_theme::TEXT),
                TextLayout::new_with_justify(Justify::Center),
            ));
            // Cost badge.
            card.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    top: Val::Px(2.0 * s),
                    right: Val::Px(4.0 * s),
                    ..default()
                },
                Text::new(format!("{cost}")),
                fonts.bold(12.0 * s),
                TextColor(ui_theme::AMBER.with_alpha(0.9)),
            ));
            // Player markers (hidden until a cursor is here).
            card.spawn(Node {
                position_type: PositionType::Absolute,
                top: Val::Px(4.0 * s),
                left: Val::Px(4.0 * s),
                column_gap: Val::Px(2.0 * s),
                ..default()
            })
            .with_children(|dots| {
                for p in 0..4 {
                    dots.spawn((
                        CardDot(p),
                        Node {
                            width: Val::Px(8.0 * s),
                            height: Val::Px(8.0 * s),
                            border_radius: BorderRadius::all(Val::Px(4.0 * s)),
                            ..default()
                        },
                        BackgroundColor(ui_theme::player_color(p)),
                        Visibility::Hidden,
                    ));
                }
            });
        });
}

/// Which ship the detail panel shows (and in which player's colour).
#[derive(Resource, Default, Clone, Copy, PartialEq)]
pub struct ShipDetailTarget {
    pub class: Option<ShipClass>,
    pub slot: usize,
}

#[derive(Component)]
struct DetailArt;
#[derive(Component)]
struct DetailName;
#[derive(Component)]
struct DetailOrigin;
#[derive(Component)]
struct DetailCost;
#[derive(Component)]
struct DetailBar(usize);
#[derive(Component)]
struct DetailBarValue(usize);
#[derive(Component)]
struct DetailWeapon;
#[derive(Component)]
struct DetailSpecial;
#[derive(Component)]
struct DetailPanel {
    max: StatMax,
}

const STAT_LABELS: [&str; 6] = ["CREW", "BATTERY", "SPEED", "THRUST", "AGILITY", "DAMAGE"];

/// The detail panel: rotating art, name, origin, cost, six stat bars and
/// weapon/special notes. Driven by [`ShipDetailTarget`].
pub fn spawn_detail_panel(parent: &mut ChildSpawnerCommands, fonts: &UiFonts, catalog: &ShipCatalog, s: f32, width: Val) {
    parent
        .spawn((
            DetailPanel { max: stat_max(catalog) },
            ScrollGrid,
            ScrollPosition::default(),
            Node {
                width,
                flex_shrink: 1.0,
                min_height: Val::Px(0.0),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(16.0 * s)),
                row_gap: Val::Px(6.0 * s),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(10.0 * s)),
                ..default()
            },
            BackgroundColor(ui_theme::PANEL),
            BorderColor::all(ui_theme::LINE),
        ))
        .with_children(|p| {
            // Art on a soft radial glow.
            p.spawn((
                Node {
                    height: Val::Px(150.0 * s),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(Val::Px(8.0 * s)),
                    ..default()
                },
                BackgroundGradient(vec![bevy::ui::Gradient::Radial(bevy::ui::RadialGradient::new(
                    bevy::ui::UiPosition::CENTER,
                    bevy::ui::RadialGradientShape::ClosestSide,
                    vec![
                        bevy::ui::ColorStop::new(Color::srgba(0.25, 0.55, 0.85, 0.30), Val::Percent(0.0)),
                        bevy::ui::ColorStop::new(Color::srgba(0.0, 0.0, 0.0, 0.0), Val::Percent(100.0)),
                    ],
                ))]),
            ))
            .with_children(|a| {
                a.spawn((DetailArt, ImageNode::default(), Node { height: Val::Px(120.0 * s), ..default() }));
            });
            p.spawn(Node { justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::FlexEnd, ..default() })
                .with_children(|row| {
                    row.spawn((DetailName, Text::new(""), fonts.display(20.0 * s), TextColor(ui_theme::TEXT)));
                    row.spawn((DetailCost, Text::new(""), fonts.bold(18.0 * s), TextColor(ui_theme::AMBER)));
                });
            p.spawn((DetailOrigin, Text::new(""), fonts.body(14.0 * s), TextColor(ui_theme::TEXT_DIM)));
            p.spawn(Node { height: Val::Px(6.0 * s), ..default() });
            for (i, label) in STAT_LABELS.iter().enumerate() {
                p.spawn(Node { align_items: AlignItems::Center, column_gap: Val::Px(8.0 * s), ..default() })
                    .with_children(|row| {
                        row.spawn((
                            Text::new(*label),
                            fonts.display_light(10.5 * s),
                            TextColor(ui_theme::TEXT_DIM),
                            Node { width: Val::Px(70.0 * s), ..default() },
                        ));
                        row.spawn((
                            Node {
                                flex_grow: 1.0,
                                height: Val::Px(6.0 * s),
                                border_radius: BorderRadius::all(Val::Px(3.0 * s)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.07)),
                        ))
                        .with_children(|track| {
                            track.spawn((
                                DetailBar(i),
                                Node {
                                    width: Val::Percent(0.0),
                                    height: Val::Percent(100.0),
                                    border_radius: BorderRadius::all(Val::Px(3.0 * s)),
                                    ..default()
                                },
                                BackgroundColor(ui_theme::ACCENT),
                            ));
                        });
                        row.spawn((
                            DetailBarValue(i),
                            Text::new(""),
                            fonts.bold(13.0 * s),
                            TextColor(ui_theme::TEXT),
                            Node { width: Val::Px(30.0 * s), justify_content: JustifyContent::FlexEnd, ..default() },
                            TextLayout::new_with_justify(Justify::Right),
                        ));
                    });
            }
            p.spawn(Node { height: Val::Px(6.0 * s), ..default() });
            p.spawn((Text::new("PRIMARY"), fonts.display_light(10.5 * s), TextColor(ui_theme::ACCENT)));
            p.spawn((DetailWeapon, Text::new(""), fonts.body(13.5 * s), TextColor(ui_theme::TEXT)));
            p.spawn((Text::new("SPECIAL"), fonts.display_light(10.5 * s), TextColor(ui_theme::ACCENT)));
            p.spawn((DetailSpecial, Text::new(""), fonts.body(13.5 * s), TextColor(ui_theme::TEXT)));
        });
}

/// Rotation frames of the detail-panel ship (loaded on demand).
#[derive(Default)]
struct DetailFrames {
    class: Option<ShipClass>,
    frames: Vec<Handle<Image>>,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_detail_panel(
    target: Res<ShipDetailTarget>,
    catalog: Option<Res<ShipCatalog>>,
    assets: Res<AssetServer>,
    time: Res<Time<Real>>,
    mut cache: Local<DetailFrames>,
    mut shown: Local<Option<ShipDetailTarget>>,
    panels: Query<&DetailPanel>,
    mut art: Query<&mut ImageNode, With<DetailArt>>,
    mut texts: ParamSet<(
        Query<&mut Text, With<DetailName>>,
        Query<&mut Text, With<DetailOrigin>>,
        Query<&mut Text, With<DetailCost>>,
        Query<(&DetailBarValue, &mut Text)>,
        Query<&mut Text, With<DetailWeapon>>,
        Query<&mut Text, With<DetailSpecial>>,
    )>,
    mut bars: Query<(&DetailBar, &mut Node, &mut BackgroundColor)>,
) {
    let Ok(panel) = panels.single() else {
        *shown = None;
        return;
    };
    let (Some(class), Some(catalog)) = (target.class, catalog) else {
        return;
    };
    // Rotate: cycle the 64 frames (single-sprite ships stay still).
    if cache.class != Some(class) {
        cache.class = Some(class);
        let single = rotation_frame_filename(class, 0) == rotation_frame_filename(class, 1);
        let n = if single { 1 } else { 64 };
        cache.frames = (0..n)
            .map(|f| assets.load(format!("ships/{}/sprites/{}", class.code(), rotation_frame_filename(class, f))))
            .collect();
    }
    if !cache.frames.is_empty() {
        let n = cache.frames.len();
        let f = ((time.elapsed_secs() * 10.0) as usize) % n;
        // Spin clockwise from north (frames run counter-clockwise).
        let idx = (n - f) % n;
        if let Ok(mut img) = art.single_mut() {
            let h = &cache.frames[idx];
            if assets.is_loaded(h.id()) || img.image == Handle::default() {
                img.image = h.clone();
            }
        }
    }
    if *shown == Some(*target) {
        return;
    }
    *shown = Some(*target);
    let Some(stats) = catalog.stats_of(class) else {
        return;
    };
    let color = ui_theme::player_color(target.slot);
    if let Ok(mut t) = texts.p0().single_mut() {
        t.0 = stats.name.to_uppercase();
    }
    if let Ok(mut t) = texts.p1().single_mut() {
        t.0 = if stats.origin.is_empty() { String::new() } else { stats.origin.clone() };
    }
    if let Ok(mut t) = texts.p2().single_mut() {
        t.0 = format!("{} pts", stats.cost);
    }
    let m = panel.max;
    let vals = [
        (stats.crew_max as f32, m.crew, format!("{}", stats.crew_max)),
        (stats.batt_max as f32, m.batt, format!("{}", stats.batt_max)),
        (stats.speed_max, m.speed, format!("{:.0}", stats.speed_max)),
        (stats.accel_rate, m.accel, format!("{:.0}", stats.accel_rate)),
        (agility(stats.turn_rate), m.agility, format!("{:.0}", 10.0 * agility(stats.turn_rate) / m.agility.max(1e-3))),
        (stats.weapon_damage as f32, m.damage, format!("{}", stats.weapon_damage)),
    ];
    for (bar, mut node, mut bg) in &mut bars {
        let (v, max, _) = &vals[bar.0];
        node.width = Val::Percent((100.0 * v / max.max(1e-3)).clamp(3.0, 100.0));
        bg.0 = color;
    }
    for (bv, mut t) in &mut texts.p3() {
        t.0 = vals[bv.0].2.clone();
    }
    let (weapon, special) = weapon_blurbs(&stats.description);
    if let Ok(mut t) = texts.p4().single_mut() {
        t.0 = if weapon.is_empty() { "-".into() } else { weapon };
    }
    if let Ok(mut t) = texts.p5().single_mut() {
        t.0 = if special.is_empty() { "-".into() } else { special };
    }
}

/// A scrollable card grid (mouse wheel / trackpad).
#[derive(Component)]
pub struct ScrollGrid;

/// Mouse wheel or a finger drag scrolls the grid under the pointer.
fn scroll_grids(
    mut wheel: MessageReader<MouseWheel>,
    touches: Res<Touches>,
    windows: Query<&Window>,
    mut q: Query<(&mut ScrollPosition, &ComputedNode, &UiGlobalTransform), With<ScrollGrid>>,
) {
    let mut dy = 0.0;
    for ev in wheel.read() {
        dy += match ev.unit {
            MouseScrollUnit::Line => ev.y * 40.0,
            MouseScrollUnit::Pixel => ev.y,
        };
    }
    let mut at = windows.single().ok().and_then(|w| w.physical_cursor_position());
    for t in touches.iter() {
        dy += t.delta().y;
        let scale = windows.single().map(|w| w.scale_factor()).unwrap_or(1.0);
        at = Some(t.position() * scale);
    }
    if dy == 0.0 {
        return;
    }
    let scale = windows.single().map(|w| w.scale_factor()).unwrap_or(1.0);
    let n = q.iter().count();
    for (mut sp, node, gt) in &mut q {
        // With several scroll areas on screen, only the one under the
        // pointer moves.
        if n > 1 {
            if let Some(p) = at {
                if !node.contains_point(*gt, p) {
                    continue;
                }
            }
        }
        let max = (node.content_size().y - node.size().y).max(0.0) / scale;
        sp.y = (sp.y - dy).clamp(0.0, max);
    }
}

// ---------------------------------------------------------------------------
// The pre-match selector screen
// ---------------------------------------------------------------------------

#[derive(Resource, Default)]
struct SelectState {
    /// Card index under each slot's cursor.
    cursor: [usize; 4],
    locked: [bool; 4],
    /// Slots picking with keys/taps (local humans); the rest are AI.
    human: [bool; 4],
    slots: usize,
    /// Real time at which the match launches (everyone locked).
    launch_at: Option<f64>,
    /// Slot the detail panel follows (last to move).
    focus: usize,
}

#[derive(Component)]
struct SelectRoot;
#[derive(Component)]
struct SlotChip(usize);
#[derive(Component)]
struct ChipShip(usize);
#[derive(Component)]
struct ChipArt(usize);
#[derive(Component)]
struct ChipStatus(usize);
#[derive(Component)]
struct SelectBanner;
#[derive(Component, Clone, Copy, PartialEq)]
enum SelectAction {
    Back,
    Random,
    Fight,
}

fn card_index(class: ShipClass) -> usize {
    ALL_CLASSES.iter().position(|c| *c == class).unwrap_or(0)
}

fn begin_select(mut st: ResMut<SelectState>, config: Res<MatchConfig>, mut target: ResMut<ShipDetailTarget>) {
    *st = SelectState::default();
    st.slots = config.slot_count().min(4);
    for i in 0..st.slots {
        let kind = config.kind(i);
        st.human[i] = matches!(kind, Some(PlayerKind::Human));
        st.cursor[i] = config.first(i).map(card_index).unwrap_or(0);
        if !st.human[i] {
            // AI opponents get a random ship; reroll with RANDOM.
            st.cursor[i] = fastrand::usize(..ALL_CLASSES.len());
            st.locked[i] = true;
        }
    }
    *target = ShipDetailTarget { class: Some(ALL_CLASSES[st.cursor[0]]), slot: 0 };
}

fn spawn_select_ui(
    mut commands: Commands,
    fonts: Res<UiFonts>,
    assets: Res<AssetServer>,
    catalog: Res<ShipCatalog>,
    windows: Query<&Window>,
    st: Res<SelectState>,
    config: Res<MatchConfig>,
) {
    let s = ui_theme::ui_scale(&windows).min(1.0);
    let portrait = windows.single().map(|w| w.width() < w.height()).unwrap_or(false);
    commands
        .spawn((
            SelectRoot,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(18.0 * s)),
                row_gap: Val::Px(12.0 * s),
                ..default()
            },
            BackgroundColor(ui_theme::SCREEN_BG),
        ))
        .with_children(|root| {
            // Header: title + mode, then one chip per slot. (Left margin
            // keeps clear of the touch-controls toggle in the corner.)
            root.spawn(Node {
                margin: UiRect::left(Val::Px(46.0 * s)),
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(8.0 * s),
                ..default()
            })
            .with_children(|h| {
                h.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|t| {
                    t.spawn((Text::new("SELECT YOUR SHIP"), fonts.display(28.0 * s), TextColor(ui_theme::TEXT)));
                    let mode = if config.boss {
                        "Boss co-op"
                    } else if st.human[..st.slots].iter().filter(|h| **h).count() == 1 {
                        "Versus AI"
                    } else {
                        "Local versus"
                    };
                    t.spawn((
                        SelectBanner,
                        Text::new(mode.to_uppercase()),
                        fonts.display_light(12.0 * s),
                        TextColor(ui_theme::ACCENT),
                    ));
                });
                h.spawn(Node { column_gap: Val::Px(8.0 * s), flex_wrap: FlexWrap::Wrap, row_gap: Val::Px(6.0 * s), ..default() })
                    .with_children(|chips| {
                        for slot in 0..st.slots {
                            spawn_chip(chips, &fonts, slot, st.human[slot], s);
                        }
                    });
            });

            // Body: card grid + detail panel.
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
                    ScrollGrid,
                    Node {
                        flex_grow: 1.0,
                        min_height: Val::Px(0.0),
                        flex_wrap: FlexWrap::Wrap,
                        align_content: AlignContent::FlexStart,
                        justify_content: JustifyContent::Center,
                        column_gap: Val::Px(6.0 * s),
                        row_gap: Val::Px(6.0 * s),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollPosition::default(),
                ))
                .with_children(|grid| {
                    for class in ALL_CLASSES {
                        spawn_ship_card(grid, &fonts, &assets, &catalog, class, s, ());
                    }
                });
                spawn_detail_panel(
                    body,
                    &fonts,
                    &catalog,
                    s,
                    if portrait { Val::Percent(100.0) } else { Val::Px(360.0 * s) },
                );
            });

            // Footer: controls hint + buttons.
            root.spawn(Node {
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(8.0 * s),
                ..default()
            })
            .with_children(|f| {
                f.spawn((
                    Text::new(
                        "P1: arrows, / to lock, . to undo    P2: W A S D, Z to lock    Tap a ship, tap again to lock    Esc: back",
                    ),
                    fonts.body(13.0 * s),
                    TextColor(ui_theme::TEXT_FAINT),
                    Node { max_width: Val::Percent(60.0), ..default() },
                ));
                f.spawn(Node { column_gap: Val::Px(10.0 * s), ..default() }).with_children(|b| {
                    ui_theme::spawn_text_button(b, &fonts, SelectAction::Back, "BACK", ui_theme::TEXT_DIM, Val::Auto, 40.0 * s, 16.0 * s);
                    ui_theme::spawn_text_button(b, &fonts, SelectAction::Random, "RANDOM", ui_theme::ACCENT, Val::Auto, 40.0 * s, 16.0 * s);
                    ui_theme::spawn_text_button(b, &fonts, SelectAction::Fight, "FIGHT", ui_theme::AMBER, Val::Px(140.0 * s), 40.0 * s, 18.0 * s);
                });
            });
        });
}

fn spawn_chip(parent: &mut ChildSpawnerCommands, fonts: &UiFonts, slot: usize, human: bool, s: f32) {
    let color = ui_theme::player_color(slot);
    parent
        .spawn((
            SlotChip(slot),
            Node {
                width: Val::Px(178.0 * s),
                height: Val::Px(50.0 * s),
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0 * s),
                padding: UiRect::axes(Val::Px(8.0 * s), Val::Px(4.0 * s)),
                border: UiRect::left(Val::Px(4.0 * s)),
                border_radius: BorderRadius::all(Val::Px(6.0 * s)),
                ..default()
            },
            BackgroundColor(ui_theme::PANEL),
            BorderColor::all(color),
            ui_theme::no_glow(),
        ))
        .with_children(|c| {
            c.spawn((ChipArt(slot), ImageNode::default(), Node { height: Val::Px(34.0 * s), width: Val::Px(34.0 * s), ..default() }));
            c.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|t| {
                t.spawn(Node { column_gap: Val::Px(6.0 * s), ..default() }).with_children(|r| {
                    r.spawn((Text::new(format!("P{}", slot + 1)), fonts.display(12.0 * s), TextColor(color)));
                    r.spawn((
                        ChipStatus(slot),
                        Text::new(if human { "CHOOSING" } else { "AI" }),
                        fonts.display_light(10.0 * s),
                        TextColor(ui_theme::TEXT_DIM),
                    ));
                });
                t.spawn((ChipShip(slot), Text::new(""), fonts.bold(14.0 * s), TextColor(ui_theme::TEXT)));
            });
        });
}

fn despawn_select_ui(mut commands: Commands, q: Query<Entity, With<SelectRoot>>, mut target: ResMut<ShipDetailTarget>) {
    for e in &q {
        commands.entity(e).try_despawn();
    }
    target.class = None;
}

/// Grid columns, measured from the laid-out cards (for up/down moves).
fn grid_columns(cards: &Query<(&ShipCard, &ComputedNode, &UiGlobalTransform)>) -> usize {
    let mut first_row_y = None;
    let mut cols = 0;
    for (card, _, gt) in cards.iter() {
        if card.0 == ALL_CLASSES[0] || first_row_y.is_none() {
            first_row_y.get_or_insert(gt.translation.y);
        }
    }
    let Some(y0) = first_row_y else { return 1 };
    for (_, _, gt) in cards.iter() {
        if (gt.translation.y - y0).abs() < 4.0 {
            cols += 1;
        }
    }
    cols.max(1)
}

#[allow(clippy::too_many_arguments)]
fn select_keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    bindings: Res<crate::input::KeyBindings>,
    mut st: ResMut<SelectState>,
    mut target: ResMut<ShipDetailTarget>,
    mut next: ResMut<NextState<AppState>>,
    cards: Query<(&ShipCard, &ComputedNode, &UiGlobalTransform)>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }
    let n = ALL_CLASSES.len();
    let cols = grid_columns(&cards);
    for slot in 0..st.slots {
        if !st.human[slot] {
            continue;
        }
        let b = &bindings.slots[slot];
        let down = crate::input::DEFAULT_KEYMAP[slot][3].0;
        let (left, right, up, fire, special) = (b[0], b[1], b[2], b[3], b[4]);
        let lock = keys.just_pressed(fire) || (slot == 0 && keys.just_pressed(KeyCode::Enter));
        let undo = keys.just_pressed(special) || (slot == 0 && keys.just_pressed(KeyCode::Backspace));
        if st.locked[slot] {
            if undo {
                st.locked[slot] = false;
                st.launch_at = None;
            }
            continue;
        }
        let mut c = st.cursor[slot] as i64;
        let mut moved = false;
        if keys.just_pressed(left) {
            c -= 1;
            moved = true;
        }
        if keys.just_pressed(right) {
            c += 1;
            moved = true;
        }
        if keys.just_pressed(up) {
            c -= cols as i64;
            moved = true;
        }
        if keys.just_pressed(down) {
            c += cols as i64;
            moved = true;
        }
        if moved {
            st.cursor[slot] = c.rem_euclid(n as i64) as usize;
            st.focus = slot;
        }
        if lock {
            st.locked[slot] = true;
            st.focus = slot;
        }
    }
    let f = st.focus;
    let want = ShipDetailTarget { class: Some(ALL_CLASSES[st.cursor[f]]), slot: f };
    if *target != want && keys.get_just_pressed().next().is_some() {
        *target = want;
    }
}

/// Hover previews a ship; a click/tap picks it for the first local
/// player still choosing (and locks it in).
fn select_pointer(
    mut st: ResMut<SelectState>,
    mut target: ResMut<ShipDetailTarget>,
    cards: Query<(&ShipCard, &Interaction), Changed<Interaction>>,
) {
    for (card, interaction) in &cards {
        let active = (0..st.slots).find(|&i| st.human[i] && !st.locked[i]);
        match interaction {
            Interaction::Hovered => {
                *target = ShipDetailTarget { class: Some(card.0), slot: active.unwrap_or(st.focus) };
            }
            Interaction::Pressed => {
                // First tap selects (and shows the details); tapping the
                // selected card again locks it in. Also keeps a scroll
                // drag that starts on a card from picking it.
                if let Some(slot) = active {
                    let idx = card_index(card.0);
                    if st.cursor[slot] == idx {
                        st.locked[slot] = true;
                    } else {
                        st.cursor[slot] = idx;
                    }
                    st.focus = slot;
                    *target = ShipDetailTarget { class: Some(card.0), slot };
                }
            }
            Interaction::None => {}
        }
    }
}

fn select_buttons(
    mut st: ResMut<SelectState>,
    q: Query<(&SelectAction, &Interaction), Changed<Interaction>>,
    mut next: ResMut<NextState<AppState>>,
    time: Res<Time<Real>>,
) {
    for (action, interaction) in &q {
        if *interaction != Interaction::Pressed {
            continue;
        }
        match action {
            SelectAction::Back => next.set(AppState::MainMenu),
            SelectAction::Random => {
                for i in 0..st.slots {
                    if !st.locked[i] || !st.human[i] {
                        st.cursor[i] = fastrand::usize(..ALL_CLASSES.len());
                    }
                }
            }
            SelectAction::Fight => {
                // Lock everyone in as they stand and go.
                for i in 0..st.slots {
                    st.locked[i] = true;
                }
                st.launch_at = Some(time.elapsed_secs_f64());
            }
        }
    }
}

/// Card borders/dots follow the players' cursors.
fn style_select_cards(
    st: Res<SelectState>,
    mut cards: Query<(&ShipCard, &mut GlowButton, &Children)>,
    children: Query<&Children>,
    mut dots: Query<(&CardDot, &mut Visibility)>,
) {
    if !st.is_changed() {
        return;
    }
    for (card, mut b, kids) in &mut cards {
        let idx = card_index(card.0);
        let here: Vec<usize> = (0..st.slots).filter(|&s| st.cursor[s] == idx).collect();
        let accent = here.first().map(|&s| ui_theme::player_color(s)).unwrap_or(ui_theme::ACCENT);
        let selected = !here.is_empty();
        let locked = here.iter().any(|&s| st.locked[s]);
        let fill = if locked { ui_theme::PANEL_HI } else { ui_theme::PANEL };
        if b.selected != selected || b.accent != accent || b.fill != fill {
            b.selected = selected;
            b.accent = accent;
            b.fill = fill;
        }
        for kid in kids.iter() {
            if let Ok(grand) = children.get(kid) {
                for g in grand.iter() {
                    if let Ok((dot, mut vis)) = dots.get_mut(g) {
                        let want = if here.contains(&dot.0) { Visibility::Inherited } else { Visibility::Hidden };
                        if *vis != want {
                            *vis = want;
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::type_complexity)]
fn update_chips(
    st: Res<SelectState>,
    catalog: Res<ShipCatalog>,
    assets: Res<AssetServer>,
    mut chips: Query<(&SlotChip, &mut BoxShadow)>,
    mut arts: Query<(&ChipArt, &mut ImageNode)>,
    mut texts: ParamSet<(Query<(&ChipShip, &mut Text)>, Query<(&ChipStatus, &mut Text, &mut TextColor)>)>,
) {
    if !st.is_changed() {
        return;
    }
    for (chip, mut shadow) in &mut chips {
        *shadow = if st.locked[chip.0] && st.human[chip.0] {
            ui_theme::glow(ui_theme::player_color(chip.0), 12.0)
        } else {
            ui_theme::no_glow()
        };
    }
    for (a, mut img) in &mut arts {
        img.image = assets.load(ship_art_path(ALL_CLASSES[st.cursor[a.0]]));
    }
    for (c, mut t) in &mut texts.p0() {
        t.0 = catalog.name_of(ALL_CLASSES[st.cursor[c.0]]);
    }
    for (c, mut t, mut color) in &mut texts.p1() {
        let (label, col) = if !st.human[c.0] {
            ("AI", ui_theme::TEXT_DIM)
        } else if st.locked[c.0] {
            ("LOCKED IN", ui_theme::player_color(c.0))
        } else {
            ("CHOOSING", ui_theme::TEXT_DIM)
        };
        t.0 = label.into();
        color.0 = col;
    }
}

/// Everyone locked → short countdown → match.
fn launch_countdown(
    mut st: ResMut<SelectState>,
    time: Res<Time<Real>>,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
    mut banner: Query<&mut Text, With<SelectBanner>>,
) {
    let now = time.elapsed_secs_f64();
    let all = st.slots > 0 && (0..st.slots).all(|i| st.locked[i]);
    if !all {
        if st.launch_at.is_some() {
            st.launch_at = None;
        }
        return;
    }
    let at = *st.launch_at.get_or_insert(now + 1.2);
    if let Ok(mut t) = banner.single_mut() {
        let msg = "ALL LOCKED IN  -  LAUNCHING".to_string();
        if t.0 != msg {
            t.0 = msg;
        }
    }
    if now >= at {
        for i in 0..st.slots {
            config.set_single(i, ALL_CLASSES[st.cursor[i]]);
        }
        info!(
            "ship select: {:?}",
            (0..st.slots).map(|i| ALL_CLASSES[st.cursor[i]]).collect::<Vec<_>>()
        );
        next.set(AppState::InMatch);
    }
}
