mod ability;
mod ai;
mod ai_obs;
mod ai_policy;
mod ai_profile;
mod asset_retry;
mod alary_fx;
mod audio;
mod collider;
mod detcheck;
mod rollback;
mod rollnet;
mod hdart;
mod heist;
mod hud;
mod hypermeter;
mod lobby;
mod netcode;
mod indicator;
mod input;
mod iontrail;
mod keyconfig;
mod melee;
mod mmrxf_mega;
mod tour;
mod menu;
mod minimap;
mod netlobby;
mod netplay;
mod powerhud;
mod physics;
mod rng;
mod rogsq;
mod settings_menu;
mod setting_help;
mod sc3;
mod twl;
mod ship;
mod splitscreen;
mod mobile_controls;
mod starfield;
mod timeflow;
mod ui_theme;
mod splash;
mod ship_select;
mod ultimate;
mod vfx;
mod fxlab;
mod bladefx;
mod wakefx;
#[cfg(all(feature = "train", not(target_arch = "wasm32")))]
mod train_env;

use bevy::prelude::*;

#[derive(States, Clone, Copy, Eq, PartialEq, Hash, Debug, Default)]
pub enum AppState {
    #[default]
    Loading,
    /// Title screen + match-setup buttons (Local 2P / Local 4P /
    /// Online). Pick one to populate `MatchConfig` and transition
    /// into either `LobbyOnline` (matchmaking) or `InMatch` (local).
    MainMenu,
    /// Fleet/team builder: each player assembles a melee team before
    /// the match. Local melee builds all teams in sequence; online
    /// melee builds the local team and exchanges rosters.
    TeamSelect,
    /// Pre-match ship selector for local matches (`ship_select`): each
    /// local player picks a ship from the card grid, then the match
    /// starts with those ships.
    ShipSelect,
    /// Online lobby: connect to the matchbox signaling server,
    /// wait for peers, and transition to InMatch once the GGRS
    /// session is ready.
    LobbyOnline,
    /// Tears down the previous round's entities before re-entering
    /// InMatch. One-frame transient state — used by the rematch flow.
    Resetting,
    InMatch,
}

fn main() {
    // `train_env` binary (or `--train-env`): headless RL environment.
    #[cfg(all(feature = "train", not(target_arch = "wasm32")))]
    if train_env::requested() {
        return train_env::run();
    }
    let mut app = App::new();
    app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Starcon".into(),
                        resolution: (1280u32, 720u32).into(),
                        // On WASM, fill the parent <body> so the canvas
                        // grows with the browser window. Ignored on native.
                        fit_canvas_to_parent: true,
                        // Stop the browser from highlighting the canvas
                        // or scrolling the page when arrow keys are
                        // pressed during play.
                        prevent_default_event_handling: true,
                        ..default()
                    }),
                    ..default()
                })
                .set(AssetPlugin {
                    // Skip the per-asset `.meta` sidecar probe — we don't
                    // generate those, and on WASM every miss is a real
                    // network round-trip that doubles the asset-load
                    // count and floods devtools with 404 noise.
                    meta_check: bevy::asset::AssetMetaCheck::Never,
                    ..default()
                })
                .set(ImagePlugin::default_nearest())
                .set(bevy::log::LogPlugin {
                    // Show all of starcon's own info logs (gameplay,
                    // netcode, lobby) but keep the noisy third-party
                    // chatter (wgpu / bevy_render / matchbox / naga) at
                    // WARN so the console stays readable.
                    level: bevy::log::Level::WARN,
                    filter: "warn,starcon=info,matchbox_socket=info".into(),
                    ..default()
                }),
    );
    add_game(&mut app);
    app.run();
}

/// Everything above the engine's `DefaultPlugins`: app state, the game's
/// plugins and the match lifecycle systems. Shared with the headless
/// training environment (`train_env`), which supplies its own windowless
/// engine plugins.
pub(crate) fn add_game(app: &mut App) {
    app.init_state::<AppState>()
        .insert_resource(ClearColor(Color::srgb(0.02, 0.02, 0.05)))
        // Downgrade unhandled ECS command errors from a hard panic to a
        // logged warning. The default handler is `panic`, which is
        // dev-oriented; in a real-time game with heavy entity churn
        // (projectiles spawning + despawning every frame, ships dying
        // mid-collision-pass) a deferred command can legitimately
        // target an entity that another system despawned earlier the
        // same frame. Those commands are no-ops semantically — the
        // entity is already gone — so warn-and-continue is correct, and
        // it stops a stray double-despawn during combat from taking
        // down the whole window.
        .insert_resource(bevy::ecs::error::DefaultErrorHandler(
            bevy::ecs::error::warn,
        ))
        .add_plugins(ai_policy::AiPolicyPlugin)
        .add_plugins(asset_retry::AssetRetryPlugin)
        .add_plugins(sc3::Sc3Plugin)
        .add_plugins(twl::TwlPlugin)
        .add_plugins(rogsq::RogsqPlugin)
        .add_plugins(heist::HeistPlugin)
        .add_plugins(hdart::HdArtPlugin)
        .add_plugins(tour::TourPlugin)
        .add_plugins(vfx::VfxPlugin)
        .add_plugins(fxlab::FxLabPlugin)
        .add_plugins(alary_fx::AlaryFxPlugin)
        .add_plugins(bladefx::BladeFxPlugin)
        .add_plugins(wakefx::WakeFxPlugin)
        .add_plugins(iontrail::IonTrailPlugin)
        .add_plugins(hypermeter::build)
        .add_plugins((
            ship::ShipPlugin,
            ability::AbilityPlugin,
            collider::ColliderPlugin,
            physics::PhysicsPlugin,
            input::InputPlugin,
            netplay::NetplayPlugin,
            timeflow::TimeflowPlugin,
            hud::HudPlugin,
            starfield::StarfieldPlugin,
            ultimate::UltimatePlugin,
            mobile_controls::MobileControlsPlugin,
            menu::MenuPlugin,
            ai::AiPlugin,
            rng::RngPlugin,
            settings_menu::SettingsMenuPlugin,
        ))
        .add_plugins((
            keyconfig::KeyConfigPlugin,
            melee::MeleePlugin,
            indicator::IndicatorPlugin,
            minimap::MinimapPlugin,
            powerhud::PowerUpHudPlugin,
            audio::AudioPlugin,
            lobby::LobbyPlugin,
            netcode::NetcodePlugin,
            detcheck::DetCheckPlugin,
            rollback::RollbackPlugin,
            rollnet::RollnetPlugin,
            splitscreen::SplitScreenPlugin,
            ui_theme::UiThemePlugin,
            splash::SplashPlugin,
            ship_select::ShipSelectPlugin,
        ))
        .init_resource::<ship::PreloadedAssets>()
        .add_systems(Startup, (setup_camera, ship::preload_all_assets.after(netplay::capture_signal_override)))
        .add_systems(OnEnter(AppState::Loading), ship::load_ship_catalog)
        .add_systems(OnEnter(AppState::InMatch), ship::spawn_match)
        .add_systems(OnEnter(AppState::InMatch), ship::spawn_capital_ship)
        .add_systems(OnEnter(AppState::InMatch), starfield::reset_for_new_match)
        .add_systems(OnEnter(AppState::Resetting), ship::teardown_match)
        // Quitting to the menu must clear the arena too (the menu used to
        // draw over the old match's ships, which then piled up next game).
        .add_systems(OnExit(AppState::InMatch), ship::teardown_match)
        .add_systems(
            Update,
            (
                advance_loading_to_menu.run_if(in_state(AppState::Loading)),
                resume_from_reset.run_if(in_state(AppState::Resetting)),
                request_rematch.run_if(in_state(AppState::InMatch)),
                ship::preload_combo_art.run_if(in_state(AppState::InMatch)),
            ),
        );
}

fn setup_camera(mut commands: Commands) {
    commands.spawn((Camera2d, crate::starfield::PrimaryCamera));
}

/// Once the ship catalog has loaded, move from `Loading` to
/// `MainMenu`. The menu plugin owns the next transition (to
/// either `InMatch` for local play or `LobbyOnline` for online).
fn advance_loading_to_menu(
    catalog: Option<Res<ship::ShipCatalog>>,
    splash: Option<Res<splash::SplashDone>>,
    mut next: ResMut<NextState<AppState>>,
) {
    if catalog.is_some() && splash.is_some() {
        next.set(AppState::MainMenu);
    }
}

/// Once OnEnter(Resetting) has finished tearing down the old round,
/// we bounce straight back into InMatch on the next frame.
fn resume_from_reset(
    mut next: ResMut<NextState<AppState>>,
    mut phase: ResMut<hud::MatchPhase>,
    mut outcome: ResMut<hud::MatchOutcome>,
) {
    outcome.winner = None;
    outcome.boss_victory = None;
    *phase = hud::MatchPhase::Live;
    next.set(AppState::InMatch);
}

fn request_rematch(
    slot_inputs: Res<input::SlotInputs>,
    virt: Res<input::VirtualInput>,
    phase: Res<hud::MatchPhase>,
    session: Option<Res<crate::rollnet::OnlineMatch>>,
    tour: Res<tour::ShipTour>,
    mut next: ResMut<NextState<AppState>>,
) {
    // The Ship Tour moves on to the next ship instead (`tour`).
    if tour.active {
        return;
    }
    // Solo / local-hotseat instant rematch on the FLAG_REMATCH vote.
    // In netplay the `lobby` plugin owns the post-match flow (class
    // pick + Ready toggle) so the instant-R path must NOT fire — R
    // is the local Ready toggle there.
    if session.is_some() {
        return;
    }
    // The on-screen REMATCH button (touch) is read directly here, the
    // same Update-to-Update way `class_picker_input` reads the cycle
    // buttons — routing its one-frame edge through `SlotInputs` (built
    // in FixedUpdate) could drop it on frames with no fixed step.
    if *phase == hud::MatchPhase::PostMatch
        && (slot_inputs.any_flag_just_pressed(input::FLAG_REMATCH) || virt.rematch_just_pressed)
    {
        next.set(AppState::Resetting);
    }
}
