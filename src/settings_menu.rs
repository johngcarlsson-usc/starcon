//! In-match settings overlay. A small always-visible "Set" gear in the
//! top-left toggles a panel of toggles that until now were only reachable
//! by keyboard (handy on touch devices, where there's no keyboard):
//!
//!   - Steering : per-class default / Classic / Inertial
//!     (mirrors the `M` key — `AngularControlOverride`)
//!   - Colliders: debug collider overlay on/off (mirrors `F3`)
//!   - Camera   : auto-follow / manual (mirrors `C`)
//!
//! Spawned on entering a match and torn down on exit. Pure UI — clicking
//! a row mutates the relevant resource; the keyboard shortcuts keep
//! working in parallel and this panel reflects whatever they set.

use bevy::prelude::*;

use crate::collider::DebugCollider;
use crate::ship::{AngularControl, AngularControlOverride};
use crate::starfield::CameraFollowMode;
use crate::AppState;

#[derive(Resource, Default)]
pub(crate) struct SettingsMenuOpen(pub(crate) bool);

#[derive(Component)]
struct SettingsUiRoot;

#[derive(Component)]
pub(crate) struct SettingsPanel;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum SettingButton {
    /// The gear — opens/closes the panel.
    Toggle,
    Steering,
    Colliders,
    Camera,
    /// Mobile "tilt + absolute aim" control scheme.
    TiltAim,
    AimHelp,
    /// AI difficulty: Easy / Medium / Hard / Trained. Affects every AI-controlled
    /// ship in the current match (and the next one).
    Difficulty,
    /// Leave the match and return to the main menu (online: the other
    /// players see us disconnect).
    Quit,
}

/// Marks a text node whose contents reflect the live value of a setting.
#[derive(Component, Clone, Copy)]
struct SettingValueText(SettingButton);

/// Explains the hovered (or last tapped) row, at the bottom of the panel.
#[derive(Component)]
struct SettingsHelpText;

const PANEL_HELP_IDLE: &str = "Hover over (or tap) a setting to see what it does. Esc opens / closes this menu.";

pub struct SettingsMenuPlugin;

impl Plugin for SettingsMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SettingsMenuOpen>()
            .add_systems(OnEnter(AppState::InMatch), spawn_settings_ui)
            .add_systems(OnExit(AppState::InMatch), despawn_settings_ui)
            .add_systems(
                Update,
                (
                    escape_toggles_panel,
                    handle_settings_buttons,
                    apply_panel_visibility,
                    update_setting_labels,
                    update_settings_help,
                )
                    .run_if(in_state(AppState::InMatch)),
            );
    }
}

const PANEL_BG: Color = Color::srgba(0.05, 0.07, 0.12, 0.92);
const ROW_BG: Color = Color::srgba(0.15, 0.25, 0.45, 0.85);
const BORDER: Color = Color::srgba(0.55, 0.75, 1.0, 0.80);
const QUIT_BG: Color = Color::srgba(0.55, 0.12, 0.12, 0.90);

/// Escape opens/closes the panel (which holds "Quit to menu"), so there's
/// always an obvious way out of a match without a stray keypress ending it.
fn escape_toggles_panel(keys: Res<ButtonInput<KeyCode>>, mut open: ResMut<SettingsMenuOpen>) {
    if keys.just_pressed(KeyCode::Escape) {
        open.0 = !open.0;
    }
}

fn spawn_settings_ui(mut commands: Commands, mut open: ResMut<SettingsMenuOpen>) {
    // Always start closed so a match doesn't open behind the panel.
    open.0 = false;

    commands
        .spawn((SettingsUiRoot, Node::default()))
        .with_children(|root| {
            // Gear toggle — small, top-left, just right of the touch
            // "+" knob so they don't collide.
            root.spawn((
                Button,
                SettingButton::Toggle,
                Node {
                    position_type: PositionType::Absolute,
                    top: Val::Px(16.0),
                    left: Val::Px(54.0),
                    width: Val::Px(40.0),
                    height: Val::Px(30.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.4, 0.4, 0.4, 0.30)),
                BorderColor::all(BORDER),
            ))
            .with_children(|b| {
                b.spawn((
                    Text::new("Set"),
                    TextFont::from_font_size(15.0),
                    TextColor(Color::srgba(1.0, 1.0, 1.0, 0.95)),
                ));
            });

            // The panel itself (hidden until the gear is tapped).
            root.spawn((
                SettingsPanel,
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    top: Val::Px(54.0),
                    left: Val::Px(16.0),
                    flex_direction: FlexDirection::Column,
                    // Tight on a phone held sideways, so Quit stays on screen.
                    row_gap: Val::VMin(1.1),
                    padding: UiRect::all(Val::Px(12.0)),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    ..default()
                },
                BackgroundColor(PANEL_BG),
                BorderColor::all(BORDER),
            ))
            .with_children(|panel| {
                panel.spawn((
                    Text::new("Settings"),
                    TextFont::from_font_size(18.0),
                    TextColor(Color::srgba(0.8, 0.9, 1.0, 0.95)),
                ));
                spawn_row(panel, SettingButton::Steering);
                spawn_row(panel, SettingButton::Colliders);
                spawn_row(panel, SettingButton::Camera);
                spawn_row(panel, SettingButton::TiltAim);
                spawn_row(panel, SettingButton::AimHelp);
                spawn_row(panel, SettingButton::Difficulty);
                spawn_row(panel, SettingButton::Quit);
                panel.spawn((
                    Text::new(PANEL_HELP_IDLE),
                    SettingsHelpText,
                    TextFont::from_font_size(13.0),
                    TextColor(Color::srgba(0.75, 0.85, 0.95, 0.9)),
                    Node {
                        width: Val::Px(260.0),
                        min_height: Val::Px(52.0),
                        ..default()
                    },
                ));
            });
        });
}

fn spawn_row(parent: &mut ChildSpawnerCommands, kind: SettingButton) {
    parent
        .spawn((
            Button,
            kind,
            Node {
                width: Val::Px(260.0),
                height: Val::Px(40.0),
                max_height: Val::Vh(9.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(if kind == SettingButton::Quit { QUIT_BG } else { ROW_BG }),
            BorderColor::all(BORDER),
        ))
        .with_children(|b| {
            b.spawn((
                Text::new(""),
                SettingValueText(kind),
                TextFont::from_font_size(17.0),
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.95)),
            ));
        });
}

fn despawn_settings_ui(mut commands: Commands, q: Query<Entity, With<SettingsUiRoot>>) {
    for e in &q {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.try_despawn();
        }
    }
}

fn handle_settings_buttons(
    interactions: Query<(&Interaction, &SettingButton), Changed<Interaction>>,
    mut open: ResMut<SettingsMenuOpen>,
    mut angular: ResMut<AngularControlOverride>,
    online: Option<Res<crate::rollnet::OnlineMatch>>,
    mut debug_collider: ResMut<DebugCollider>,
    mut camera_mode: ResMut<CameraFollowMode>,
    mut zoom: ResMut<crate::starfield::ZoomState>,
    mut scheme: ResMut<crate::mobile_controls::MobileScheme>,
    mut aim_help: ResMut<crate::mobile_controls::AimHelp>,
    mut difficulty: ResMut<crate::ai::AiDifficulty>,
    mut policy_bank: ResMut<crate::ai_policy::PolicyBank>,
    mut next: ResMut<NextState<AppState>>,
) {
    for (interaction, button) in &interactions {
        if !matches!(interaction, Interaction::Pressed) {
            continue;
        }
        match button {
            SettingButton::Toggle => open.0 = !open.0,
            SettingButton::Quit => {
                info!("settings: quit to menu");
                open.0 = false;
                next.set(AppState::MainMenu);
            }
            SettingButton::TiltAim => {
                *scheme = scheme.next();
            }
            SettingButton::AimHelp => aim_help.0 = !aim_help.0,
            // Online the host's steering applies to everyone.
            SettingButton::Steering if online.is_some() => {}
            SettingButton::Steering => {
                angular.0 = match angular.0 {
                    None => Some(AngularControl::Classic),
                    Some(AngularControl::Classic) => Some(AngularControl::Inertial),
                    Some(AngularControl::Inertial) => None,
                };
            }
            SettingButton::Colliders => debug_collider.0 = !debug_collider.0,
            SettingButton::Difficulty => {
                policy_bank.cycle_difficulty(&mut difficulty);
            }
            SettingButton::Camera => {
                // Mirror the `C` key exactly: switching to Manual must
                // also pin the auto-revert timer to infinity, otherwise
                // the follow system reverts to Auto on the next frame.
                *camera_mode = match *camera_mode {
                    CameraFollowMode::Auto => {
                        zoom.manual_revert_at = f32::INFINITY;
                        CameraFollowMode::Manual
                    }
                    CameraFollowMode::Manual => {
                        zoom.manual_revert_at = 0.0;
                        CameraFollowMode::Auto
                    }
                };
            }
        }
    }
}

fn apply_panel_visibility(
    open: Res<SettingsMenuOpen>,
    mut panels: Query<&mut Visibility, With<SettingsPanel>>,
) {
    if !open.is_changed() {
        return;
    }
    let target = if open.0 {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for mut v in &mut panels {
        *v = target;
    }
}

fn update_setting_labels(
    angular: Res<AngularControlOverride>,
    debug_collider: Res<DebugCollider>,
    camera_mode: Res<CameraFollowMode>,
    scheme: Res<crate::mobile_controls::MobileScheme>,
    difficulty: Res<crate::ai::AiDifficulty>,
    policy_bank: Res<crate::ai_policy::PolicyBank>,
    online: Option<Res<crate::rollnet::OnlineMatch>>,
    aim_help: Res<crate::mobile_controls::AimHelp>,
    mut labels: Query<(&SettingValueText, &mut Text)>,
) {
    for (label, mut text) in &mut labels {
        let s = match label.0 {
            SettingButton::Steering => {
                format!("Steering: {}", crate::setting_help::steering_name(angular.0))
            }
            SettingButton::Colliders => {
                format!("Colliders: {}", if debug_collider.0 { "On" } else { "Off" })
            }
            SettingButton::Camera => {
                let v = match *camera_mode {
                    CameraFollowMode::Auto => "Auto",
                    CameraFollowMode::Manual => "Manual",
                };
                format!("Camera: {v}")
            }
            SettingButton::TiltAim => {
                format!("Touch steering: {}", crate::setting_help::steer_mode_name(*scheme))
            }
            SettingButton::AimHelp => {
                format!("Aim help (touch): {}", if aim_help.0 { "On" } else { "Off" })
            }
            SettingButton::Difficulty => {
                let v = policy_bank.difficulty_label(*difficulty);
                format!("AI: {v}")
            }
            SettingButton::Quit => {
                if online.is_some() { "Leave match".to_string() } else { "Quit to menu".to_string() }
            }
            SettingButton::Toggle => continue,
        };
        *text = Text::new(s);
    }
}

fn update_settings_help(
    angular: Res<AngularControlOverride>,
    debug_collider: Res<DebugCollider>,
    camera_mode: Res<CameraFollowMode>,
    scheme: Res<crate::mobile_controls::MobileScheme>,
    difficulty: Res<crate::ai::AiDifficulty>,
    online: Option<Res<crate::rollnet::OnlineMatch>>,
    aim_help: Res<crate::mobile_controls::AimHelp>,
    rows: Query<(&Interaction, &SettingButton)>,
    mut last: Local<Option<SettingButton>>,
    mut help: Query<&mut Text, With<SettingsHelpText>>,
) {
    use crate::setting_help as h;
    if let Some((_, b)) = rows
        .iter()
        .find(|(i, b)| !matches!(i, Interaction::None) && **b != SettingButton::Toggle)
    {
        *last = Some(*b);
    }
    let s = match *last {
        Some(SettingButton::Steering) => h::steering_help(angular.0),
        Some(SettingButton::Colliders) => h::colliders_help(debug_collider.0),
        Some(SettingButton::Camera) => h::camera_help(*camera_mode),
        Some(SettingButton::TiltAim) => h::steer_mode_help(*scheme),
        Some(SettingButton::AimHelp) => h::aim_help_help(aim_help.0),
        Some(SettingButton::Difficulty) => h::difficulty_help(*difficulty),
        Some(SettingButton::Quit) => h::quit_help(online.is_some()),
        _ => PANEL_HELP_IDLE,
    };
    for mut t in &mut help {
        if t.0 != s {
            t.0 = s.to_string();
        }
    }
}
