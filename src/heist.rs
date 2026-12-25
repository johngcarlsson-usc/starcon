//! Co-op heist mission: "Starbase Vault".
//!
//! See `docs/coop-missions.md`. Players fly any ships. The job is three
//! different tasks, each needing a different skill, and each unlocking
//! the next:
//!
//! 1. **Slice** (precision flying). The vault is powered from a sealed
//!    junction room reached only through a narrow dog-leg conduit with
//!    tripwire walls. Thread it without touching a wall, then hold the
//!    junction to open the vault door (and a hatch out of the junction
//!    room).
//! 2. **Crack the Warden** (decoy and gunner). A heavy turret guards the
//!    vault. Its front is armour that stops every shot; only hits on the
//!    reactor at its back do damage. It turns slowly towards the closest
//!    ship, so one player holds its attention while another shoots it in
//!    the back. A fast solo ship can out-turn it.
//! 3. **Haul** (escort). With the Warden down, the payload can be taken
//!    in tow. Lifting it always raises the alarm. The carrier is slowed
//!    and the interceptors go for it, so the rest of the team escorts it
//!    to the jump gate.
//!
//! Quiet until loud: two sentries sweep the station courtyard. Being
//! seen, touching a tripwire or shooting a sentry raises the alarm early:
//! sentries then shoot whatever they can see and interceptor drones
//! launch from the station corners every few seconds.
//!
//! Walls block ships, sight lines and shots (`block_shots`). Everything
//! here is rollback state, so the mission runs online on the same GGRS
//! rollback netcode as versus play.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use avian2d::prelude::*;
use bevy::prelude::*;

use crate::hud::{MatchOutcome, MatchPhase};
use crate::rollback::SimDespawnExt;
use crate::ship::{
    boss_hull_layers, boss_part_layers, boss_projectile_layers, BossHealth, BossPart, BossProjectile, MatchConfig,
    Projectile, Ship,
};
use crate::AppState;

// ------------------------------------------------------------------
// Tuning
// ------------------------------------------------------------------
mod tuning {
    /// Sentry sight range and half field of view.
    pub const SIGHT_RANGE: f32 = 800.0;
    pub const HALF_FOV: f32 = 0.42; // ~24°
    /// Sweep amplitude (radians either side of the base heading) and speed.
    pub const SWEEP: f32 = 0.7;
    pub const SWEEP_SPEED: f32 = 0.45;
    pub const SENTRY_HP: i32 = 30;
    /// Once the alarm is up, sentries fire at any ship in range and in
    /// sight (any direction) this often.
    pub const SENTRY_FIRE_INTERVAL: f32 = 0.7;
    pub const BOLT_SPEED: f32 = 620.0;
    pub const BOLT_DAMAGE: i32 = 3;
    /// Junction: hold within this radius for SLICE_HOLD seconds.
    pub const JUNCTION_RADIUS: f32 = 75.0;
    pub const SLICE_HOLD: f32 = 3.0;
    /// Warden: armour radius (shots stop here), HP of its rear reactor,
    /// turn rate, reach and fire rate. Shots whose entry point lies in
    /// the rear arc (dot with facing below REAR_DOT) hit the reactor.
    pub const WARDEN_R: f32 = 44.0;
    pub const WARDEN_HP: i32 = 24;
    pub const WARDEN_TURN: f32 = 1.2; // rad/s
    pub const WARDEN_RANGE: f32 = 700.0;
    pub const WARDEN_FIRE_INTERVAL: f32 = 0.5;
    pub const REAR_DOT: f32 = -0.5; // rear 120° arc
    /// Slack for the shot's own size: some shots are solid bodies that
    /// stop on a surface rather than passing into it.
    pub const SHOT_SLACK: f32 = 14.0;
    /// Payload: pick-up radius, tow rope length, carrier speed cap.
    pub const PICKUP_R: f32 = 70.0;
    pub const TOW_DIST: f32 = 75.0;
    pub const CARRY_SPEED: f32 = 230.0;
    /// Alarm: first wave after FIRST_WAVE seconds, then every WAVE_EVERY
    /// (HAUL_WAVE_EVERY once the payload is lifted).
    pub const FIRST_WAVE: f32 = 2.0;
    pub const WAVE_EVERY: f32 = 9.0;
    pub const HAUL_WAVE_EVERY: f32 = 7.0;
    pub const MAX_DRONES: usize = 8;
    pub const DRONE_HP: i32 = 6;
    pub const DRONE_R: f32 = 14.0;
    pub const DRONE_SPEED: f32 = 300.0;
    pub const DRONE_TURN: f32 = 2.6; // rad/s
    pub const DRONE_FIRE_RANGE: f32 = 450.0;
    pub const DRONE_FIRE_INTERVAL: f32 = 1.6;
    /// Exit gate radius.
    pub const EXIT_RADIUS: f32 = 170.0;
}
use tuning::*;

// ------------------------------------------------------------------
// Layout (world units, +y = north). Station spans x ±900, y 200..1100.
//
//   y=1100 ┌───────────┬───────────────┬───────────┐
//          │  sentry   │    payload    │   sentry  │
//          │  (west    │    WARDEN     │   (east   │
//          │   wing)   │               │    wing)  │
//   y=620  │   ▪       └─────door──────┘       ▪   │
//          │            courtyard                  │
//   y=380  │    ┌────hatch──┬──────────┐           │
//          │    │ JUNCTION  │ (room)   │           │
//   y=200  └─d──┴───────────┴─conduit──┴────────d──┘
//                                │ dog-leg tunnel, tripwire walls
//                     jump gate (0,-700), muster below it
// ------------------------------------------------------------------
const STATION_S: f32 = 200.0;
const STATION_N: f32 = 1100.0;
const STATION_HW: f32 = 900.0;
const WALL_T: f32 = 22.0;
const DOOR_X: f32 = 720.0; // the two side doors in the south wall
const DOOR_HW: f32 = 90.0;
const TUNNEL_HW: f32 = 62.0; // conduit half-width
const TUNNEL_S: f32 = -180.0; // conduit mouth (south end)
const TUNNEL_JOG: f32 = 150.0; // the upper leg is this far east of the lower
const JR_W: f32 = -240.0; // junction room west wall
const JR_E: f32 = 380.0; // junction room east wall
const JR_N: f32 = 380.0; // junction room north wall
const HATCH_X: f32 = -110.0;
const HATCH_HW: f32 = 70.0;
const VAULT_HW: f32 = 300.0;
const VAULT_S: f32 = 620.0;
const VAULT_DOOR_HW: f32 = 100.0;
/// World size of the payload image, and of the box alone without clamps.
const PAYLOAD_ART: f32 = 136.0;
const PAYLOAD_BOX: f32 = 54.0;
/// World size of one repeat of the nebula.
const NEBULA_TILE: f32 = 5200.0;
const JUNCTION_POS: Vec2 = Vec2::new(HATCH_X, 290.0);
const WARDEN_POS: Vec2 = Vec2::new(0.0, 830.0);
const PAYLOAD_POS: Vec2 = Vec2::new(0.0, 1040.0);
pub const EXIT_POS: Vec2 = Vec2::new(0.0, -700.0);
/// Player muster positions (south of the station, facing north).
pub const SPAWNS: [(Vec2, f32); 4] = [
    (Vec2::new(-260.0, -950.0), 0.0),
    (Vec2::new(260.0, -950.0), 0.0),
    (Vec2::new(-560.0, -1000.0), 0.0),
    (Vec2::new(560.0, -1000.0), 0.0),
];

// ------------------------------------------------------------------
// Components / resources
// ------------------------------------------------------------------

/// Mission state. Present only while a heist match is running.
#[derive(Resource, Debug, Default, Clone)]
pub struct HeistState {
    pub alarm: bool,
    /// What raised the alarm (for the HUD).
    pub alarm_cause: &'static str,
    pub alarm_t: f32,
    pub wave_cd: f32,
    pub elapsed: f32,
    /// Job 1: seconds the junction has been held, and whether it's done.
    pub slice_hold: f32,
    pub sliced: bool,
    /// Job 2.
    pub warden_down: bool,
    /// Job 3: payload lifted (alarm), and delivered to the gate (win).
    pub lifted: bool,
    pub delivered: bool,
    /// Shot counters (test reports): stopped by walls, by the Warden's
    /// armour, and hits on its reactor.
    pub wall_hits: u32,
    pub armour_hits: u32,
    pub reactor_hits: u32,
}

impl HeistState {
    fn raise(&mut self, cause: &'static str) {
        if !self.alarm {
            self.alarm = true;
            self.alarm_cause = cause;
            self.wave_cd = FIRST_WAVE;
            info!("heist: ALARM ({cause})");
        }
    }
}

/// Wall kind: plain, a tripwire, or a door the junction opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallKind {
    Solid,
    Tripwire,
    Door,
}

/// A station wall: an axis-aligned box. Blocks ships, sight and shots
/// (unless it's an open door).
#[derive(Component, Debug, Clone)]
pub struct HeistWall {
    pub center: Vec2,
    pub half: Vec2,
    pub kind: WallKind,
    pub open: bool,
}

/// Restitution of a ship-vs-station-wall bounce: firm but damped.
pub const WALL_RESTITUTION: f32 = 0.4;

/// Contact hooks for the station walls. Ships run the Inertial steering
/// model by default (no `LockedAxes`, no angular damping), so a box wall
/// hit off the ship's centre line used to leave a lasting tumble, and the
/// ship-wide restitution of 1.0 ping-ponged it between thin walls. For a
/// ship-vs-wall contact this damps the bounce and moves the ship's contact
/// anchors onto the line through its centre of mass along the normal, so
/// the impulse carries no torque: a wall never changes heading or spin.
/// Pure function of the contact data, so it's deterministic. Other pairs
/// (melee, planets) never reach it: only walls carry the hook flag.
#[derive(bevy::ecs::system::SystemParam)]
pub struct WallHooks<'w, 's> {
    walls: Query<'w, 's, (), With<HeistWall>>,
    ships: Query<'w, 's, (), With<Ship>>,
}

impl CollisionHooks for WallHooks<'_, '_> {
    fn modify_contacts(&self, contacts: &mut ContactPair, _commands: &mut Commands) -> bool {
        let ship_first = if self.walls.contains(contacts.collider2) {
            true
        } else if self.walls.contains(contacts.collider1) {
            false
        } else {
            return true;
        };
        let ship_body = if ship_first { contacts.body1 } else { contacts.body2 };
        if !ship_body.is_some_and(|b| self.ships.contains(b)) {
            return true;
        }
        for m in contacts.manifolds.iter_mut() {
            m.restitution = WALL_RESTITUTION;
            let n = m.normal;
            for p in m.points.iter_mut() {
                let a = if ship_first { &mut p.anchor1 } else { &mut p.anchor2 };
                *a = n * a.dot(n);
            }
        }
        true
    }
}

impl HeistWall {
    fn blocks(&self) -> bool {
        !self.open
    }
}

#[derive(Component, Debug, Clone)]
pub struct Sentry {
    /// Phase offset for the sweep.
    pub phase: f32,
    /// Centre of its sweep (math angle, radians from +x).
    pub base: f32,
    /// Current look direction.
    pub look: f32,
    pub fire_cd: f32,
    /// HP last tick, so taking fire can raise the alarm.
    pub last_hp: i32,
}

/// The sentry's visible sight cone (child mesh).
#[derive(Component)]
pub struct SentryCone;

/// The sentry's turning head (child sprite).
#[derive(Component)]
pub struct SentryHead;

/// Station art without a body, drawn at the arena image nearest the camera.
#[derive(Component)]
pub struct HeistDecor(pub Vec2);

/// A far background layer: `depth` 0 is locked to the camera, 1 is fixed in
/// the world. Repeats every `tile` units.
#[derive(Component)]
pub struct HeistBackdrop {
    anchor: Vec2,
    depth: f32,
    tile: f32,
}

/// One leaf of a sliding door. `side` is -1 (west) or 1 (east), `width` its
/// length, `slid` how far it has opened (0..1).
#[derive(Component)]
pub struct DoorLeaf {
    side: f32,
    width: f32,
    slid: f32,
}

/// The junction's core (child sprite), dim or powered.
#[derive(Component)]
pub struct JunctionCore;

#[derive(Component, Debug, Clone)]
pub struct Junction;

/// The junction's progress disc (child mesh, scaled 0..1 with the hold).
#[derive(Component)]
pub struct JunctionFill;

#[derive(Component, Debug, Clone)]
pub struct Warden {
    /// Facing (math angle).
    pub facing: f32,
    pub fire_cd: f32,
}

#[derive(Component, Debug, Clone)]
pub struct Payload {
    /// Player slot towing it.
    pub carrier: Option<usize>,
}

#[derive(Component, Debug, Clone)]
pub struct ExitGate;

#[derive(Component, Debug, Clone)]
pub struct Drone {
    pub heading: f32,
    pub fire_cd: f32,
}

/// Top-of-screen mission text.
#[derive(Component)]
pub struct HeistHud;

/// Shared mesh/material handles for things spawned or restyled mid-match.
#[derive(Resource, Clone)]
struct HeistAssets {
    bolt_mesh: Handle<Mesh>,
    bolt_mat: Handle<ColorMaterial>,
    drone: Handle<Image>,
    cone_quiet: Handle<ColorMaterial>,
    cone_alarm: Handle<ColorMaterial>,
    core_powered: Handle<Image>,
    exit_closed: Handle<Image>,
    exit_open: Handle<Image>,
    payload_locked: Handle<Image>,
    payload_free: Handle<Image>,
}

pub struct HeistPlugin;

impl Plugin for HeistPlugin {
    fn build(&self, app: &mut App) {
        let in_heist = in_state(AppState::InMatch).and(resource_exists::<HeistState>);
        app.add_systems(Update, launch_from_url.run_if(in_state(AppState::MainMenu)))
            .add_systems(
                OnEnter(AppState::InMatch),
                // Inside the rollback spawn scope, so every entity is a
                // tracked simulation entity.
                spawn_heist.after(crate::rollback::scope_on).before(crate::rollback::scope_off),
            )
            .add_systems(OnExit(AppState::InMatch), cleanup_heist)
            .add_systems(
                FixedUpdate,
                heist_autopilot
                    .after(crate::input::SlotInputProducerSet)
                    .after(crate::detcheck::scripted_inputs)
                    .before(crate::ship::apply_player_input)
                    .before(crate::twl::TwlSimSet)
                    .run_if(in_heist.clone()),
            )
            .add_systems(
                FixedUpdate,
                (
                    block_shots,
                    tick_sentries,
                    tick_tripwires,
                    tick_junction,
                    tick_warden,
                    tick_payload,
                    tick_alarm_waves,
                    tick_drones,
                    detect_heist_outcome,
                )
                    .chain()
                    .after(heist_autopilot)
                    .run_if(in_heist.clone()),
            )
            .add_systems(
                Update,
                (
                    update_sentry_visuals,
                    update_junction_visual,
                    update_payload_visual,
                    update_exit_visual,
                    update_door_visual,
                    update_heist_hud,
                )
                    .run_if(in_heist.clone()),
            )
            .add_systems(
                PostUpdate,
                place_heist_decor
                    .after(crate::starfield::apply_toroidal_render_offset)
                    .before(bevy::transform::TransformSystems::Propagate)
                    .run_if(in_heist),
            );
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_resource::<HeistState>()
        .rollback_resource::<HeistAutopilot>()
        .rollback_component::<HeistWall>()
        .rollback_component::<Sentry>()
        .rollback_component::<Warden>()
        .rollback_component::<Payload>()
        .rollback_component::<Drone>();
}

// ------------------------------------------------------------------
// Spawning
// ------------------------------------------------------------------

fn walls() -> Vec<HeistWall> {
    let w = |cx: f32, cy: f32, hx: f32, hy: f32, kind: WallKind| HeistWall { center: Vec2::new(cx, cy), half: Vec2::new(hx, hy), kind, open: false };
    // Horizontal / vertical runs between two coordinates.
    let hrun = |a: f32, b: f32, y: f32, kind: WallKind| w((a + b) * 0.5, y, (b - a) * 0.5, WALL_T, kind);
    let vrun = |x: f32, a: f32, b: f32, kind: WallKind| w(x, (a + b) * 0.5, WALL_T, (b - a) * 0.5, kind);
    use WallKind::*;
    let mut v = vec![
        // Outer shell.
        hrun(-STATION_HW - WALL_T, STATION_HW + WALL_T, STATION_N, Solid),
        vrun(-STATION_HW, STATION_S - WALL_T, STATION_N + WALL_T, Solid),
        vrun(STATION_HW, STATION_S - WALL_T, STATION_N + WALL_T, Solid),
    ];
    // South wall in pieces: a door near each corner, and the conduit's
    // upper leg opening into the junction room.
    let jog = TUNNEL_JOG;
    v.push(hrun(-STATION_HW, -DOOR_X - DOOR_HW, STATION_S, Solid));
    v.push(hrun(-DOOR_X + DOOR_HW, jog - TUNNEL_HW - WALL_T, STATION_S, Solid));
    v.push(hrun(jog + TUNNEL_HW + WALL_T, DOOR_X - DOOR_HW, STATION_S, Solid));
    v.push(hrun(DOOR_X + DOOR_HW, STATION_HW, STATION_S, Solid));
    // Junction room: sealed, with a hatch in its north wall that opens
    // once the junction is sliced.
    v.push(vrun(JR_W, STATION_S, JR_N + WALL_T, Solid));
    v.push(vrun(JR_E, STATION_S, JR_N + WALL_T, Solid));
    v.push(hrun(JR_W - WALL_T, HATCH_X - HATCH_HW, JR_N, Solid));
    v.push(hrun(HATCH_X - HATCH_HW, HATCH_X + HATCH_HW, JR_N, Door));
    v.push(hrun(HATCH_X + HATCH_HW, JR_E + WALL_T, JR_N, Solid));
    // Vault, with its door in the south wall.
    v.push(vrun(-VAULT_HW, VAULT_S - WALL_T, STATION_N, Solid));
    v.push(vrun(VAULT_HW, VAULT_S - WALL_T, STATION_N, Solid));
    v.push(hrun(-VAULT_HW - WALL_T, -VAULT_DOOR_HW, VAULT_S, Solid));
    v.push(hrun(-VAULT_DOOR_HW, VAULT_DOOR_HW, VAULT_S, Door));
    v.push(hrun(VAULT_DOOR_HW, VAULT_HW + WALL_T, VAULT_S, Solid));
    // Cover pillars in the wings: shadows in the sentry cones.
    for (x, y, h) in [(-560.0, 540.0, 40.0), (560.0, 540.0, 40.0), (-720.0, 820.0, 34.0), (720.0, 820.0, 34.0), (-470.0, 760.0, 30.0), (470.0, 760.0, 30.0)] {
        v.push(w(x, y, h, h, Solid));
    }
    // The conduit: up from the mouth, jog east, then up into the
    // junction room. Every wall is a tripwire.
    let y1 = TUNNEL_S;
    let y2 = 20.0; // jog floor
    let y3 = 120.0; // jog ceiling
    // Lower leg (x ±TUNNEL_HW, y1..y3).
    v.push(w(-TUNNEL_HW - WALL_T * 0.5, (y1 + y3) * 0.5, WALL_T * 0.5, (y3 - y1) * 0.5, Tripwire));
    v.push(w(TUNNEL_HW + WALL_T * 0.5, (y1 + y2) * 0.5, WALL_T * 0.5, (y2 - y1) * 0.5, Tripwire));
    // Jog: floor from the lower leg's east wall to the upper leg's east
    // wall, ceiling from the lower leg's west wall to the upper leg's west.
    v.push(w((TUNNEL_HW + jog + TUNNEL_HW + WALL_T) * 0.5, y2 - WALL_T * 0.5, (jog + WALL_T) * 0.5, WALL_T * 0.5, Tripwire));
    let (cx0, cx1) = (-TUNNEL_HW - WALL_T, jog - TUNNEL_HW);
    v.push(w((cx0 + cx1) * 0.5, y3 + WALL_T * 0.5, (cx1 - cx0) * 0.5, WALL_T * 0.5, Tripwire));
    // Upper leg (x jog±TUNNEL_HW, up to the station's south wall).
    v.push(w(jog - TUNNEL_HW - WALL_T * 0.5, (y3 + STATION_S) * 0.5, WALL_T * 0.5, (STATION_S - y3) * 0.5, Tripwire));
    v.push(w(jog + TUNNEL_HW + WALL_T * 0.5, (y2 + STATION_S) * 0.5, WALL_T * 0.5, (STATION_S - y2) * 0.5, Tripwire));
    v
}

fn label(commands: &mut Commands, text: &str, at: Vec2, size: f32, color: Color) {
    commands.spawn((
        BossPart,
        Text2d::new(text),
        TextFont { font_size: size, ..default() },
        TextColor(color),
        Transform::from_translation(at.extend(1.0)),
    ));
}

fn spawn_heist(
    mut commands: Commands,
    config: Res<MatchConfig>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    asset_server: Res<AssetServer>,
) {
    if !config.heist {
        return;
    }
    // Station art (assets/heist/, 2 px per world unit): tiled sprites,
    // purely visual. Colliders stay the plain wall rectangles.
    let deck_img: Handle<Image> = asset_server.load("heist/deck.png");
    let vault_img: Handle<Image> = asset_server.load("heist/vault_floor.png");
    let wall_img: Handle<Image> = asset_server.load("heist/wall_tile.png");
    let tiled = |image: Handle<Image>, size: Vec2, color: Color, tile_y: bool| Sprite {
        image,
        color,
        custom_size: Some(size),
        image_mode: bevy::sprite::SpriteImageMode::Tiled { tile_x: true, tile_y, stretch_value: 0.5 },
        ..default()
    };
    let assets = HeistAssets {
        bolt_mesh: meshes.add(Circle::new(6.0)),
        bolt_mat: materials.add(ColorMaterial::from(Color::srgb(1.0, 0.35, 0.25))),
        drone: asset_server.load("heist/props/drone.png"),
        cone_quiet: materials.add(ColorMaterial::from(Color::srgba(1.0, 0.72, 0.35, 0.26))),
        cone_alarm: materials.add(ColorMaterial::from(Color::srgba(1.0, 0.2, 0.2, 0.38))),
        core_powered: asset_server.load("heist/props/junction_core_powered.png"),
        exit_closed: asset_server.load("heist/props/gate_closed.png"),
        exit_open: asset_server.load("heist/props/gate_open.png"),
        payload_locked: asset_server.load("heist/props/payload_locked.png"),
        payload_free: asset_server.load("heist/props/payload_free.png"),
    };

    // Prop images (assets/heist/props/props.json lists their world sizes).
    let prop = |name: &str, size: f32| Sprite {
        image: asset_server.load(format!("heist/props/{name}.png")),
        custom_size: Some(Vec2::splat(size)),
        ..default()
    };

    // Far background: a seamless nebula (3x3 tiles cover the widest zoom)
    // and a ringed planet slightly nearer, both behind the stars.
    commands.spawn((
        BossPart,
        HeistBackdrop { anchor: Vec2::ZERO, depth: 0.12, tile: NEBULA_TILE },
        Sprite {
            image: asset_server.load("heist/backdrop/nebula.png"),
            color: Color::srgb(0.6, 0.6, 0.66), // ships must stand out
            custom_size: Some(Vec2::splat(NEBULA_TILE * 3.0)),
            image_mode: bevy::sprite::SpriteImageMode::Tiled { tile_x: true, tile_y: true, stretch_value: NEBULA_TILE / 2048.0 },
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, -12.0),
    ));

    commands.spawn((
        BossPart,
        HeistBackdrop { anchor: Vec2::new(-820.0, -420.0), depth: 0.22, tile: 9000.0 },
        Sprite {
            image: asset_server.load("heist/backdrop/planet.png"),
            color: Color::srgb(0.6, 0.63, 0.7),
            custom_size: Some(Vec2::splat(900.0)),
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, -11.0),
    ));

    // The ship around the station: two halves, open where the rooms are.
    for (name, x) in [("hull_w", -625.0f32), ("hull_e", 625.0)] {
        let c = Vec2::new(x, 940.0);
        commands.spawn((
            BossPart,
            HeistDecor(c),
            Sprite { image: asset_server.load(format!("heist/hull/{name}.png")), custom_size: Some(Vec2::new(1250.0, 1540.0)), ..default() },
            Transform::from_translation(c.extend(-2.1)),
        ));
    }

    // Floors (decor), drawn under everything.
    let floor_size = Vec2::new(2.0 * STATION_HW, STATION_N - STATION_S);
    commands.spawn((
        BossPart,
        tiled(deck_img.clone(), floor_size, Color::WHITE, true),
        HeistDecor(Vec2::new(0.0, (STATION_S + STATION_N) * 0.5)),
        Transform::from_translation(Vec3::new(0.0, (STATION_S + STATION_N) * 0.5, -2.0)),
    ));
    commands.spawn((
        BossPart,
        tiled(vault_img, Vec2::new(2.0 * VAULT_HW, STATION_N - VAULT_S), Color::WHITE, true),
        HeistDecor(Vec2::new(0.0, (VAULT_S + STATION_N) * 0.5)),
        Transform::from_translation(Vec3::new(0.0, (VAULT_S + STATION_N) * 0.5, -1.95)),
    ));
    // The conduit's floor: lower leg, jog, upper leg (see `walls`).
    for (x0, x1, y0, y1) in [
        (-TUNNEL_HW, TUNNEL_HW, TUNNEL_S, 120.0),
        (TUNNEL_HW, TUNNEL_JOG + TUNNEL_HW, 20.0, 120.0),
        (TUNNEL_JOG - TUNNEL_HW, TUNNEL_JOG + TUNNEL_HW, 120.0, STATION_S),
    ] {
        let c = Vec2::new((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        commands.spawn((
            BossPart,
            HeistDecor(c),
            tiled(deck_img.clone(), Vec2::new(x1 - x0, y1 - y0), Color::srgb(1.0, 0.5, 0.45), true),
            Transform::from_translation(c.extend(-1.9)),
        ));
    }

    for wall in walls() {
        // Tripwires glow red over the same bulkhead strip.
        let tint = match wall.kind {
            WallKind::Tripwire => Color::srgb(1.7, 0.42, 0.38),
            _ => Color::WHITE,
        };
        // The strip runs along x; north-south walls get a rotated child.
        let vertical = wall.half.y > wall.half.x;
        let (len, thick) = if vertical { (wall.half.y * 2.0, wall.half.x * 2.0) } else { (wall.half.x * 2.0, wall.half.y * 2.0) };
        let pillar = wall.kind == WallKind::Solid && wall.half.x == wall.half.y;
        let mut art = Vec::new();
        if pillar {
            // The image is larger than the pillar: it holds its shadow too.
            let h = wall.half.x;
            let size = match h as i32 {
                30 => 102.0,
                34 => 114.0,
                _ => 130.0,
            };
            art.push(commands.spawn(prop(&format!("pillar_{}", h as i32), size)).id());
        } else if wall.kind == WallKind::Door {
            // Two leaves meeting in the middle. The image's leaf is 100 x 44
            // in a 146 unit square, its meeting edge to the east.
            for side in [-1.0f32, 1.0] {
                let mut leaf = prop("door_leaf_200", 146.0);
                leaf.custom_size = Some(Vec2::new(146.0 * wall.half.x / 100.0, 146.0));
                leaf.flip_x = side > 0.0;
                art.push(
                    commands
                        .spawn((
                            DoorLeaf { side, width: wall.half.x, slid: 0.0 },
                            leaf,
                            Transform::from_xyz(side * wall.half.x * 0.5, 0.0, -0.1),
                        ))
                        .id(),
                );
            }
        } else {
            art.push(
                commands
                    .spawn((
                        tiled(wall_img.clone(), Vec2::new(len, thick), tint, false),
                        Transform::from_rotation(Quat::from_rotation_z(if vertical { std::f32::consts::FRAC_PI_2 } else { 0.0 })),
                    ))
                    .id(),
            );
        }
        let mut e = commands.spawn((
            BossPart,
            Transform::from_translation(wall.center.extend(-0.5)),
            Visibility::Inherited,
            RigidBody::Static,
            Collider::rectangle(wall.half.x * 2.0, wall.half.y * 2.0),
            boss_hull_layers(),
            Position(wall.center),
            Rotation::radians(0.0),
            ActiveCollisionHooks::MODIFY_CONTACTS,
        ));
        if wall.kind == WallKind::Tripwire {
            e.insert(CollidingEntities::default());
        }
        e.add_children(&art);
        e.insert(wall);
    }

    // Sentries in the wings, sweeping the courtyard.
    let aim = 0.92f32; // ~53° below horizontal, towards the vault door
    for (phase, x, base) in [(0.0f32, -620.0f32, -aim), (1.7, 620.0, -PI + aim)] {
        let p = Vec2::new(x, STATION_N - 60.0);
        commands
            .spawn((
                BossPart,
                Sentry { phase, base, look: base, fire_cd: 0.0, last_hp: SENTRY_HP },
                BossHealth { hp: SENTRY_HP, max: SENTRY_HP },
                prop("sentry_base", 86.0),
                Transform::from_translation(p.extend(0.3)),
                RigidBody::Static,
                Collider::circle(24.0),
                boss_part_layers(),
                Position(p),
                Rotation::radians(0.0),
            ))
            .with_children(|s| {
                // Each sentry owns its cone mesh: `update_sentry_visuals`
                // rebuilds it every frame as a fan of rays cut off by walls.
                s.spawn((
                    SentryCone,
                    Mesh2d(meshes.add(CircularSector::new(SIGHT_RANGE, HALF_FOV))),
                    MeshMaterial2d(assets.cone_quiet.clone()),
                    Transform::from_translation(Vec3::new(0.0, 0.0, -0.2)),
                ));
                s.spawn((SentryHead, prop("sentry_head", 64.0), Transform::from_translation(Vec3::Z * 0.1)));
            });
    }

    // Junction (job 1).
    let ring = meshes.add(Annulus::new(JUNCTION_RADIUS - 3.0, JUNCTION_RADIUS));
    let fill = meshes.add(Circle::new(JUNCTION_RADIUS - 12.0));
    let ring_mat = materials.add(ColorMaterial::from(Color::srgba(0.35, 0.75, 1.0, 0.8)));
    let fill_mat = materials.add(ColorMaterial::from(Color::srgba(0.35, 0.75, 1.0, 0.3)));
    commands
        .spawn((BossPart, Junction, Mesh2d(ring), MeshMaterial2d(ring_mat), Transform::from_translation(JUNCTION_POS.extend(-1.0)), Position(JUNCTION_POS)))
        .with_children(|r| {
            r.spawn((JunctionCore, prop("junction_core_idle", 196.0), Transform::from_translation(Vec3::Z * -0.05)));
            r.spawn((JunctionFill, Mesh2d(fill), MeshMaterial2d(fill_mat), Transform::from_scale(Vec3::splat(0.0))));
        });

    // Warden (job 2): armoured turret; its reactor (the weak spot) glows
    // on its back. The image's front points along local +y.
    commands
        .spawn((
            BossPart,
            Warden { facing: -FRAC_PI_2, fire_cd: 1.0 },
            BossHealth { hp: WARDEN_HP, max: WARDEN_HP },
            prop("warden", 172.0),
            Transform::from_translation(WARDEN_POS.extend(0.3)),
            RigidBody::Kinematic,
            Collider::circle(WARDEN_R),
            // Ships bounce off it; shots are handled by `block_shots`.
            boss_hull_layers(),
            Position(WARDEN_POS),
            Rotation::radians(PI),
            (LinearVelocity::ZERO, AngularVelocity::ZERO),
        ));

    // Payload (job 3).
    commands.spawn((
        BossPart,
        Payload { carrier: None },
        prop("payload_locked", PAYLOAD_ART),
        Transform::from_translation(PAYLOAD_POS.extend(0.25)),
        Position(PAYLOAD_POS),
    ));

    // Jump gate (exit) at the muster point.
    commands.spawn((
        BossPart,
        ExitGate,
        // The gate's rim is 96 of the image's 155 unit half width.
        prop("gate_closed", 2.0 * EXIT_RADIUS * 155.0 / 96.0),
        Transform::from_translation(EXIT_POS.extend(-1.0)),
        Position(EXIT_POS),
    ));

    // Map labels.
    let dim = Color::srgba(0.85, 0.9, 1.0, 0.75);
    label(&mut commands, "CONDUIT: don't touch the red walls", Vec2::new(0.0, TUNNEL_S - 70.0), 40.0, Color::srgba(1.0, 0.6, 0.6, 0.85));
    label(&mut commands, "JUNCTION", JUNCTION_POS + Vec2::new(250.0, 30.0), 32.0, dim);
    label(&mut commands, "VAULT", Vec2::new(0.0, VAULT_S + 45.0), 40.0, dim);
    label(&mut commands, "JUMP GATE", EXIT_POS + Vec2::new(0.0, -EXIT_RADIUS - 35.0), 40.0, dim);

    // HUD.
    commands.spawn((
        HeistHud,
        BossPart,
        Text::new(""),
        TextFont { font_size: 17.0, ..default() },
        TextColor(Color::srgb(0.9, 0.95, 1.0)),
        TextLayout::new_with_justify(Justify::Left),
        // Clear of the settings buttons (left) and player panels (right).
        Node { position_type: PositionType::Absolute, top: Val::Px(12.0), left: Val::Px(156.0), ..default() },
    ));

    commands.insert_resource(assets);
    commands.insert_resource(HeistState::default());
    commands.insert_resource(HeistAutopilot::from_url());
    info!("heist: Starbase Vault spawned");
}

/// `?heist=code[,code...]` in the page URL jumps straight into the
/// mission with those ships (one local player per ship, up to 4). Handy
/// for testing and for sharing a direct link.
fn launch_from_url(
    mut done: Local<bool>,
    mut commands: Commands,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
) {
    if *done {
        return;
    }
    *done = true;
    let Some(list) = url_param("heist") else { return };
    let ships: Vec<crate::ship::ShipClass> = list
        .split(',')
        .filter_map(|c| crate::ship::ALL_CLASSES.iter().copied().find(|k| k.code() == c))
        .take(4)
        .collect();
    if ships.is_empty() {
        return;
    }
    config.slots = ships.into_iter().map(crate::ship::SlotConfig::human).collect();
    config.melee = false;
    config.boss = false;
    config.invuln = false;
    config.heist = true;
    commands.insert_resource(crate::netcode::NetRole::Solo);
    commands.insert_resource(crate::netcode::LocalHandle(0));
    next.set(AppState::InMatch);
}

#[cfg(target_arch = "wasm32")]
fn url_param(key: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    search.trim_start_matches('?').split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| v.replace("%2C", ",").replace("%2c", ","))
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn url_param(key: &str) -> Option<String> {
    std::env::var(format!("STARCON_{}", key.to_uppercase())).ok()
}

fn cleanup_heist(mut commands: Commands) {
    commands.remove_resource::<HeistState>();
    commands.remove_resource::<HeistAssets>();
    commands.remove_resource::<HeistAutopilot>();
}

// ------------------------------------------------------------------
// Geometry helpers
// ------------------------------------------------------------------

/// Where (0..1 along a→b) the segment first enters the box, if it does.
/// 0 if it starts inside.
fn segment_box_entry(a: Vec2, b: Vec2, c: Vec2, half: Vec2) -> Option<f32> {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for i in 0..2 {
        let (ai, di, lo, hi) = (a[i], d[i], c[i] - half[i], c[i] + half[i]);
        if di.abs() < 1e-6 {
            if ai < lo || ai > hi {
                return None;
            }
        } else {
            let (mut ta, mut tb) = ((lo - ai) / di, (hi - ai) / di);
            if ta > tb {
                std::mem::swap(&mut ta, &mut tb);
            }
            t0 = t0.max(ta);
            t1 = t1.min(tb);
            if t0 > t1 {
                return None;
            }
        }
    }
    Some(t0)
}

fn segment_hits_box(a: Vec2, b: Vec2, c: Vec2, half: Vec2) -> bool {
    segment_box_entry(a, b, c, half).is_some()
}

/// Where (0..1 along a→b) the segment first enters the circle, if it does.
fn segment_circle_entry(a: Vec2, b: Vec2, c: Vec2, r: f32) -> Option<f32> {
    let d = b - a;
    let f = a - c;
    if f.length_squared() <= r * r {
        return Some(0.0);
    }
    let qa = d.length_squared();
    if qa < 1e-9 {
        return None;
    }
    let qb = 2.0 * f.dot(d);
    let qc = f.length_squared() - r * r;
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < 0.0 {
        return None;
    }
    let t = (-qb - disc.sqrt()) / (2.0 * qa);
    (0.0..=1.0).contains(&t).then_some(t)
}

fn line_of_sight(a: Vec2, b: Vec2, walls: &[HeistWall]) -> bool {
    !walls.iter().any(|w| w.blocks() && segment_hits_box(a, b, w.center, w.half))
}

fn wrap_pi(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

fn sorted_ships(ships: &Query<(&Ship, &Position)>) -> Vec<(usize, Vec2)> {
    let mut v: Vec<(usize, Vec2)> = ships.iter().map(|(s, p)| (s.player_slot, p.0)).collect();
    v.sort_by_key(|s| s.0);
    v
}

fn spawn_bolt(commands: &mut Commands, assets: &HeistAssets, from: Vec2, dir: Vec2) {
    commands.spawn((
        BossPart,
        Projectile { owner: Entity::PLACEHOLDER, damage: BOLT_DAMAGE, lifetime: 2.0 },
        BossProjectile,
        Mesh2d(assets.bolt_mesh.clone()),
        MeshMaterial2d(assets.bolt_mat.clone()),
        Transform::from_translation(from.extend(0.4)),
        RigidBody::Dynamic,
        Collider::circle(6.0),
        Sensor,
        boss_projectile_layers(),
        Position(from),
        Rotation::radians(0.0),
        (LinearVelocity(dir * BOLT_SPEED), AngularVelocity::ZERO, LinearDamping(0.0), AngularDamping(0.0)),
    ));
}

// ------------------------------------------------------------------
// Simulation
// ------------------------------------------------------------------

/// Walls stop every projectile (player and station alike), and the
/// Warden's armour stops shots from the front. Shots that reach the
/// Warden from behind hit its reactor instead.
///
/// Checked as a sweep over the last physics step (`pos - vel*dt` to
/// `pos`) so fast shots can't tunnel through a thin wall.
#[allow(clippy::type_complexity)]
fn block_shots(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut state: ResMut<HeistState>,
    walls: Query<&HeistWall>,
    mut wardens: Query<(&Warden, &Position, &mut BossHealth)>,
    shots: Query<(Entity, &Projectile, &Position, Option<&LinearVelocity>, Has<BossProjectile>)>,
) {
    let dt = time.delta_secs();
    let closed: Vec<(Vec2, Vec2)> = walls.iter().filter(|w| w.blocks()).map(|w| (w.center, w.half + Vec2::splat(SHOT_SLACK * 0.5))).collect();
    // Sort for a deterministic order of Warden damage (the HP only goes
    // down, so the order can't change the result, but keep it stable).
    let mut list: Vec<_> = shots.iter().collect();
    list.sort_by(|a, b| (a.2 .0.x, a.2 .0.y).partial_cmp(&(b.2 .0.x, b.2 .0.y)).unwrap_or(std::cmp::Ordering::Equal));
    for (e, proj, pos, vel, is_bolt) in list {
        let b = pos.0;
        let a = b - vel.map_or(Vec2::ZERO, |v| v.0) * dt;
        let mut t_hit = closed.iter().filter_map(|(c, h)| segment_box_entry(a, b, *c, *h)).fold(f32::INFINITY, f32::min);
        // 0 = wall, 1 = armour, 2 = reactor.
        let mut what = 0;
        if !is_bolt {
            for (w, wp, mut hp) in &mut wardens {
                if let Some(t) = segment_circle_entry(a, b, wp.0, WARDEN_R + SHOT_SLACK) {
                    if t < t_hit {
                        t_hit = t;
                        let entry = a + (b - a) * t;
                        let n = (entry - wp.0).normalize_or_zero();
                        if n.dot(Vec2::from_angle(w.facing)) < REAR_DOT {
                            hp.hp = (hp.hp - proj.damage.max(1)).max(0);
                            what = 2;
                            info!("heist: Warden reactor hit ({}/{})", hp.hp, hp.max);
                        } else {
                            what = 1;
                        }
                    }
                }
            }
        }
        if t_hit.is_finite() {
            match what {
                0 => state.wall_hits += 1,
                1 => state.armour_hits += 1,
                _ => state.reactor_hits += 1,
            }
            commands.entity(e).sim_despawn();
        }
    }
}

#[allow(clippy::type_complexity)]
fn tick_sentries(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut state: ResMut<HeistState>,
    assets: Res<HeistAssets>,
    walls: Query<&HeistWall>,
    ships: Query<(&Ship, &Position)>,
    mut sentries: Query<(&mut Sentry, &Position, &BossHealth)>,
) {
    let dt = time.delta_secs();
    state.elapsed += dt;
    if state.alarm {
        state.alarm_t += dt;
    }
    let wall_list: Vec<HeistWall> = walls.iter().cloned().collect();
    let ships_v = sorted_ships(&ships);
    for (mut s, pos, hp) in &mut sentries {
        if hp.hp < s.last_hp {
            state.raise("a sentry was shot");
        }
        s.last_hp = hp.hp;
        s.look = s.base + SWEEP * (state.elapsed * SWEEP_SPEED + s.phase).sin();
        s.fire_cd = (s.fire_cd - dt).max(0.0);
        let mut target: Option<(f32, Vec2)> = None;
        for (_, sp) in &ships_v {
            let to = *sp - pos.0;
            let d = to.length();
            if d > SIGHT_RANGE || d < 1.0 || !line_of_sight(pos.0, *sp, &wall_list) {
                continue;
            }
            if wrap_pi(to.y.atan2(to.x) - s.look).abs() <= HALF_FOV {
                state.raise("spotted by a sentry");
            }
            if state.alarm && target.is_none_or(|t| d < t.0) {
                target = Some((d, *sp));
            }
        }
        if let Some((_, tp)) = target {
            let dir = (tp - pos.0).normalize_or_zero();
            s.look = dir.y.atan2(dir.x);
            if s.fire_cd <= 0.0 {
                s.fire_cd = SENTRY_FIRE_INTERVAL;
                spawn_bolt(&mut commands, &assets, pos.0 + dir * 30.0, dir);
            }
        }
    }
}

fn tick_tripwires(mut state: ResMut<HeistState>, walls: Query<(&HeistWall, &CollidingEntities)>, ships: Query<(), With<Ship>>) {
    if state.alarm {
        return;
    }
    for (w, touching) in &walls {
        if w.kind == WallKind::Tripwire && touching.iter().any(|e| ships.get(*e).is_ok()) {
            state.raise("tripwire touched");
            return;
        }
    }
}

/// Job 1: hold the junction to open the vault door and the hatch.
fn tick_junction(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut state: ResMut<HeistState>,
    ships: Query<&Position, With<Ship>>,
    mut walls: Query<(Entity, &mut HeistWall)>,
) {
    if state.sliced {
        return;
    }
    let dt = time.delta_secs();
    if ships.iter().any(|p| (p.0 - JUNCTION_POS).length() <= JUNCTION_RADIUS) {
        state.slice_hold += dt;
    } else {
        state.slice_hold = (state.slice_hold - dt * 0.5).max(0.0);
    }
    if state.slice_hold >= SLICE_HOLD {
        state.sliced = true;
        for (e, mut w) in &mut walls {
            if w.kind == WallKind::Door {
                w.open = true;
                commands.entity(e).insert(ColliderDisabled); // `update_door_visual` slides it open
            }
        }
        info!("heist: junction sliced, vault door open");
    }
}

/// Job 2: the Warden turns (slowly) towards the closest ship it can see
/// and fires when lined up. Its reactor takes damage in `block_shots`.
#[allow(clippy::type_complexity)]
fn tick_warden(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut state: ResMut<HeistState>,
    assets: Res<HeistAssets>,
    walls: Query<&HeistWall>,
    ships: Query<(&Ship, &Position)>,
    mut wardens: Query<(Entity, &mut Warden, &Position, &mut Rotation, &BossHealth)>,
) {
    let dt = time.delta_secs();
    // However it went (armour logic below, or a hitscan weapon elsewhere
    // emptying its health), no Warden left means the vault is cracked.
    if wardens.is_empty() && !state.warden_down && state.elapsed > 0.5 {
        state.warden_down = true;
        info!("heist: Warden destroyed, payload unlocked");
    }
    let wall_list: Vec<HeistWall> = walls.iter().cloned().collect();
    let ships_v = sorted_ships(&ships);
    for (e, mut w, pos, mut rot, hp) in &mut wardens {
        if hp.hp <= 0 {
            commands.entity(e).sim_despawn();
            continue;
        }
        w.fire_cd = (w.fire_cd - dt).max(0.0);
        let target = ships_v
            .iter()
            .map(|(_, p)| ((*p - pos.0).length(), *p))
            .filter(|(d, p)| *d <= WARDEN_RANGE && line_of_sight(pos.0, *p, &wall_list))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, tp)) = target {
            let to = tp - pos.0;
            let want = to.y.atan2(to.x);
            let err = wrap_pi(want - w.facing);
            w.facing = wrap_pi(w.facing + err.clamp(-WARDEN_TURN * dt, WARDEN_TURN * dt));
            if err.abs() < 0.3 && w.fire_cd <= 0.0 {
                w.fire_cd = WARDEN_FIRE_INTERVAL;
                let dir = Vec2::from_angle(w.facing);
                spawn_bolt(&mut commands, &assets, pos.0 + dir * (WARDEN_R + 14.0), dir);
            }
        }
        *rot = Rotation::radians(w.facing - FRAC_PI_2);
    }
}

/// Job 3: tow the payload to the gate. Lifting it raises the alarm; the
/// carrier is slowed; if it dies the payload drops where it was.
#[allow(clippy::type_complexity)]
fn tick_payload(
    mut state: ResMut<HeistState>,
    mut ships: Query<(&Ship, &Position, &mut LinearVelocity)>,
    mut payloads: Query<(&mut Payload, &mut Position, &mut Transform), Without<Ship>>,
) {
    if !state.warden_down {
        return;
    }
    let mut ships_v: Vec<(usize, Vec2)> = ships.iter().map(|(s, p, _)| (s.player_slot, p.0)).collect();
    ships_v.sort_by_key(|s| s.0);
    for (mut pl, mut pos, mut tf) in &mut payloads {
        if let Some(slot) = pl.carrier {
            if !ships_v.iter().any(|(s, _)| *s == slot) {
                pl.carrier = None;
                info!("heist: carrier lost, payload dropped");
            }
        }
        if pl.carrier.is_none() {
            if let Some((slot, _)) = ships_v.iter().find(|(_, p)| (*p - pos.0).length() <= PICKUP_R) {
                pl.carrier = Some(*slot);
                if !state.lifted {
                    state.lifted = true;
                    info!("heist: payload lifted by P{}", slot + 1);
                }
                state.raise("payload lifted");
            }
        }
        if let Some(slot) = pl.carrier {
            if let Some((_, sp)) = ships_v.iter().find(|(s, _)| *s == slot) {
                let to = pos.0 - *sp;
                if to.length() > TOW_DIST {
                    pos.0 = *sp + to.normalize() * TOW_DIST;
                }
            }
            for (s, _, mut v) in &mut ships {
                if s.player_slot == slot && v.0.length() > CARRY_SPEED {
                    v.0 = v.0.normalize() * CARRY_SPEED;
                }
            }
        }
        tf.translation.x = pos.0.x;
        tf.translation.y = pos.0.y;
        if !state.delivered && (pos.0 - EXIT_POS).length() <= EXIT_RADIUS - 20.0 {
            state.delivered = true;
        }
    }
}

fn tick_alarm_waves(time: Res<Time<Physics>>, mut commands: Commands, mut state: ResMut<HeistState>, assets: Res<HeistAssets>, drones: Query<(), With<Drone>>) {
    if !state.alarm {
        return;
    }
    state.wave_cd -= time.delta_secs();
    if state.wave_cd > 0.0 {
        return;
    }
    state.wave_cd = if state.lifted { HAUL_WAVE_EVERY } else { WAVE_EVERY };
    let n = drones.iter().count();
    // Two hatches outside the station's southern corners.
    let hatches = [(Vec2::new(-STATION_HW - 120.0, STATION_S - 40.0), -FRAC_PI_2), (Vec2::new(STATION_HW + 120.0, STATION_S - 40.0), -FRAC_PI_2)];
    for (p, heading) in hatches.into_iter().take(MAX_DRONES.saturating_sub(n)) {
        commands.spawn((
            BossPart,
            Drone { heading, fire_cd: DRONE_FIRE_INTERVAL },
            BossHealth { hp: DRONE_HP, max: DRONE_HP },
            Sprite { image: assets.drone.clone(), custom_size: Some(Vec2::splat(40.0)), ..default() },
            Transform::from_translation(p.extend(0.3)),
            RigidBody::Kinematic,
            Collider::circle(DRONE_R),
            boss_part_layers(),
            Position(p),
            Rotation::radians(heading - FRAC_PI_2),
            LinearVelocity(Vec2::ZERO),
        ));
    }
}

/// Interceptors chase the payload carrier if there is one, else the
/// nearest ship. Kinematic bodies ignore walls, so they slide along them
/// here instead of flying through.
#[allow(clippy::type_complexity)]
fn tick_drones(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<HeistAssets>,
    walls: Query<&HeistWall>,
    ships: Query<(&Ship, &Position)>,
    payloads: Query<&Payload>,
    mut drones: Query<(&mut Drone, &Position, &mut LinearVelocity, &mut Rotation), Without<Ship>>,
) {
    let dt = time.delta_secs();
    let wall_list: Vec<HeistWall> = walls.iter().cloned().collect();
    let ships_v = sorted_ships(&ships);
    let carrier = payloads.iter().find_map(|p| p.carrier);
    let carrier_pos = carrier.and_then(|c| ships_v.iter().find(|(s, _)| *s == c).map(|(_, p)| *p));
    for (mut d, pos, mut vel, mut rot) in &mut drones {
        let target = carrier_pos.or_else(|| {
            ships_v
                .iter()
                .map(|(_, p)| ((*p - pos.0).length(), *p))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, p)| p)
        });
        let Some(tp) = target else {
            vel.0 = Vec2::ZERO;
            continue;
        };
        let to = tp - pos.0;
        let want = to.y.atan2(to.x);
        let da = wrap_pi(want - d.heading).clamp(-DRONE_TURN * dt, DRONE_TURN * dt);
        d.heading = wrap_pi(d.heading + da);
        let dir = Vec2::from_angle(d.heading);
        let mut v = dir * DRONE_SPEED;
        // Slide along walls: drop the velocity component that would take
        // the drone into a (closed) wall next step.
        for w in wall_list.iter().filter(|w| w.blocks()) {
            let half = w.half + Vec2::splat(DRONE_R);
            let next = pos.0 + v * dt;
            let inside = |p: Vec2| (p - w.center).abs().cmple(half).all();
            if inside(next) {
                if !inside(Vec2::new(next.x, pos.0.y)) {
                    v.y = 0.0;
                } else if !inside(Vec2::new(pos.0.x, next.y)) {
                    v.x = 0.0;
                } else {
                    // Already inside (spawned or pushed in): back out.
                    v = (pos.0 - w.center).normalize_or_zero() * DRONE_SPEED;
                }
            }
        }
        vel.0 = v;
        *rot = Rotation::radians(d.heading - FRAC_PI_2);
        d.fire_cd -= dt;
        if d.fire_cd <= 0.0 && to.length() < DRONE_FIRE_RANGE && wrap_pi(want - d.heading).abs() < 0.5 && line_of_sight(pos.0, tp, &wall_list) {
            d.fire_cd = DRONE_FIRE_INTERVAL;
            spawn_bolt(&mut commands, &assets, pos.0 + dir * 22.0, dir);
        }
    }
}

fn detect_heist_outcome(
    state: Res<HeistState>,
    ships: Query<&Position, With<Ship>>,
    mut outcome: ResMut<MatchOutcome>,
    mut phase: ResMut<MatchPhase>,
) {
    if *phase == MatchPhase::PostMatch || state.elapsed < 0.5 {
        return;
    }
    if ships.is_empty() {
        outcome.boss_victory = Some(false);
        *phase = MatchPhase::PostMatch;
        info!("heist: DEFEAT — crew lost");
        return;
    }
    if state.delivered {
        outcome.boss_victory = Some(true);
        *phase = MatchPhase::PostMatch;
        info!("heist: VICTORY — payload delivered at {:.1}s{}", state.elapsed, if state.alarm_cause == "payload lifted" { " (undetected until the lift)" } else { "" });
    }
}

// ------------------------------------------------------------------
// Visuals
// ------------------------------------------------------------------

/// Rebuild each sentry's sight cone as a fan of rays that stop at the
/// first wall, so what you see is exactly what the sentry can see.
fn update_sentry_visuals(
    state: Res<HeistState>,
    assets: Res<HeistAssets>,
    walls: Query<&HeistWall>,
    sentries: Query<(&Sentry, &Position, &Children)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut cones: Query<(&Mesh2d, &mut MeshMaterial2d<ColorMaterial>), With<SentryCone>>,
    mut heads: Query<&mut Transform, With<SentryHead>>,
) {
    const RAYS: usize = 32;
    let wall_list: Vec<HeistWall> = walls.iter().filter(|w| w.blocks()).cloned().collect();
    for (s, pos, children) in &sentries {
        for c in children.iter() {
            if let Ok(mut t) = heads.get_mut(c) {
                t.rotation = Quat::from_rotation_z(s.look - FRAC_PI_2);
            }
            if let Ok((mesh2d, mut m)) = cones.get_mut(c) {
                if let Some(mesh) = meshes.get_mut(&mesh2d.0) {
                    let mut pts: Vec<[f32; 3]> = vec![[0.0, 0.0, 0.0]];
                    // Fades with range, but stays visible to its far edge.
                    let mut cols: Vec<[f32; 4]> = vec![[1.0; 4]];
                    for i in 0..=RAYS {
                        let a = s.look - HALF_FOV + 2.0 * HALF_FOV * i as f32 / RAYS as f32;
                        let far = pos.0 + Vec2::from_angle(a) * SIGHT_RANGE;
                        let t = wall_list
                            .iter()
                            .filter_map(|w| segment_box_entry(pos.0, far, w.center, w.half))
                            .fold(1.0f32, f32::min);
                        let p = Vec2::from_angle(a) * SIGHT_RANGE * t;
                        pts.push([p.x, p.y, 0.0]);
                        cols.push([1.0, 1.0, 1.0, 1.0 - 0.75 * t]);
                    }
                    let n = pts.len();
                    let idx: Vec<u32> = (1..(n as u32 - 1)).flat_map(|i| [0, i, i + 1]).collect();
                    let uvs: Vec<[f32; 2]> = vec![[0.0, 0.0]; n];
                    let normals: Vec<[f32; 3]> = vec![[0.0, 0.0, 1.0]; n];
                    *mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::default())
                        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pts)
                        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
                        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
                        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, cols)
                        .with_inserted_indices(bevy::mesh::Indices::U32(idx));
                }
                let want = if state.alarm { &assets.cone_alarm } else { &assets.cone_quiet };
                if m.0 != *want {
                    m.0 = want.clone();
                }
            }
        }
    }
}

fn set_image(sprite: &mut Mut<Sprite>, want: &Handle<Image>) {
    if sprite.image != *want {
        sprite.image = want.clone();
    }
}

fn update_junction_visual(
    state: Res<HeistState>,
    assets: Res<HeistAssets>,
    mut fills: Query<&mut Transform, With<JunctionFill>>,
    mut cores: Query<&mut Sprite, With<JunctionCore>>,
) {
    // The disc fills while the junction is held; the lit core replaces it.
    let k = if state.sliced { 0.0 } else { (state.slice_hold / SLICE_HOLD).clamp(0.0, 1.0) };
    for mut t in &mut fills {
        t.scale = Vec3::splat(k);
    }
    if state.sliced {
        for mut s in &mut cores {
            set_image(&mut s, &assets.core_powered);
        }
    }
}

fn update_payload_visual(state: Res<HeistState>, assets: Res<HeistAssets>, mut q: Query<&mut Sprite, With<Payload>>) {
    let want = if state.warden_down { &assets.payload_free } else { &assets.payload_locked };
    for mut s in &mut q {
        set_image(&mut s, want);
        // Once lifted, only the box travels: crop off the floor clamps.
        if state.lifted && s.rect.is_none() {
            let c = PAYLOAD_ART * 0.5;
            s.rect = Some(Rect::from_center_half_size(Vec2::splat(c * 2.0), Vec2::splat(PAYLOAD_BOX)));
            s.custom_size = Some(Vec2::splat(PAYLOAD_BOX));
        }
    }
}

fn update_exit_visual(state: Res<HeistState>, assets: Res<HeistAssets>, mut q: Query<&mut Sprite, With<ExitGate>>) {
    let want = if state.lifted { &assets.exit_open } else { &assets.exit_closed };
    for mut s in &mut q {
        set_image(&mut s, want);
    }
}

/// Slide the leaves of an open door into the walls beside it.
fn update_door_visual(time: Res<Time>, walls: Query<(&HeistWall, &Children)>, mut leaves: Query<(&mut DoorLeaf, &mut Transform)>) {
    for (w, children) in &walls {
        for c in children.iter() {
            let Ok((mut leaf, mut t)) = leaves.get_mut(c) else { continue };
            let step = time.delta_secs() / 0.9;
            leaf.slid = (leaf.slid + if w.open { step } else { -step }).clamp(0.0, 1.0);
            let k = leaf.slid * leaf.slid * (3.0 - 2.0 * leaf.slid);
            t.translation.x = leaf.side * leaf.width * (0.5 + k);
        }
    }
}

/// Put the hull and floors at the arena image nearest the camera, like the
/// walls, and slide the background layers.
#[allow(clippy::type_complexity)]
fn place_heist_decor(
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    mut decor: Query<(&HeistDecor, &mut Transform), (Without<crate::starfield::PrimaryCamera>, Without<HeistBackdrop>)>,
    mut layers: Query<(&HeistBackdrop, &mut Transform), Without<crate::starfield::PrimaryCamera>>,
) {
    let Ok(cam) = camera.single() else { return };
    let focus = cam.translation.truncate();
    for (d, mut t) in &mut decor {
        let p = crate::physics::nearest_image(d.0, focus);
        t.translation = p.extend(t.translation.z);
    }
    for (b, mut t) in &mut layers {
        let off = b.anchor - focus * b.depth;
        let p = focus + off - b.tile * (off / b.tile).round();
        t.translation = p.extend(t.translation.z);
    }
}

fn update_heist_hud(state: Res<HeistState>, phase: Res<MatchPhase>, mut q: Query<&mut Text, With<HeistHud>>) {
    let status = if state.alarm { format!("ALARM! ({})", state.alarm_cause) } else { "undetected".to_string() };
    let mark = |done: bool, current: bool| if done { "[x]" } else if current { "[>]" } else { "[ ]" };
    let slice = if state.sliced {
        "SLICE  junction cut: vault door open".to_string()
    } else {
        format!("SLICE  thread the red conduit, hold the junction ({:.0}%)", 100.0 * state.slice_hold / SLICE_HOLD)
    };
    let line = if *phase == MatchPhase::PostMatch {
        if state.delivered && state.alarm_cause == "payload lifted" { "Clean job: undetected until the lift".to_string() } else { String::new() }
    } else {
        format!(
            "STARBASE VAULT  ·  {status}\n{} {slice}\n{} CRACK  the Warden: armour in front, hit the reactor on its back\n{} HAUL   tow the payload to the jump gate (the carrier is slowed)",
            mark(state.sliced, !state.sliced),
            mark(state.warden_down, state.sliced && !state.warden_down),
            mark(state.delivered, state.warden_down),
        )
    };
    for mut t in &mut q {
        if t.0 != line {
            t.0 = line.clone();
        }
    }
}

// ------------------------------------------------------------------
// Test autopilot (`?heisttest=N`): flies slot 0 along a scripted route
// (and keeps it alive), so a browser run can check the mission logic end
// to end from the log lines. Not used in normal play. It is simulation
// state (rolled back), so it also works under SyncTest and online.
//   1 = full job: thread the conduit, slice, circle the Warden firing at
//       it until it falls, tow the payload out to the gate.
//   2 = fly into a sentry's sweep: should be spotted.
//   3 = slice, then sit in front of the Warden firing: the armour should
//       stop every shot (logs the Warden's HP at the end).
// ------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Step {
    goal: Vec2,
    wait: f32,
    /// Face this point and hold fire while on this step.
    fire_at: Option<Vec2>,
    /// On arrival, if the Warden still stands, jump back to this step.
    loop_to: Option<usize>,
}

#[derive(Resource, Debug, Clone, Default)]
pub struct HeistAutopilot {
    route: Vec<Step>,
    i: usize,
    wait: f32,
    reported: bool,
}

impl HeistAutopilot {
    fn from_url() -> Self {
        let mode = url_param("heisttest");
        let s = |x: f32, y: f32, wait: f32| Step { goal: Vec2::new(x, y), wait, fire_at: None, loop_to: None };
        let into_vault = vec![
            s(0.0, -260.0, 0.0), // conduit mouth
            s(0.0, 70.0, 0.0),
            s(TUNNEL_JOG, 70.0, 0.0),
            s(TUNNEL_JOG, 290.0, 0.0),
            s(JUNCTION_POS.x, JUNCTION_POS.y, SLICE_HOLD + 0.3), // slice
            s(HATCH_X, 500.0, 0.0),                               // out through the hatch
            s(0.0, 500.0, 0.0),
        ];
        let route = match mode.as_deref() {
            Some("1") => {
                let mut r = into_vault;
                r.push(s(0.0, 650.0, 0.0));
                // Circle the Warden faster than it can turn, firing at it.
                let start = r.len();
                for k in 0..8 {
                    let a = -FRAC_PI_2 + k as f32 * TAU / 8.0;
                    let mut st = s(WARDEN_POS.x + 220.0 * a.cos(), WARDEN_POS.y + 200.0 * a.sin(), 0.0);
                    st.fire_at = Some(WARDEN_POS);
                    r.push(st);
                }
                r.last_mut().unwrap().loop_to = Some(start);
                r.extend([
                    s(PAYLOAD_POS.x, PAYLOAD_POS.y, 0.3), // take the payload in tow
                    s(0.0, 700.0, 0.0),
                    s(0.0, 480.0, 0.0),
                    s(-DOOR_X, 480.0, 0.0),
                    s(-DOOR_X, 80.0, 0.0),
                    s(-300.0, -500.0, 0.0),
                    s(EXIT_POS.x, EXIT_POS.y, 6.0),
                ]);
                r
            }
            Some("2") => vec![s(-DOOR_X, 100.0, 0.0), s(-DOOR_X, 300.0, 0.0), s(-420.0, 480.0, 8.0)],
            Some("3") => {
                let mut r = into_vault;
                r.push(s(0.0, 660.0, 0.0));
                let mut st = s(0.0, 640.0, 8.0);
                st.fire_at = Some(WARDEN_POS);
                r.push(st);
                r
            }
            _ => Vec::new(),
        };
        Self { route, ..default() }
    }
}

#[allow(clippy::type_complexity)]
fn heist_autopilot(
    mut ap: ResMut<HeistAutopilot>,
    time: Res<Time<Physics>>,
    state: Res<HeistState>,
    mut inputs: ResMut<crate::input::SlotInputs>,
    wardens: Query<&BossHealth, With<Warden>>,
    mut ships: Query<(&Ship, &mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut crate::ship::Crew)>,
) {
    if ap.i >= ap.route.len() {
        if !ap.route.is_empty() && !ap.reported {
            ap.reported = true;
            let hp = wardens.iter().next().map_or(0, |h| h.hp);
            info!(
                "heist: autotest done (Warden hp {hp}/{WARDEN_HP}, sliced={}, warden_down={}, lifted={}, shots stopped: walls={} armour={} reactor={})",
                state.sliced, state.warden_down, state.lifted, state.wall_hits, state.armour_hits, state.reactor_hits
            );
        }
        return;
    }
    let dt = time.delta_secs();
    let step = ap.route[ap.i];
    if (state.elapsed * 64.0).round() as u32 % 320 == 0 {
        info!(
            "heist: autotest step {}/{} walls={} armour={} reactor={}",
            ap.i, ap.route.len(), state.wall_hits, state.armour_hits, state.reactor_hits
        );
    }
    for (s, mut p, mut rot, mut v, mut av, mut crew) in &mut ships {
        if s.player_slot != 0 {
            continue;
        }
        crew.current = crew.max;
        v.0 = Vec2::ZERO;
        av.0 = 0.0;
        // Ignore the player's own inputs; fire when the step says so.
        inputs.held[0] = default();
        inputs.just_pressed[0] = default();
        if let Some(at) = step.fire_at {
            let d = at - p.0;
            *rot = Rotation::radians(d.y.atan2(d.x) - FRAC_PI_2);
            inputs.held[0].buttons = crate::input::INPUT_FIRE;
        }
        let to = step.goal - p.0;
        let speed = if state.lifted { CARRY_SPEED * 1.5 } else { 520.0 };
        let stride = speed * dt;
        if to.length() > stride {
            p.0 += to.normalize() * stride;
        } else {
            p.0 = step.goal;
            ap.wait += dt;
            if ap.wait >= step.wait {
                ap.wait = 0.0;
                ap.i = match step.loop_to {
                    Some(back) if !state.warden_down => back,
                    _ => ap.i + 1,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slab_test() {
        let c = Vec2::new(0.0, 0.0);
        let h = Vec2::new(10.0, 10.0);
        assert!(segment_hits_box(Vec2::new(-20.0, 0.0), Vec2::new(20.0, 0.0), c, h));
        assert!(!segment_hits_box(Vec2::new(-20.0, 15.0), Vec2::new(20.0, 15.0), c, h));
        assert!(!segment_hits_box(Vec2::new(-20.0, 0.0), Vec2::new(-15.0, 0.0), c, h));
    }

    #[test]
    fn circle_entry() {
        let t = segment_circle_entry(Vec2::new(-20.0, 0.0), Vec2::new(20.0, 0.0), Vec2::ZERO, 10.0).unwrap();
        assert!((t - 0.25).abs() < 1e-4);
        assert!(segment_circle_entry(Vec2::new(-20.0, 15.0), Vec2::new(20.0, 15.0), Vec2::ZERO, 10.0).is_none());
        assert_eq!(segment_circle_entry(Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::ZERO, 10.0), Some(0.0));
    }

    #[test]
    fn layout_sane() {
        let w = walls();
        assert!(w.iter().filter(|w| w.kind == WallKind::Tripwire).count() == 6);
        assert!(w.iter().filter(|w| w.kind == WallKind::Door).count() == 2);
        // Key points are not inside any wall.
        for p in [JUNCTION_POS, WARDEN_POS, PAYLOAD_POS, Vec2::new(0.0, 70.0), Vec2::new(TUNNEL_JOG, 290.0), Vec2::new(HATCH_X, 500.0), Vec2::new(-DOOR_X, 480.0), Vec2::new(-DOOR_X, 200.0)] {
            assert!(!w.iter().any(|w| (p - w.center).abs().cmple(w.half).all()), "{p} inside a wall");
        }
        // The junction is sealed off from the courtyard until sliced.
        assert!(!line_of_sight(JUNCTION_POS, Vec2::new(HATCH_X, 500.0), &w));
    }
}
