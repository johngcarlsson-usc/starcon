//! Title screen + match-setup buttons.
//!
//! Drawn while `AppState == MainMenu`. The user picks a match mode
//! (Local 2-4 hotseat, Solo vs 1 or 3 AI, Online) and optionally
//! flips control prefs (steering scheme, AI difficulty) without
//! having to dig into the in-match Settings panel first.
//!
//! Everything is plain Bevy UI — no shaders, no extra crates. Despawned
//! on OnExit(MainMenu).

use bevy::prelude::*;

use crate::ai::AiDifficulty;
use crate::ship::{
    AngularControl, AngularControlOverride, MatchConfig, ShipClass, SlotConfig,
};
use crate::ui_theme::{self, GlowButton, UiFonts};
use crate::AppState;
use bevy::ui::{BoxShadow, ColorStop, Gradient, RadialGradient, RadialGradientShape, ShadowStyle, UiPosition};

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::MainMenu), spawn_menu)
            .add_systems(OnExit(AppState::MainMenu), despawn_menu)
            .add_systems(
                Update,
                (handle_menu_buttons, update_menu_setting_labels, update_menu_help)
                    .run_if(in_state(AppState::MainMenu)),
            );
    }
}

/// Marker on the root menu node so OnExit can despawn the whole
/// UI tree with a single recursive call.
#[derive(Component)]
struct MenuRoot;

/// Per-button discriminator. The interaction handler reads this
/// to decide what to do on press.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum MenuAction {
    LocalTwo,
    LocalThree,
    LocalFour,
    /// Local fleet-melee: build two teams, then fight them ship-by-ship.
    MeleeLocal,
    /// Local co-op boss: players team up against the capital ship.
    BossLocal,
    /// Boss test: a single INVINCIBLE Chmmr (can't die / infinite battery)
    /// for verifying the fight is winnable.
    BossTest,
    /// Co-op heist: raid the Starbase Vault (2 local players).
    HeistLocal,
    /// Heist, one player.
    HeistSolo,
    SoloVsOneAi,
    /// Fleet melee: your fleet vs a random AI fleet.
    MeleeVsAi,
    /// Endless duels: step through every ship in roster order against
    /// random AI opponents (`tour`).
    ShipTour,
    SoloVsThreeAi,
    /// Open battle: fight at once, friends drop in by link.
    OpenBattle,
    Online,
    /// Online fleet melee: connect, then build teams and exchange them.
    MeleeOnline,
    /// Online co-op heist (rollback, humans only).
    HeistOnline,
    /// Cycle the global Classic/Inertial/Default steering override.
    CycleSteering,
    /// Cycle Easy/Medium/Hard/Trained AI difficulty.
    CycleDifficulty,
    /// Show/hide the on-screen touch controls (virtual stick + buttons)
    /// from the menu, so a mobile player can turn them on *before* the
    /// match starts instead of fumbling for the in-game `+` knob.
    ToggleControls,
    /// Open the key-rebinding panel (`keyconfig`).
    OpenKeys,
    /// Ship art: HD renders or the classic sprites (`hdart`).
    ToggleArt,
    /// Arena layout: classic (roomier) or canonical TW-Light.
    ToggleArena,
}

/// Marks a label whose text mirrors the live value of a setting,
/// updated each frame by `update_menu_setting_labels`.
#[derive(Component, Clone, Copy)]
struct SettingButtonLabel(MenuAction);

/// The line under the settings chips that explains the hovered (or last
/// tapped) setting's current value.
#[derive(Component)]
struct MenuHelpText;

const MENU_HELP_IDLE: &str = "Hover over (or tap) a setting to see what it does.";

fn spawn_menu(mut commands: Commands, windows: Query<&Window>, fonts: Res<UiFonts>) {
    let portrait = ui_theme::is_portrait(&windows);
    let s = if portrait {
        windows.single().map(|w| (w.width() / 400.0).min(w.height() / 760.0)).unwrap_or(1.0).clamp(0.68, 1.0)
    } else {
        ui_theme::ui_scale(&windows).min(1.0)
    };
    commands
        .spawn((
            MenuRoot,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(0.0),
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                // Start-aligned + auto margins on the content below: centred
                // when it fits, scrollable from the top when it doesn't.
                justify_content: JustifyContent::FlexStart,
                align_items: AlignItems::Center,
                padding: UiRect::all(Val::Px(12.0 * s)),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            crate::ship_select::ScrollGrid,
            ScrollPosition::default(),
            BackgroundGradient(vec![Gradient::Radial(RadialGradient::new(
                UiPosition::TOP,
                RadialGradientShape::FarthestCorner,
                vec![
                    ColorStop::new(Color::srgba(0.06, 0.18, 0.34, 0.60), Val::Percent(0.0)),
                    ColorStop::new(Color::srgba(0.01, 0.02, 0.06, 0.88), Val::Percent(55.0)),
                    ColorStop::new(Color::srgba(0.0, 0.0, 0.02, 0.95), Val::Percent(100.0)),
                ],
            ))]),
        ))
        .with_children(|outer| {
            outer.spawn(Node {
                margin: UiRect::vertical(Val::Auto),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(10.0 * s),
                max_width: Val::Percent(100.0),
                ..default()
            })
            .with_children(|root| {
            root.spawn((
                Text::new("STARCON"),
                fonts.display(if portrait { 48.0 } else { 68.0 } * s),
                TextColor(ui_theme::TEXT),
                TextShadow { offset: Vec2::new(0.0, 3.0 * s), color: Color::srgba(0.0, 0.35, 0.6, 0.8) },
            ));
            root.spawn((
                Text::new("A   F A N - M A D E   S P A C E   M E L E E"),
                fonts.display_light(12.0 * s),
                TextColor(ui_theme::TEXT_DIM),
                Node { margin: UiRect::bottom(Val::Px(16.0 * s)), ..default() },
            ));

            // Three mode cards.
            root.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::FlexStart,
                column_gap: Val::Px(16.0 * s),
                row_gap: Val::Px(16.0 * s),
                max_width: Val::Percent(100.0),
                ..default()
            })
            .with_children(|cards| {
                let c = !portrait;
                mode_card(cards, &fonts, "LOCAL", ui_theme::ACCENT, s, c, &[
                    (MenuAction::LocalTwo, "Versus", "Two players, one keyboard"),
                    (MenuAction::LocalThree, "Hotseat  3P", "Three-way free-for-all"),
                    (MenuAction::LocalFour, "Hotseat  4P", "Four-way free-for-all"),
                    (MenuAction::MeleeLocal, "Fleet Melee", "Build fleets, fight ship by ship"),
                    (MenuAction::BossLocal, "Boss Co-op", "Team up against the capital ship"),
                    (MenuAction::HeistLocal, "Heist Co-op", "Raid the Starbase Vault together"),
                ]);
                mode_card(cards, &fonts, "VERSUS AI", ui_theme::AMBER, s, c, &[
                    (MenuAction::SoloVsOneAi, "Duel", "You against one AI captain"),
                    (MenuAction::MeleeVsAi, "Fleet Melee", "Your fleet vs an AI fleet of equal points"),
                    (MenuAction::ShipTour, "Ship Tour", "Every ship in order, endless duels vs random AI"),
                    (MenuAction::SoloVsThreeAi, "Free-for-all", "You against three AI captains"),
                    (MenuAction::BossTest, "Boss Test", "Invincible Chmmr vs the boss"),
                    (MenuAction::HeistSolo, "Heist Solo", "Sneak into the Starbase Vault alone"),
                ]);
                mode_card(cards, &fonts, "ONLINE", ui_theme::player_color(2), s, c, &[
                    (MenuAction::OpenBattle, "Open Battle", "Start now, send a link, friends drop in"),
                    (MenuAction::Online, "Quick Match", "2-4 players, rollback netcode"),
                    (MenuAction::MeleeOnline, "Fleet Melee", "Build your fleet, fight online"),
                    (MenuAction::HeistOnline, "Heist Co-op", "Team up online against the station"),
                ]);
            });

            // Settings chips.
            root.spawn(Node {
                margin: UiRect::top(Val::Px(14.0 * s)),
                column_gap: Val::Px(8.0 * s),
                row_gap: Val::Px(8.0 * s),
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                justify_content: JustifyContent::Center,
                max_width: Val::Percent(96.0),
                ..default()
            })
            .with_children(|row| {
                spawn_setting_button(row, &fonts, MenuAction::CycleSteering, s);
                spawn_setting_button(row, &fonts, MenuAction::CycleDifficulty, s);
                spawn_setting_button(row, &fonts, MenuAction::ToggleArt, s);
                spawn_setting_button(row, &fonts, MenuAction::ToggleArena, s);
                spawn_setting_button(row, &fonts, MenuAction::ToggleControls, s);
                spawn_setting_button(row, &fonts, MenuAction::OpenKeys, s);
            });
            root.spawn((
                Text::new(MENU_HELP_IDLE),
                MenuHelpText,
                fonts.body(14.0 * s),
                TextColor(ui_theme::TEXT_DIM),
                TextLayout::new_with_justify(Justify::Center),
                Node {
                    margin: UiRect::top(Val::Px(8.0 * s)),
                    max_width: Val::Px(620.0 * s),
                    min_height: Val::Px(36.0 * s),
                    ..default()
                },
            ));
            });
        });
}

/// A titled card holding a column of mode buttons.
fn mode_card(
    parent: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    title: &str,
    accent: Color,
    s: f32,
    captions: bool,
    items: &[(MenuAction, &str, &str)],
) {
    parent
        .spawn((
            Node {
                width: if captions { Val::Px(290.0 * s) } else { Val::Px(300.0 * s) },
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0 * s),
                padding: UiRect::all(Val::Px(14.0 * s)),
                border: UiRect::top(Val::Px(3.0)),
                border_radius: BorderRadius::all(Val::Px(10.0 * s)),
                ..default()
            },
            BackgroundColor(ui_theme::PANEL),
            BorderColor::all(accent),
            BoxShadow(vec![ShadowStyle {
                color: Color::srgba(0.0, 0.0, 0.0, 0.5),
                x_offset: Val::Px(0.0),
                y_offset: Val::Px(6.0),
                spread_radius: Val::Px(0.0),
                blur_radius: Val::Px(18.0),
            }]),
        ))
        .with_children(|card| {
            card.spawn((
                Text::new(title.to_string()),
                fonts.display_light(13.0 * s),
                TextColor(accent),
                Node { margin: UiRect::bottom(Val::Px(4.0 * s)), ..default() },
            ));
            for (action, label, caption) in items {
                spawn_button(card, fonts, *action, label, if captions { caption } else { "" }, accent, s);
            }
        });
}

fn spawn_button(
    parent: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    action: MenuAction,
    label: &str,
    caption: &str,
    accent: Color,
    s: f32,
) {
    parent
        .spawn((
            ui_theme::glow_button_bundle(
                GlowButton::new(accent),
                Node {
                    width: Val::Percent(100.0),
                    min_height: Val::Px(if caption.is_empty() { 42.0 } else { 50.0 } * s),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::Center,
                    padding: UiRect::axes(Val::Px(12.0 * s), Val::Px(5.0 * s)),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(7.0 * s)),
                    ..default()
                },
            ),
            action,
        ))
        .with_children(|btn| {
            btn.spawn((Text::new(label.to_string()), fonts.bold(20.0 * s), TextColor(ui_theme::TEXT)));
            if !caption.is_empty() {
                btn.spawn((Text::new(caption.to_string()), fonts.body(13.0 * s), TextColor(ui_theme::TEXT_DIM)));
            }
        });
}

/// Compact cycle-chip for a setting, with a label that auto-updates from
/// `update_menu_setting_labels`.
fn spawn_setting_button(parent: &mut ChildSpawnerCommands, fonts: &UiFonts, action: MenuAction, s: f32) {
    parent
        .spawn((
            ui_theme::glow_button_bundle(
                GlowButton::new(ui_theme::TEXT_DIM),
                Node {
                    height: Val::Px(36.0 * s),
                    padding: UiRect::horizontal(Val::Px(16.0 * s)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(18.0 * s)),
                    ..default()
                },
            ),
            action,
        ))
        .with_children(|btn| {
            btn.spawn((Text::new(""), SettingButtonLabel(action), fonts.bold(15.0 * s), TextColor(ui_theme::TEXT)));
        });
}

fn despawn_menu(mut commands: Commands, q: Query<Entity, With<MenuRoot>>) {
    for e in &q {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }
}

fn handle_menu_buttons(
    mut commands: Commands,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
    mut lobby_req: ResMut<crate::netplay::LobbyRequest>,
    mut angular: ResMut<AngularControlOverride>,
    mut difficulty: ResMut<AiDifficulty>,
    mut policy_bank: ResMut<crate::ai_policy::PolicyBank>,
    mut touch_visible: ResMut<crate::mobile_controls::TouchButtonsVisible>,
    mut key_config_open: ResMut<crate::keyconfig::KeyConfigOpen>,
    mut team_builder: ResMut<crate::melee::TeamBuilder>,
    mut art: ResMut<crate::hdart::ShipArt>,
    mut arena: ResMut<crate::physics::ArenaSetting>,
    mut tour: ResMut<crate::tour::ShipTour>,
    interactions: Query<(&Interaction, &MenuAction), Changed<Interaction>>,
) {
    for (interaction, action) in &interactions {
        if !matches!(interaction, Interaction::Pressed) {
            continue;
        }
        // Starting any LOCAL match clears stale netplay identity. After a
        // netplay session `NetRole`/`LocalHandle` persist (e.g. Guest in
        // slot 1); without this reset `apply_player_input`'s guest gate
        // would skip the solo player's own ship — controls would appear
        // dead. The lobby's Online flow sets these itself, so only reset
        // for the local-match actions.
        if matches!(
            action,
            MenuAction::LocalTwo
                | MenuAction::LocalThree
                | MenuAction::LocalFour
                | MenuAction::SoloVsOneAi
                | MenuAction::MeleeVsAi
                | MenuAction::ShipTour
                | MenuAction::SoloVsThreeAi
                | MenuAction::HeistLocal
                | MenuAction::HeistSolo
        ) {
            commands.insert_resource(crate::netcode::NetRole::Solo);
            commands.insert_resource(crate::netcode::LocalHandle(0));
            commands.remove_resource::<crate::netcode::NetSocket>();
            commands.remove_resource::<crate::rollnet::OnlineMatch>();
        }
        // Only the heist actions turn the heist on; every other mode
        // starts from a non-heist config.
        config.heist = false;
        match action {
            MenuAction::LocalTwo => {
                *config = MatchConfig::local_two(ShipClass::Earcr, ShipClass::Spael);
                next.set(AppState::ShipSelect);
            }
            MenuAction::LocalThree => {
                config.slots = vec![
                    SlotConfig::human(ShipClass::Earcr),
                    SlotConfig::human(ShipClass::Spael),
                    SlotConfig::human(ShipClass::Yehte),
                ];
                config.melee = false;
                config.boss = false;
                next.set(AppState::ShipSelect);
            }
            MenuAction::LocalFour => {
                config.slots = vec![
                    SlotConfig::human(ShipClass::Earcr),
                    SlotConfig::human(ShipClass::Spael),
                    SlotConfig::human(ShipClass::Yehte),
                    SlotConfig::human(ShipClass::Chmav),
                ];
                config.melee = false;
                config.boss = false;
                next.set(AppState::ShipSelect);
            }
            MenuAction::MeleeVsAi => {
                team_builder.begin(1, false);
                team_builder.vs_ai = true;
                next.set(AppState::TeamSelect);
            }
            MenuAction::MeleeLocal => {
                // Build two local fleets, then play them as a melee.
                team_builder.begin(2, false);
                next.set(AppState::TeamSelect);
            }
            MenuAction::BossLocal => {
                // Co-op vs the capital ship. Two local humans for now
                // (couch co-op) — an agile striker + a bulwark; 3-player
                // + fleets land in a later slice.
                config.slots = vec![
                    SlotConfig::human(ShipClass::Arisk),
                    SlotConfig::human(ShipClass::Earcr),
                ];
                config.melee = false;
                config.boss = true;
                config.invuln = false;
                next.set(AppState::ShipSelect);
            }
            MenuAction::BossTest => {
                // Solo INVINCIBLE Chmmr vs the capital ship — for verifying
                // the fight is winnable (shoot the turrets, work the core's
                // strike windows) without dying.
                config.slots = vec![SlotConfig::human(ShipClass::Chmav)];
                config.melee = false;
                config.boss = true;
                config.invuln = true;
                next.set(AppState::InMatch);
            }
            MenuAction::HeistLocal | MenuAction::HeistSolo => {
                // Any ships: picking the right crew for the job is the
                // strategy layer (docs/coop-missions.md).
                config.slots = if *action == MenuAction::HeistSolo {
                    vec![SlotConfig::human(ShipClass::Arisk)]
                } else {
                    vec![SlotConfig::human(ShipClass::Arisk), SlotConfig::human(ShipClass::Earcr)]
                };
                config.melee = false;
                config.boss = false;
                config.invuln = false;
                config.heist = true;
                next.set(AppState::ShipSelect);
            }
            MenuAction::SoloVsOneAi => {
                // Straight 1v1 — player vs a single AI opponent.
                // Default opponent is the Spathi for the classic
                // "fast and slippery" tutorial fight; the user can
                // cycle it with F1..F10 on the main menu.
                config.slots = vec![
                    SlotConfig::human(ShipClass::Earcr),
                    SlotConfig::ai(ShipClass::Spael),
                ];
                config.melee = false;
                config.boss = false;
                next.set(AppState::ShipSelect);
            }
            MenuAction::ShipTour => {
                // Pick your starting ship; the AI gets a random one, and
                // every duel after moves you on to the next ship.
                config.slots = vec![
                    SlotConfig::human(ShipClass::Earcr),
                    SlotConfig::ai(ShipClass::Spael),
                ];
                config.melee = false;
                config.boss = false;
                config.invuln = false;
                config.heist = false;
                tour.active = true;
                next.set(AppState::ShipSelect);
            }
            MenuAction::SoloVsThreeAi => {
                config.slots = vec![
                    SlotConfig::human(ShipClass::Earcr),
                    SlotConfig::ai(ShipClass::Druma),
                    SlotConfig::ai(ShipClass::Pkufu),
                    SlotConfig::ai(ShipClass::Kohma),
                ];
                config.melee = false;
                config.boss = false;
                next.set(AppState::ShipSelect);
            }
            MenuAction::OpenBattle => {
                lobby_req.requested = true;
                lobby_req.battle = Some(crate::netlobby::new_code(5));
                next.set(AppState::LobbyOnline);
            }
            MenuAction::Online => {
                lobby_req.requested = true;
                lobby_req.melee = false;
                lobby_req.heist = false;
                next.set(AppState::LobbyOnline);
            }
            MenuAction::MeleeOnline => {
                lobby_req.requested = true;
                lobby_req.melee = true;
                lobby_req.heist = false;
                next.set(AppState::LobbyOnline);
            }
            MenuAction::HeistOnline => {
                lobby_req.requested = true;
                lobby_req.melee = false;
                lobby_req.heist = true;
                next.set(AppState::LobbyOnline);
            }
            MenuAction::CycleSteering => {
                angular.0 = match angular.0 {
                    None => Some(AngularControl::Classic),
                    Some(AngularControl::Classic) => Some(AngularControl::Inertial),
                    Some(AngularControl::Inertial) => None,
                };
            }
            MenuAction::CycleDifficulty => {
                policy_bank.cycle_difficulty(&mut difficulty);
            }
            MenuAction::ToggleControls => {
                touch_visible.0 = !touch_visible.0;
            }
            MenuAction::OpenKeys => {
                key_config_open.0 = true;
            }
            MenuAction::ToggleArt => {
                art.hd = !art.hd;
            }
            MenuAction::ToggleArena => {
                arena.canon = !arena.canon;
            }
        }
    }
}

/// Refresh each cycle-button's label so it reflects the live resource
/// value (e.g. "Steering: Inertial", "AI: Hard"). Runs every frame
/// while the menu is up; cheap (at most two writes per tick).
fn update_menu_setting_labels(
    angular: Res<AngularControlOverride>,
    difficulty: Res<AiDifficulty>,
    policy_bank: Res<crate::ai_policy::PolicyBank>,
    touch_visible: Res<crate::mobile_controls::TouchButtonsVisible>,
    art: Res<crate::hdart::ShipArt>,
    arena: Res<crate::physics::ArenaSetting>,
    mut labels: Query<(&SettingButtonLabel, &mut Text)>,
) {
    for (label, mut text) in &mut labels {
        let s = match label.0 {
            MenuAction::CycleSteering => {
                format!("Steering: {}", crate::setting_help::steering_name(angular.0))
            }
            MenuAction::CycleDifficulty => {
                let v = policy_bank.difficulty_label(*difficulty);
                format!("AI: {v}")
            }
            MenuAction::ToggleControls => {
                format!("Touch controls: {}", if touch_visible.0 { "On" } else { "Off" })
            }
            MenuAction::OpenKeys => "Key bindings".to_string(),
            MenuAction::ToggleArt => format!("Ship art: {}", if art.hd { "HD" } else { "Classic" }),
            MenuAction::ToggleArena => {
                format!("Arena: {}", if arena.canon { "Original" } else { "Large" })
            }
            _ => continue,
        };
        if text.0 != s {
            *text = Text::new(s);
        }
    }
}

/// Explain the hovered (or last tapped) settings chip under the chip row.
fn update_menu_help(
    angular: Res<AngularControlOverride>,
    difficulty: Res<AiDifficulty>,
    touch_visible: Res<crate::mobile_controls::TouchButtonsVisible>,
    art: Res<crate::hdart::ShipArt>,
    arena: Res<crate::physics::ArenaSetting>,
    chips: Query<(&Interaction, &MenuAction)>,
    mut last: Local<Option<MenuAction>>,
    mut help: Query<&mut Text, With<MenuHelpText>>,
) {
    use crate::setting_help as h;
    let is_setting = |a: &MenuAction| {
        matches!(
            a,
            MenuAction::CycleSteering
                | MenuAction::CycleDifficulty
                | MenuAction::ToggleControls
                | MenuAction::OpenKeys
                | MenuAction::ToggleArt
                | MenuAction::ToggleArena
        )
    };
    if let Some((_, a)) = chips
        .iter()
        .find(|(i, a)| !matches!(i, Interaction::None) && is_setting(a))
    {
        *last = Some(*a);
    }
    let s = match *last {
        Some(MenuAction::CycleSteering) => h::steering_help(angular.0),
        Some(MenuAction::CycleDifficulty) => h::difficulty_help(*difficulty),
        Some(MenuAction::ToggleControls) => h::touch_controls_help(touch_visible.0),
        Some(MenuAction::OpenKeys) => h::KEY_BINDINGS_HELP,
        Some(MenuAction::ToggleArt) => h::ship_art_help(art.hd),
        Some(MenuAction::ToggleArena) => h::arena_help(arena.canon),
        _ => MENU_HELP_IDLE,
    };
    for mut t in &mut help {
        if t.0 != s {
            t.0 = s.to_string();
        }
    }
}
