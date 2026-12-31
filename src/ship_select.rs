//! Ship selector: a grid of ship cards (art, name, fleet cost) plus a
//! detail panel with a slowly rotating ship, its origin, stat bars and
//! what its weapons do.
//!
//! Used two ways:
//! - `AppState::ShipSelect`, before local matches: every local player
//!   moves their own coloured cursor with their own keys (or taps a
//!   card) and locks in; the match starts once everyone is locked.
//! - Before online quick matches (with [`OnlineSelect`]): blind pick,
//!   exchanged over the control channel like melee rosters.
//! - The fleet builder (`melee`) reuses [`spawn_grouped_cards`],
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
            .init_resource::<ScrollToCard>()
            .add_systems(OnEnter(AppState::ShipSelect), (begin_select, spawn_select_ui).chain())
            .add_systems(OnExit(AppState::ShipSelect), despawn_select_ui)
            .add_systems(
                Update,
                (select_keyboard, select_pointer, select_buttons, online_select_sync, style_select_cards, update_chips, launch_countdown)
                    .chain()
                    .run_if(in_state(AppState::ShipSelect)),
            )
            // Shared by the selector and the fleet builder.
            .add_systems(Update, (update_detail_panel, scroll_grids, scroll_to_card));
    }
}

// ---------------------------------------------------------------------------
// Shared pieces: art paths, stats, cards, detail panel
// ---------------------------------------------------------------------------

/// Asset path of a ship's north-facing sprite.
pub fn ship_art_path(class: ShipClass) -> String {
    // The Ayron's hull is drawn from parts in play (its hull image is a
    // 1x1 placeholder); the card uses a picture assembled from them.
    if class == ShipClass::Ayrbs {
        return "ships/ayrbs/sprites/card.png".into();
    }
    if crate::hdart::use_hd(class) {
        return crate::hdart::hd_frame_path(class.code(), 0);
    }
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
    // TW-Light notes: "fire = text..." / "special = text..." paragraphs.
    fn inline(desc: &str, keys: &[&str]) -> String {
        let lines: Vec<&str> = desc.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let t = l.trim();
            let low = t.to_ascii_lowercase();
            let Some(k) = keys.iter().find(|k| low.starts_with(**k)) else { continue };
            let rest = t[k.len()..].trim_start();
            // "fire = ...", "Main weapon: ...", "fire - ...", or (for a
            // "... button" key) straight into the text.
            let rest = match rest.strip_prefix(['=', ':', '-']) {
                Some(r) => r,
                None if k.ends_with("button") => rest,
                None => continue,
            };
            let mut out = rest.trim().to_string();
            for l2 in lines.iter().skip(i + 1) {
                let t2 = l2.trim();
                if t2.is_empty() || out.len() > 220 {
                    break;
                }
                out.push(' ');
                out.push_str(t2);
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
    let mut weapon = inline(description, &["main weapon", "fire button", "fire", "main", "primary", "weapon"]);
    // Notes run together on one line ("Main weapon: ... Special: ..."):
    // stop at the special.
    if let Some(i) = weapon.to_ascii_lowercase().find("special").filter(|i| *i > 12) {
        weapon.truncate(i);
        weapon = weapon.trim_end().to_string();
    }
    if weapon.is_empty() {
        weapon = section(description, &["weapon", "primary", "main weapon"]);
    }
    if weapon.is_empty() {
        weapon = paragraph(
            description,
            &["main weapon", "primary weapon", "primary", "weapon", "the main", "main gun", "gun", "cannon", "fires"],
            &["special"],
        );
    }
    let mut special = inline(description, &["special weapon", "special button", "special", "secondary"]);
    if special.is_empty() {
        special = section(description, &["special", "secondary"]);
    }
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

/// Which game a ship first appeared in. Grids are grouped by this.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShipOrigin {
    Sc1,
    Sc2,
    Sc3,
    TimeWarp,
    TwLight,
    /// Made for this game.
    Original,
}

impl ShipOrigin {
    pub const ALL: [ShipOrigin; 6] = [Self::Sc1, Self::Sc2, Self::Sc3, Self::TimeWarp, Self::TwLight, Self::Original];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sc1 => "Star Control",
            Self::Sc2 => "Star Control II",
            Self::Sc3 => "Star Control 3",
            Self::TimeWarp => "TimeWarp",
            Self::TwLight => "TW-Light",
            Self::Original => "Starcon Originals",
        }
    }
}

/// Origin of a ship. Star Control races are known by code; the fan-made
/// rest follow the `.ini` `Origin` tag: `TWa`/`TWs` mark ships from the
/// TimeWarp project itself, `Starcon` ships
/// new to this game, and anything else came later with TW-Light.
pub fn origin_of(class: ShipClass, catalog: &ShipCatalog) -> ShipOrigin {
    const SC1: [&str; 14] = [
        "earcr", "spael", "yehte", "umgdr", "kzedr", "mycpo", "shosc", "arisk", "andgu", "chebr", "ilwav", "mmrxf",
        "syrpe", "vuxin",
    ];
    const SC2: [&str; 11] = [
        "pkufu", "thrto", "supbl", "kohma", "druma", "utwju", "zfpst", "orzne", "slypr", "chmav", "meltr",
    ];
    const SC3: [&str; 11] = [
        "dakvi", "harra", "lk_sa", "owavo", "plopl", "ktacr", "vyrin", "exqen", "dooco", "clapi", "xchex",
    ];
    let code = class.code();
    if SC1.contains(&code) {
        return ShipOrigin::Sc1;
    }
    if SC2.contains(&code) {
        return ShipOrigin::Sc2;
    }
    if SC3.contains(&code) {
        return ShipOrigin::Sc3;
    }
    let tag = catalog.stats_of(class).map(|s| s.origin.trim().to_ascii_lowercase()).unwrap_or_default();
    // Fan ships tagged SC3 in their .ini (the Herald Eradicator).
    if tag.starts_with("sc3") {
        return ShipOrigin::Sc3;
    }
    if tag == "starcon" {
        return ShipOrigin::Original;
    }
    if tag.starts_with("tw") {
        ShipOrigin::TimeWarp
    } else {
        ShipOrigin::TwLight
    }
}

/// Main author of a fan ship, from its `.ini` `Coders` line: the first
/// name listed ("Tau (and Jad)" -> Tau, "GeomanNL-Jad" -> GeomanNL).
/// orz and Launchpad co-wrote most of theirs, so they share a group.
pub fn main_author(coders: &str) -> String {
    let first = coders
        .split([',', '(', '+'])
        .next()
        .unwrap_or("")
        .split(" and ")
        .next()
        .unwrap_or("")
        .trim();
    let first = first.strip_suffix("-Jad").unwrap_or(first).trim();
    let lower = first.to_ascii_lowercase();
    if lower.starts_with("orz") || lower.starts_with("launchpad") || lower.starts_with("alstar orz") {
        return "orz & Launchpad".into();
    }
    first.split_whitespace().next().map_or(String::new(), |w| if first.len() <= 16 { first.to_string() } else { w.to_string() })
}

/// Authors need this many ships for a subgroup of their own; the rest
/// share "Other authors".
const AUTHOR_MIN_SHIPS: usize = 3;
/// Only origins this big get split by author (the fan-made TimeWarp list).
const SPLIT_ORIGIN_OVER: usize = 20;

/// Ships by origin, and the big fan-made origins split again by author:
/// (origin, [(author subgroup or None, ships)]). Display order; empty
/// groups left out. Author subgroups run biggest first, "Other authors"
/// last.
pub fn ship_sections(catalog: &ShipCatalog) -> Vec<(ShipOrigin, Vec<(Option<String>, Vec<ShipClass>)>)> {
    ShipOrigin::ALL
        .iter()
        .filter_map(|&o| {
            let ships: Vec<ShipClass> = ALL_CLASSES.iter().copied().filter(|&c| origin_of(c, catalog) == o).collect();
            if ships.is_empty() {
                return None;
            }
            if matches!(o, ShipOrigin::Sc1 | ShipOrigin::Sc2 | ShipOrigin::Sc3) || ships.len() <= SPLIT_ORIGIN_OVER {
                return Some((o, vec![(None, ships)]));
            }
            let author = |c: ShipClass| catalog.stats_of(c).map(|s| main_author(&s.coders)).unwrap_or_default();
            let mut by: Vec<(String, Vec<ShipClass>)> = Vec::new();
            let mut other = Vec::new();
            for &c in &ships {
                let a = author(c);
                match by.iter_mut().find(|(n, _)| *n == a) {
                    Some((_, v)) => v.push(c),
                    None => by.push((a, vec![c])),
                }
            }
            by.retain(|(n, v)| {
                let keep = !n.is_empty() && v.len() >= AUTHOR_MIN_SHIPS;
                if !keep {
                    other.extend(v.iter().copied());
                }
                keep
            });
            by.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
            let mut subs: Vec<(Option<String>, Vec<ShipClass>)> = by.into_iter().map(|(n, v)| (Some(n), v)).collect();
            if !other.is_empty() {
                // Keep the original order among the leftovers.
                other.sort_by_key(|c| ships.iter().position(|x| x == c));
                subs.push((Some("Other authors".into()), other));
            }
            Some((o, subs))
        })
        .collect()
}

/// Ships grouped by origin, in display order (empty groups left out).
pub fn ship_groups(catalog: &ShipCatalog) -> Vec<(ShipOrigin, Vec<ShipClass>)> {
    ship_sections(catalog)
        .into_iter()
        .map(|(o, subs)| (o, subs.into_iter().flat_map(|(_, v)| v).collect()))
        .collect()
}

/// Every ship in the order the grids show them.
pub fn grid_order(catalog: &ShipCatalog) -> Vec<ShipClass> {
    ship_groups(catalog).into_iter().flat_map(|(_, v)| v).collect()
}

/// Fill a wrapping grid with one titled section per origin.
pub fn spawn_grouped_cards<B: Bundle>(
    grid: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    assets: &AssetServer,
    catalog: &ShipCatalog,
    s: f32,
    extra: impl Fn(ShipClass) -> B,
) {
    for (i, (origin, subs)) in ship_sections(catalog).into_iter().enumerate() {
        let total: usize = subs.iter().map(|(_, v)| v.len()).sum();
        grid.spawn(Node {
            width: Val::Percent(100.0),
            align_items: AlignItems::Center,
            column_gap: Val::Px(10.0 * s),
            margin: UiRect::top(Val::Px(if i == 0 { 0.0 } else { 10.0 * s })),
            ..default()
        })
        .with_children(|h| {
            h.spawn((
                Text::new(origin.label().to_uppercase()),
                fonts.display(13.0 * s),
                TextColor(ui_theme::ACCENT),
            ));
            h.spawn((
                Text::new(format!("{total}")),
                fonts.bold(13.0 * s),
                TextColor(ui_theme::TEXT_FAINT),
            ));
            h.spawn((Node { flex_grow: 1.0, height: Val::Px(1.0), ..default() }, BackgroundColor(ui_theme::LINE)));
        });
        for (author, classes) in subs {
            if let Some(author) = author {
                // Author subheading: smaller, indented, under the origin.
                grid.spawn(Node {
                    width: Val::Percent(100.0),
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(8.0 * s),
                    padding: UiRect::left(Val::Px(14.0 * s)),
                    margin: UiRect::top(Val::Px(6.0 * s)),
                    ..default()
                })
                .with_children(|h| {
                    h.spawn((Text::new(author), fonts.bold(12.0 * s), TextColor(ui_theme::TEXT)));
                    h.spawn((
                        Text::new(format!("{}", classes.len())),
                        fonts.bold(11.0 * s),
                        TextColor(ui_theme::TEXT_FAINT),
                    ));
                    h.spawn((
                        Node { flex_grow: 1.0, height: Val::Px(1.0), ..default() },
                        BackgroundColor(ui_theme::LINE.with_alpha(0.4)),
                    ));
                });
            }
            for class in classes {
                spawn_ship_card(grid, fonts, assets, catalog, class, s, extra(class));
            }
        }
    }
}

/// The card one row above/below `from` (nearest horizontally), for
/// arrow-key moves in grids whose rows aren't uniform.
pub fn card_vertical(cards: &Query<(&ShipCard, &ComputedNode, &UiGlobalTransform)>, from: ShipClass, down: bool) -> Option<ShipClass> {
    let (_, _, at) = cards.iter().find(|(c, _, _)| c.0 == from)?;
    let p = at.translation;
    let mut best: Option<(f32, f32, ShipClass)> = None;
    for (c, _, gt) in cards.iter() {
        let dy = if down { gt.translation.y - p.y } else { p.y - gt.translation.y };
        if dy < 4.0 {
            continue;
        }
        let dx = (gt.translation.x - p.x).abs();
        let better = match best {
            None => true,
            Some((by, bx, _)) => dy < by - 4.0 || ((dy - by).abs() <= 4.0 && dx < bx),
        };
        if better {
            best = Some((dy, dx, c.0));
        }
    }
    best.map(|b| b.2)
}

/// Ask the grid holding this card to scroll it into view.
#[derive(Resource, Default)]
pub struct ScrollToCard(pub Option<ShipClass>);

fn scroll_to_card(
    mut req: ResMut<ScrollToCard>,
    windows: Query<&Window>,
    cards: Query<(&ShipCard, &ComputedNode, &UiGlobalTransform, &ChildOf)>,
    mut grids: Query<(&mut ScrollPosition, &ComputedNode, &UiGlobalTransform), With<ScrollGrid>>,
) {
    let Some(class) = req.0.take() else { return };
    let scale = windows.single().map(|w| w.scale_factor()).unwrap_or(1.0);
    let Some((_, cn, cgt, parent)) = cards.iter().find(|(c, ..)| c.0 == class) else { return };
    let Ok((mut sp, gn, ggt)) = grids.get_mut(parent.parent()) else { return };
    let pad = 8.0 * scale;
    let (ctop, cbot) = (cgt.translation.y - cn.size().y / 2.0, cgt.translation.y + cn.size().y / 2.0);
    let (gtop, gbot) = (ggt.translation.y - gn.size().y / 2.0, ggt.translation.y + gn.size().y / 2.0);
    let max = (gn.content_size().y - gn.size().y).max(0.0) / scale;
    if ctop < gtop + pad {
        sp.y = (sp.y - (gtop + pad - ctop) / scale).clamp(0.0, max);
    } else if cbot > gbot - pad {
        sp.y = (sp.y + (cbot - (gbot - pad)) / scale).clamp(0.0, max);
    }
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
                // Shrinks vertically in a column (fleet builder) but never
                // narrows in a row, or the grid beside it would reflow
                // whenever the description text changes.
                width,
                min_width: width,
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
    hd: bool,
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
    let hd = crate::hdart::use_hd(class);
    if cache.class != Some(class) || cache.hd != hd {
        cache.class = Some(class);
        cache.hd = hd;
        cache.frames = if hd {
            (0..64).map(|f| assets.load(crate::hdart::hd_frame_path(class.code(), f))).collect()
        } else {
            let single = rotation_frame_filename(class, 0) == rotation_frame_filename(class, 1);
            let n = if single { 1 } else { 64 };
            (0..n)
                .map(|f| assets.load(format!("ships/{}/sprites/{}", class.code(), rotation_frame_filename(class, f))))
                .collect()
        };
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
        t.0 = origin_of(class, &catalog).label().to_string();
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

/// Present while the selector runs for an online match: only `local`
/// picks here; the others' picks arrive as control packets and stay
/// hidden until everyone has locked in (blind pick).
#[derive(Resource, Clone, Copy)]
pub struct OnlineSelect {
    pub local: usize,
}

/// Seconds an online player gets to choose before their highlighted
/// ship is locked in for them.
const ONLINE_PICK_S: f64 = 30.0;
/// Give up on an online selection that never completes (peer gone).
const ONLINE_GIVE_UP_S: f64 = 75.0;

#[derive(Resource, Default)]
struct SelectState {
    /// Cards in display order (grouped by origin).
    order: Vec<ShipClass>,
    /// Index into `order` under each slot's cursor.
    cursor: [usize; 4],
    locked: [bool; 4],
    /// Slots picking with keys/taps on this machine.
    human: [bool; 4],
    /// Online players on other machines.
    remote: [bool; 4],
    slots: usize,
    /// Real time at which the match launches (everyone locked).
    launch_at: Option<f64>,
    /// Slot the detail panel follows (last to move).
    focus: usize,
    /// Online: local slot, and when the selector opened.
    online: Option<usize>,
    opened_at: Option<f64>,
}

impl SelectState {
    fn index_of(&self, class: ShipClass) -> usize {
        self.order.iter().position(|c| *c == class).unwrap_or(0)
    }
    fn class_at(&self, slot: usize) -> ShipClass {
        self.order.get(self.cursor[slot]).copied().unwrap_or(ALL_CLASSES[0])
    }
    /// Slots whose cursor is shown on this machine (not remote players').
    fn visible(&self, slot: usize) -> bool {
        !self.remote[slot]
    }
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

fn begin_select(
    mut st: ResMut<SelectState>,
    config: Res<MatchConfig>,
    catalog: Res<ShipCatalog>,
    online: Option<Res<OnlineSelect>>,
    params: Option<Res<crate::netplay::NetLaunchParams>>,
    time: Res<Time<Real>>,
    mut target: ResMut<ShipDetailTarget>,
) {
    *st = SelectState { order: grid_order(&catalog), ..default() };
    st.slots = config.slot_count().min(4);
    st.online = online.map(|o| o.local);
    st.opened_at = Some(time.elapsed_secs_f64());
    for i in 0..st.slots {
        let kind = config.kind(i);
        st.human[i] = matches!(kind, Some(PlayerKind::Human));
        st.remote[i] = matches!(kind, Some(PlayerKind::Remote));
        st.cursor[i] = config.first(i).map(|c| st.index_of(c)).unwrap_or(0);
        if matches!(kind, Some(PlayerKind::Ai)) {
            st.locked[i] = true;
            // Offline AI gets a random ship (reroll with RANDOM). Online
            // it keeps the configured one so every peer agrees.
            if st.online.is_none() {
                st.cursor[i] = fastrand::usize(..st.order.len());
            }
        }
    }
    // Test sweep (`ships=` launch param): no choosing, start on the list.
    if let (Some(local), Some(p)) = (st.online, params.as_ref()) {
        if !p.ships.is_empty() {
            let class = p.ships[local % p.ships.len()];
            st.cursor[local] = st.index_of(class);
            st.locked[local] = true;
        }
    }
    let focus = st.online.unwrap_or(0);
    st.focus = focus;
    *target = ShipDetailTarget { class: Some(st.class_at(focus)), slot: focus };
    if let Some(local) = st.online {
        info!("ship select: online, local slot {local}");
    }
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
                    let mode = if st.online.is_some() {
                        "Online match"
                    } else if config.heist {
                        "Co-op heist"
                    } else if config.boss {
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
                            let you = st.online == Some(slot);
                            spawn_chip(chips, &fonts, slot, you, s);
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
                        justify_content: JustifyContent::FlexStart,
                        column_gap: Val::Px(6.0 * s),
                        row_gap: Val::Px(6.0 * s),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollPosition::default(),
                ))
                .with_children(|grid| {
                    spawn_grouped_cards(grid, &fonts, &assets, &catalog, s, |_| ());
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
                let hint = if st.online.is_some() {
                    "Arrows to move    / or Enter to lock in    Tap a ship, tap again to lock    Picks are revealed when everyone is ready"
                } else {
                    "P1: arrows, / to lock, . to undo    P2: W A S D, Z to lock    Tap a ship, tap again to lock    Esc: back"
                };
                f.spawn((
                    Text::new(hint),
                    fonts.body(13.0 * s),
                    TextColor(ui_theme::TEXT_FAINT),
                    Node { max_width: Val::Percent(60.0), ..default() },
                ));
                f.spawn(Node { column_gap: Val::Px(10.0 * s), ..default() }).with_children(|b| {
                    let back = if st.online.is_some() { "LEAVE" } else { "BACK" };
                    let fight = if st.online.is_some() { "LOCK IN" } else { "FIGHT" };
                    ui_theme::spawn_text_button(b, &fonts, SelectAction::Back, back, ui_theme::TEXT_DIM, Val::Auto, 40.0 * s, 16.0 * s);
                    ui_theme::spawn_text_button(b, &fonts, SelectAction::Random, "RANDOM", ui_theme::ACCENT, Val::Auto, 40.0 * s, 16.0 * s);
                    ui_theme::spawn_text_button(b, &fonts, SelectAction::Fight, fight, ui_theme::AMBER, Val::Px(140.0 * s), 40.0 * s, 18.0 * s);
                });
            });
        });
}

fn spawn_chip(parent: &mut ChildSpawnerCommands, fonts: &UiFonts, slot: usize, you: bool, s: f32) {
    let color = ui_theme::player_color(slot);
    parent
        .spawn((
            SlotChip(slot),
            Node {
                width: Val::Px(200.0 * s),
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
                    let label = if you { format!("P{} YOU", slot + 1) } else { format!("P{}", slot + 1) };
                    r.spawn((Text::new(label), fonts.display(12.0 * s), TextColor(color)));
                    r.spawn((ChipStatus(slot), Text::new(""), fonts.display_light(10.0 * s), TextColor(ui_theme::TEXT_DIM)));
                });
                t.spawn((ChipShip(slot), Text::new(""), fonts.bold(14.0 * s), TextColor(ui_theme::TEXT)));
            });
        });
}

fn despawn_select_ui(
    mut commands: Commands,
    q: Query<Entity, With<SelectRoot>>,
    mut target: ResMut<ShipDetailTarget>,
) {
    for e in &q {
        commands.entity(e).try_despawn();
    }
    target.class = None;
    commands.remove_resource::<OnlineSelect>();
}

#[allow(clippy::too_many_arguments)]
fn select_keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    bindings: Res<crate::input::KeyBindings>,
    mut st: ResMut<SelectState>,
    mut target: ResMut<ShipDetailTarget>,
    mut next: ResMut<NextState<AppState>>,
    mut scroll: ResMut<ScrollToCard>,
    cards: Query<(&ShipCard, &ComputedNode, &UiGlobalTransform)>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }
    let n = st.order.len().max(1);
    for slot in 0..st.slots {
        if !st.human[slot] {
            continue;
        }
        // Online, the local player always uses the P1 keys.
        let k = if st.online.is_some() { 0 } else { slot };
        let b = &bindings.slots[k];
        let down = crate::input::DEFAULT_KEYMAP[k][3].0;
        let (left, right, up, fire, special) = (b[0], b[1], b[2], b[3], b[4]);
        let lock = keys.just_pressed(fire) || (k == 0 && keys.just_pressed(KeyCode::Enter));
        let undo = keys.just_pressed(special) || (k == 0 && keys.just_pressed(KeyCode::Backspace));
        if st.locked[slot] {
            // A pick already sent to the other players can't be taken back.
            if undo && st.online.is_none() {
                st.locked[slot] = false;
                st.launch_at = None;
            }
            continue;
        }
        let mut c = st.cursor[slot];
        let mut moved = false;
        if keys.just_pressed(left) {
            c = (c + n - 1) % n;
            moved = true;
        }
        if keys.just_pressed(right) {
            c = (c + 1) % n;
            moved = true;
        }
        if keys.just_pressed(up) || keys.just_pressed(down) {
            let from = st.class_at(slot);
            let to = card_vertical(&cards, from, keys.just_pressed(down)).unwrap_or(from);
            c = st.index_of(to);
            moved = true;
        }
        if moved {
            st.cursor[slot] = c;
            st.focus = slot;
            scroll.0 = Some(st.class_at(slot));
        }
        if lock {
            st.locked[slot] = true;
            st.focus = slot;
        }
    }
    let f = st.focus;
    let want = ShipDetailTarget { class: Some(st.class_at(f)), slot: f };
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
                    let idx = st.index_of(card.0);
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
        let n = st.order.len().max(1);
        match action {
            SelectAction::Back => next.set(AppState::MainMenu),
            SelectAction::Random => {
                for i in 0..st.slots {
                    // Online, only your own unlocked pick rerolls (AI
                    // ships must stay identical on every peer).
                    let reroll = if st.online.is_some() {
                        st.human[i] && !st.locked[i]
                    } else {
                        !st.locked[i] || !st.human[i]
                    };
                    if reroll {
                        st.cursor[i] = fastrand::usize(..n);
                    }
                }
            }
            SelectAction::Fight => {
                if st.online.is_some() {
                    for i in 0..st.slots {
                        if st.human[i] {
                            st.locked[i] = true;
                        }
                    }
                } else {
                    // Lock everyone in as they stand and go.
                    for i in 0..st.slots {
                        st.locked[i] = true;
                    }
                    st.launch_at = Some(time.elapsed_secs_f64());
                }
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
        let idx = st.index_of(card.0);
        let here: Vec<usize> = (0..st.slots).filter(|&s| st.visible(s) && st.cursor[s] == idx).collect();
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
    mut arts: Query<(&ChipArt, &mut ImageNode, &mut Visibility)>,
    mut texts: ParamSet<(Query<(&ChipShip, &mut Text)>, Query<(&ChipStatus, &mut Text, &mut TextColor)>)>,
) {
    if !st.is_changed() {
        return;
    }
    for (chip, mut shadow) in &mut chips {
        *shadow = if st.locked[chip.0] && !matches!((st.human[chip.0], st.remote[chip.0]), (false, false)) {
            ui_theme::glow(ui_theme::player_color(chip.0), 12.0)
        } else {
            ui_theme::no_glow()
        };
    }
    for (a, mut img, mut vis) in &mut arts {
        if st.visible(a.0) {
            img.image = assets.load(ship_art_path(st.class_at(a.0)));
            *vis = Visibility::Inherited;
        } else {
            *vis = Visibility::Hidden;
        }
    }
    for (c, mut t) in &mut texts.p0() {
        t.0 = if st.visible(c.0) {
            catalog.name_of(st.class_at(c.0))
        } else if st.locked[c.0] {
            "Ready".into()
        } else {
            "Choosing...".into()
        };
    }
    for (c, mut t, mut color) in &mut texts.p1() {
        let i = c.0;
        let (label, col) = if !st.human[i] && !st.remote[i] {
            ("AI", ui_theme::TEXT_DIM)
        } else if st.locked[i] {
            ("LOCKED IN", ui_theme::player_color(i))
        } else if st.remote[i] {
            ("ONLINE", ui_theme::TEXT_DIM)
        } else {
            ("CHOOSING", ui_theme::TEXT_DIM)
        };
        t.0 = label.into();
        color.0 = col;
    }
}

/// Everyone locked → short countdown → match (local play).
fn launch_countdown(
    mut st: ResMut<SelectState>,
    time: Res<Time<Real>>,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
    mut banner: Query<&mut Text, With<SelectBanner>>,
) {
    if st.online.is_some() {
        return;
    }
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
            config.set_single(i, st.class_at(i));
        }
        info!("ship select: {:?}", (0..st.slots).map(|i| st.class_at(i)).collect::<Vec<_>>());
        next.set(AppState::InMatch);
    }
}

/// Online: send our pick once locked, collect everyone else's over the
/// control channel (resent every frame until every peer reports having
/// all picks), then start the match with identical ships everywhere.
#[allow(clippy::too_many_arguments)]
fn online_select_sync(
    mut commands: Commands,
    mut st: ResMut<SelectState>,
    chan: Option<Res<crate::rollnet::RollChannel>>,
    sync: Option<ResMut<crate::melee::RosterSync>>,
    time: Res<Time<Real>>,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
    mut banner: Query<&mut Text, With<SelectBanner>>,
    mut req: ResMut<crate::netplay::LobbyRequest>,
) {
    let Some(local) = st.online else { return };
    let (Some(chan), Some(mut sync)) = (chan, sync) else {
        return;
    };
    let now = time.elapsed_secs_f64();
    let elapsed = now - st.opened_at.unwrap_or(now);
    // Out of time: lock in whatever is highlighted.
    if !st.locked[local] && elapsed >= ONLINE_PICK_S {
        st.locked[local] = true;
    }
    if st.locked[local] && sync.rosters[local].is_none() {
        let class = st.class_at(local);
        sync.rosters[local] = Some(vec![crate::ship::class_to_index(class)]);
        info!("ship select: locked in {class:?}");
    }
    sync.local = local;
    let submitted = st.locked[local];
    crate::melee::roster_pump(&mut sync, &chan, local, submitted);
    for i in 0..st.slots {
        if st.remote[i] && sync.rosters[i].is_some() && !st.locked[i] {
            st.locked[i] = true;
        }
    }
    let humans = chan.peers.len().min(4);
    let ready = submitted && (0..humans).all(|i| sync.has_all[i]);
    if let Ok(mut t) = banner.single_mut() {
        let msg = if ready {
            "ALL LOCKED IN  -  LAUNCHING".to_string()
        } else if !st.locked[local] {
            format!("ONLINE MATCH  -  {:.0}s TO CHOOSE", (ONLINE_PICK_S - elapsed).max(0.0).ceil())
        } else {
            let waiting: Vec<String> = (0..humans)
                .filter(|i| *i != local && sync.rosters[*i].is_none())
                .map(|i| chan.name_of(chan.peers[i]).to_uppercase())
                .collect();
            if waiting.is_empty() {
                "ALL LOCKED IN".to_string()
            } else {
                format!("ONLINE MATCH  -  WAITING FOR {}", waiting.join(", "))
            }
        };
        if t.0 != msg {
            t.0 = msg;
        }
    }
    if !ready {
        if elapsed > ONLINE_GIVE_UP_S {
            warn!("ship select: other players never finished choosing, leaving");
            req.rejoin = true;
            next.set(AppState::MainMenu);
        }
        return;
    }
    let mut picks = Vec::new();
    for i in 0..st.slots {
        let class = if i < humans {
            sync.rosters[i].as_ref().and_then(|r| r.first()).map(|&c| crate::ship::class_from_index(c))
        } else {
            None
        }
        .unwrap_or_else(|| st.class_at(i));
        config.set_single(i, class);
        picks.push(class);
    }
    config.melee = false;
    sync.linger_until = Some(now + 3.0);
    info!("ship select: {picks:?}");
    commands.remove_resource::<OnlineSelect>();
    next.set(AppState::InMatch);
}

#[cfg(test)]
mod author_tests {
    use super::main_author;

    #[test]
    fn main_author_takes_the_first_name() {
        assert_eq!(main_author("Tau (and Jad)"), "Tau");
        assert_eq!(main_author("GeomanNL-Jad"), "GeomanNL");
        assert_eq!(main_author("Varith, GeomanNL, +see Syreen"), "Varith");
        assert_eq!(main_author("GeomanNL  "), "GeomanNL");
        assert_eq!(main_author("orz Launchpad"), "orz & Launchpad");
        assert_eq!(main_author("Launchpad"), "orz & Launchpad");
        assert_eq!(main_author("Alstar orz Launchpad"), "orz & Launchpad");
        assert_eq!(main_author(""), "");
    }

    /// The real roster: every fan ship's `Coders` line, tallied.
    #[test]
    fn roster_tally() {
        let mut tally = std::collections::BTreeMap::<String, usize>::new();
        for e in std::fs::read_dir("assets/ships").unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "ini") {
                let t = std::fs::read_to_string(&p).unwrap_or_default();
                let coders = t
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once('=')?;
                        (k.trim().eq_ignore_ascii_case("Coders")).then(|| v.split(';').next().unwrap_or("").trim().to_string())
                    })
                    .unwrap_or_default();
                if !coders.is_empty() {
                    *tally.entry(main_author(&coders)).or_default() += 1;
                }
            }
        }
        let big: Vec<_> = tally.iter().filter(|(_, n)| **n >= 3).collect();
        println!("{big:?}");
        assert!(tally.get("Tau").copied().unwrap_or(0) >= 15);
        assert!(tally.get("GeomanNL").copied().unwrap_or(0) >= 20);
    }
}

#[cfg(test)]
mod blurb_tests {
    use super::weapon_blurbs;

    /// Every ship's notes yield a primary and a special line.
    #[test]
    fn every_ship_has_blurbs() {
        for (code, want) in [("kohma", "blades"), ("umgdr", "antimatter"), ("ulzin", "energy bolt"), ("hubde", "Space Distortion")] {
            let t = std::fs::read_to_string(format!("assets/ships/{code}.txt")).unwrap();
            let (w, _) = weapon_blurbs(&t);
            assert!(w.contains(want), "{code}: {w}");
        }
        let mut missing = Vec::new();
        for e in std::fs::read_dir("assets/ships").unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "txt") {
                let t = std::fs::read_to_string(&p).unwrap_or_default();
                let (w, s) = weapon_blurbs(&t);
                if w.is_empty() || s.is_empty() {
                    missing.push(format!("{} weapon={} special={}", p.file_stem().unwrap().to_string_lossy(), !w.is_empty(), !s.is_empty()));
                }
            }
        }
        missing.sort();
        assert!(missing.is_empty(), "ships without a weapon/special blurb:\n{}", missing.join("\n"));
    }
}
