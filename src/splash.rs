//! Title splash, shown while the game loads (`AppState::Loading`).
//!
//! The title fades in over the starfield, an accent line sweeps out
//! under it, and a progress bar tracks the preloaded ship assets. Once
//! everything is in, "PRESS ANY KEY" pulses; any key, click or tap goes
//! to the main menu (or it moves on by itself after a few seconds).
//! Test/automation launches (`join=1`, `detcheck=`) skip it.

use bevy::prelude::*;
use bevy::ui::{ColorStop, Gradient, RadialGradient, RadialGradientShape, UiPosition};

use crate::ui_theme::{self, UiFonts};
use crate::AppState;

pub struct SplashPlugin;

impl Plugin for SplashPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::Loading), spawn_splash)
            .add_systems(OnExit(AppState::Loading), despawn_splash)
            .add_systems(Update, tick_splash.run_if(in_state(AppState::Loading)));
    }
}

/// Inserted once the splash may hand over to the main menu.
#[derive(Resource)]
pub struct SplashDone;

#[derive(Component)]
struct SplashRoot;
#[derive(Component)]
struct SplashTitle;
#[derive(Component)]
struct SplashSub;
#[derive(Component)]
struct SplashLine;
#[derive(Component)]
struct SplashBarFill;
#[derive(Component)]
struct SplashStatus;
#[derive(Component)]
struct SplashPrompt;

/// How long after everything has loaded the splash waits by itself.
const AUTO_ADVANCE_S: f32 = 7.0;

fn spawn_splash(
    mut commands: Commands,
    fonts: Res<UiFonts>,
    windows: Query<&Window>,
    launch: Option<Res<crate::netplay::NetLaunchParams>>,
    det: Option<Res<crate::detcheck::DetCheck>>,
) {
    if launch.is_some_and(|l| l.join) || det.is_some_and(|d| d.active()) {
        commands.insert_resource(SplashDone);
        return;
    }
    let s = ui_theme::ui_scale(&windows);
    commands
        .spawn((
            SplashRoot,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            GlobalZIndex(40),
            BackgroundGradient(vec![Gradient::Radial(RadialGradient::new(
                UiPosition::CENTER,
                RadialGradientShape::FarthestCorner,
                vec![
                    ColorStop::new(Color::srgba(0.05, 0.16, 0.30, 0.55), Val::Percent(0.0)),
                    ColorStop::new(Color::srgba(0.01, 0.03, 0.08, 0.85), Val::Percent(45.0)),
                    ColorStop::new(Color::srgba(0.0, 0.0, 0.02, 0.97), Val::Percent(100.0)),
                ],
            ))]),
        ))
        .with_children(|root| {
            root.spawn((
                SplashTitle,
                Text::new("STARCON"),
                fonts.display(110.0 * s),
                TextColor(ui_theme::TEXT.with_alpha(0.0)),
                TextShadow { offset: Vec2::new(0.0, 4.0 * s), color: Color::srgba(0.0, 0.35, 0.6, 0.0) },
            ));
            root.spawn((
                SplashLine,
                Node {
                    width: Val::Px(0.0),
                    height: Val::Px(2.0),
                    margin: UiRect::vertical(Val::Px(14.0 * s)),
                    ..default()
                },
                BackgroundColor(ui_theme::ACCENT),
                ui_theme::glow(ui_theme::ACCENT, 12.0),
            ));
            root.spawn((
                SplashSub,
                Text::new("M O D E R N   S T A R   C O N T R O L   ·   T I M E W A R P"),
                fonts.display_light(15.0 * s),
                TextColor(ui_theme::TEXT_DIM.with_alpha(0.0)),
            ));

            // Progress bar + status, then the prompt.
            root.spawn(Node {
                margin: UiRect::top(Val::Px(70.0 * s)),
                width: Val::Px(320.0 * s),
                height: Val::Px(3.0),
                ..default()
            })
            .insert(BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.08)))
            .with_children(|bar| {
                bar.spawn((
                    SplashBarFill,
                    Node { width: Val::Percent(0.0), height: Val::Percent(100.0), ..default() },
                    BackgroundColor(ui_theme::ACCENT),
                ));
            });
            root.spawn((
                SplashStatus,
                Text::new("Loading..."),
                fonts.body(15.0 * s),
                TextColor(ui_theme::TEXT_FAINT),
                Node { margin: UiRect::top(Val::Px(10.0 * s)), ..default() },
            ));
            root.spawn((
                SplashPrompt,
                Text::new("PRESS ANY KEY"),
                fonts.display_light(16.0 * s),
                TextColor(ui_theme::AMBER.with_alpha(0.0)),
                Node { margin: UiRect::top(Val::Px(22.0 * s)), ..default() },
            ));
        });
}

fn despawn_splash(mut commands: Commands, q: Query<Entity, With<SplashRoot>>) {
    for e in &q {
        commands.entity(e).try_despawn();
    }
}

fn smooth(t: f32, a: f32, b: f32) -> f32 {
    let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn tick_splash(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut started: Local<Option<f32>>,
    mut loaded_at: Local<Option<f32>>,
    mut queued: Local<bool>,
    windows: Query<&Window>,
    assets: Res<AssetServer>,
    preloaded: Res<crate::ship::PreloadedAssets>,
    catalog: Option<Res<crate::ship::ShipCatalog>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    done: Option<Res<SplashDone>>,
    mut texts: ParamSet<(
        Query<(&mut TextColor, &mut TextShadow), With<SplashTitle>>,
        Query<&mut TextColor, With<SplashSub>>,
        Query<(&mut Text, &mut TextColor), With<SplashStatus>>,
        Query<&mut TextColor, With<SplashPrompt>>,
    )>,
    mut nodes: ParamSet<(Query<&mut Node, With<SplashLine>>, Query<&mut Node, With<SplashBarFill>>)>,
) {
    if done.is_some() {
        return;
    }
    let now = time.elapsed_secs();
    let t = now - *started.get_or_insert(now);
    let s = ui_theme::ui_scale(&windows);

    let a = smooth(t, 0.1, 1.0);
    if let Ok((mut c, mut sh)) = texts.p0().single_mut() {
        c.0 = ui_theme::TEXT.with_alpha(a);
        sh.color = Color::srgba(0.0, 0.35, 0.6, 0.8 * a);
    }
    if let Ok(mut c) = texts.p1().single_mut() {
        c.0 = ui_theme::TEXT_DIM.with_alpha(smooth(t, 0.8, 1.5));
    }
    if let Ok(mut n) = nodes.p0().single_mut() {
        n.width = Val::Px(420.0 * s * smooth(t, 0.5, 1.3));
    }

    // Progress over the preloaded assets (failed loads count as done:
    // a missing optional file must not hang the splash).
    let total = preloaded.handles.len().max(1);
    let ready = preloaded
        .handles
        .iter()
        .filter(|h| {
            matches!(
                assets.load_state(h.id()),
                bevy::asset::LoadState::Loaded | bevy::asset::LoadState::Failed(_)
            )
        })
        .count();
    let frac = ready as f32 / total as f32;
    if let Ok(mut n) = nodes.p1().single_mut() {
        n.width = Val::Percent(100.0 * frac);
    }
    let all_in = catalog.is_some() && (frac >= 0.999 || t > 12.0);
    if all_in && loaded_at.is_none() {
        *loaded_at = Some(now);
    }
    if let Ok((mut txt, mut c)) = texts.p2().single_mut() {
        let msg = if all_in {
            "Ready".to_string()
        } else {
            format!("Loading fleet data  {:>3.0}%", frac * 100.0)
        };
        if txt.0 != msg {
            txt.0 = msg;
        }
        c.0 = ui_theme::TEXT_FAINT.with_alpha(0.65 * smooth(t, 0.6, 1.2));
    }
    if let Ok(mut c) = texts.p3().single_mut() {
        c.0 = if all_in && t > 1.2 {
            let k = 0.5 + 0.5 * (now * 3.0).sin();
            ui_theme::AMBER.with_alpha(0.35 + 0.65 * k)
        } else {
            ui_theme::AMBER.with_alpha(0.0)
        };
    }

    let pressed = keys.get_just_pressed().next().is_some()
        || mouse.get_just_pressed().next().is_some()
        || touches.any_just_pressed();
    // A press during loading is remembered: we go as soon as it's done.
    *queued |= pressed;
    let auto = loaded_at.is_some_and(|l| now - l > AUTO_ADVANCE_S);
    if all_in && t > 1.0 && (*queued || auto) {
        commands.insert_resource(SplashDone);
    }
}
