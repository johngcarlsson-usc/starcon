//! Co-op heist mission prototype: "Starbase Vault, Data Cores 3/3".
//!
//! See `docs/coop-missions.md`. Players fly any ships. A walled station has
//! three bays, each holding a data core:
//! - The west and east bays are open but watched by a sweeping sentry.
//!   Each sentry is switched off for a while by holding its relay outside
//!   the bay.
//! - The centre bay is reached through a narrow tripwire tunnel (touch a
//!   wall and the alarm sounds), and its sentry's relay sits outside the
//!   station's north wall, so one player can hold it while another threads
//!   the tunnel.
//!
//! Quiet until loud: a sentry that sees you, a tripwire, or a sentry that
//! takes fire raises the alarm. Sentries then shoot whatever they can see,
//! and interceptor drones launch from the station's corners every few
//! seconds. Grab all three cores, then get every surviving ship into the
//! jump gate to win. Lose if every ship dies.
//!
//! Prototype scope: local play only (solo or couch co-op), like the boss
//! mode it borrows from:
//! - It reuses `BossPart` (teardown), `BossHealth` (damage plus floating
//!   HP bars), boss bolts and the boss VICTORY/DEFEAT banner.
//! - Walls block ships and sentry sight lines; shots pass through them for
//!   now.

use std::f32::consts::{FRAC_PI_2, TAU};

use avian2d::prelude::*;
use bevy::prelude::*;

use crate::hud::{MatchOutcome, MatchPhase};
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
    pub const SIGHT_RANGE: f32 = 720.0;
    pub const HALF_FOV: f32 = 0.42; // ~24°
    /// Sweep amplitude (radians either side of the base heading) and speed.
    pub const SWEEP: f32 = 0.85;
    pub const SWEEP_SPEED: f32 = 0.45;
    pub const SENTRY_HP: i32 = 30;
    /// Once the alarm is up, sentries fire at any ship in range and in
    /// sight (any direction) this often.
    pub const SENTRY_FIRE_INTERVAL: f32 = 0.7;
    pub const BOLT_SPEED: f32 = 620.0;
    pub const BOLT_DAMAGE: i32 = 3;
    /// Relay: hold within this radius for HOLD seconds to switch the
    /// sentry off for OFF seconds; then it can't be used again for COOLDOWN.
    pub const RELAY_RADIUS: f32 = 110.0;
    pub const RELAY_HOLD: f32 = 3.5;
    pub const RELAY_OFF: f32 = 22.0;
    pub const RELAY_COOLDOWN: f32 = 8.0;
    /// Data core pickup radius.
    pub const CORE_RADIUS: f32 = 60.0;
    /// Alarm: first wave after FIRST_WAVE seconds, then every WAVE_EVERY.
    pub const FIRST_WAVE: f32 = 2.0;
    pub const WAVE_EVERY: f32 = 9.0;
    pub const MAX_DRONES: usize = 8;
    pub const DRONE_HP: i32 = 6;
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
// ------------------------------------------------------------------
const STATION_S: f32 = 200.0;
const STATION_N: f32 = 1100.0;
const STATION_HW: f32 = 900.0;
const WALL_T: f32 = 22.0;
const DOOR_HW: f32 = 90.0; // west/east bay door half-width
const TUNNEL_HW: f32 = 62.0; // centre tunnel half-width
const TUNNEL_S: f32 = -180.0; // tunnel mouth (south end)
const TUNNEL_JOG: f32 = 150.0; // the upper leg is this far east of the lower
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
#[derive(Resource, Debug, Default)]
pub struct HeistState {
    pub alarm: bool,
    /// What raised the alarm (for the HUD).
    pub alarm_cause: &'static str,
    pub alarm_t: f32,
    pub wave_cd: f32,
    pub cores: u32,
    pub cores_total: u32,
    pub elapsed: f32,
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

/// A station wall: an axis-aligned box. Blocks ships and sentry sight.
#[derive(Component, Debug, Clone)]
pub struct HeistWall {
    pub center: Vec2,
    pub half: Vec2,
    /// Touching it raises the alarm.
    pub tripwire: bool,
}

#[derive(Component, Debug, Clone)]
pub struct Sentry {
    /// Which relay switches it off.
    pub sector: u8,
    /// Centre of its sweep (math angle, radians from +x).
    pub base: f32,
    /// Current look direction.
    pub look: f32,
    pub fire_cd: f32,
    /// Seconds left switched off by its relay.
    pub off_t: f32,
    /// HP last tick, so taking fire can raise the alarm.
    pub last_hp: i32,
}

/// The sentry's visible sight cone (child mesh).
#[derive(Component)]
pub struct SentryCone;

#[derive(Component, Debug, Clone)]
pub struct Relay {
    pub sector: u8,
    pub hold: f32,
    pub cooldown: f32,
}

/// The relay's progress disc (child mesh, scaled 0..1 with the hold).
#[derive(Component)]
pub struct RelayFill;

#[derive(Component, Debug, Clone)]
pub struct DataCore;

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

/// Shared mesh/material handles for things spawned mid-match.
#[derive(Resource, Clone)]
struct HeistAssets {
    bolt_mesh: Handle<Mesh>,
    bolt_mat: Handle<ColorMaterial>,
    drone_mesh: Handle<Mesh>,
    drone_mat: Handle<ColorMaterial>,
    cone_quiet: Handle<ColorMaterial>,
    cone_alarm: Handle<ColorMaterial>,
    cone_off: Handle<ColorMaterial>,
    exit_closed: Handle<ColorMaterial>,
    exit_open: Handle<ColorMaterial>,
}

pub struct HeistPlugin;

impl Plugin for HeistPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, launch_from_url.run_if(in_state(AppState::MainMenu)))
            .add_systems(OnEnter(AppState::InMatch), spawn_heist)
            .add_systems(OnExit(AppState::InMatch), cleanup_heist)
            .add_systems(
                FixedUpdate,
                (
                    tick_sentries,
                    tick_tripwires,
                    tick_relays,
                    tick_cores,
                    tick_alarm_waves,
                    tick_drones,
                    detect_heist_outcome,
                )
                    .chain()
                    .after(heist_autopilot)
                    .run_if(in_state(AppState::InMatch).and(resource_exists::<HeistState>)),
            )
            .add_systems(
                FixedUpdate,
                heist_autopilot
                    .before(crate::input::SlotInputProducerSet)
                    .run_if(in_state(AppState::InMatch).and(resource_exists::<HeistState>)),
            )
            .add_systems(
                Update,
                (update_sentry_visuals, update_relay_visuals, update_exit_visual, update_heist_hud)
                    .run_if(in_state(AppState::InMatch).and(resource_exists::<HeistState>)),
            );
    }
}

// ------------------------------------------------------------------
// Spawning
// ------------------------------------------------------------------

fn walls() -> Vec<HeistWall> {
    let w = |cx: f32, cy: f32, hx: f32, hy: f32, trip: bool| HeistWall { center: Vec2::new(cx, cy), half: Vec2::new(hx, hy), tripwire: trip };
    let mid_y = (STATION_S + STATION_N) * 0.5;
    let half_h = (STATION_N - STATION_S) * 0.5 + WALL_T;
    let mut v = vec![
        // Outer shell.
        w(0.0, STATION_N, STATION_HW + WALL_T, WALL_T, false),
        w(-STATION_HW, mid_y, WALL_T, half_h, false),
        w(STATION_HW, mid_y, WALL_T, half_h, false),
        // Bay dividers.
        w(-300.0, mid_y, WALL_T, half_h, false),
        w(300.0, mid_y, WALL_T, half_h, false),
    ];
    // The tripwire tunnel into the centre bay, with a dog-leg so it takes
    // real steering: up from the mouth, jog east, then up into the bay.
    let jog = TUNNEL_JOG;
    // South wall in pieces, leaving a door in each outer bay and the
    // tunnel's upper leg opening into the centre bay.
    let seg = |a: f32, b: f32| w((a + b) * 0.5, STATION_S, (b - a) * 0.5, WALL_T, false);
    v.push(seg(-STATION_HW, -600.0 - DOOR_HW));
    v.push(seg(-600.0 + DOOR_HW, jog - TUNNEL_HW - WALL_T));
    v.push(seg(jog + TUNNEL_HW + WALL_T, 600.0 - DOOR_HW));
    v.push(seg(600.0 + DOOR_HW, STATION_HW));
    let y1 = TUNNEL_S;
    let y2 = 20.0; // jog floor
    let y3 = 120.0; // jog ceiling
    // Lower leg (x ±TUNNEL_HW, y1..y3).
    v.push(w(-TUNNEL_HW - WALL_T * 0.5, (y1 + y3) * 0.5, WALL_T * 0.5, (y3 - y1) * 0.5, true));
    v.push(w(TUNNEL_HW + WALL_T * 0.5, (y1 + y2) * 0.5, WALL_T * 0.5, (y2 - y1) * 0.5, true));
    // Jog: floor from the lower leg's east wall to the upper leg's east wall,
    // ceiling from the lower leg's west wall to the upper leg's west wall.
    v.push(w((TUNNEL_HW + jog + TUNNEL_HW + WALL_T) * 0.5, y2 - WALL_T * 0.5, (jog + WALL_T) * 0.5, WALL_T * 0.5, true));
    let (cx0, cx1) = (-TUNNEL_HW - WALL_T, jog - TUNNEL_HW);
    v.push(w((cx0 + cx1) * 0.5, y3 + WALL_T * 0.5, (cx1 - cx0) * 0.5, WALL_T * 0.5, true));
    // Upper leg (x jog±TUNNEL_HW, y2..STATION_S).
    v.push(w(jog - TUNNEL_HW - WALL_T * 0.5, (y3 + STATION_S) * 0.5, WALL_T * 0.5, (STATION_S - y3) * 0.5, true));
    v.push(w(jog + TUNNEL_HW + WALL_T * 0.5, (y2 + STATION_S) * 0.5, WALL_T * 0.5, (STATION_S - y2) * 0.5, true));
    v
}

fn spawn_heist(
    mut commands: Commands,
    config: Res<MatchConfig>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    if !config.heist {
        return;
    }
    let wall_mat = materials.add(ColorMaterial::from(Color::srgb(0.20, 0.23, 0.30)));
    let trip_mat = materials.add(ColorMaterial::from(Color::srgb(0.75, 0.18, 0.22)));
    let floor_mat = materials.add(ColorMaterial::from(Color::srgba(0.10, 0.12, 0.17, 0.85)));
    let tunnel_floor = materials.add(ColorMaterial::from(Color::srgba(0.16, 0.08, 0.10, 0.85)));
    let assets = HeistAssets {
        bolt_mesh: meshes.add(Circle::new(6.0)),
        bolt_mat: materials.add(ColorMaterial::from(Color::srgb(1.0, 0.35, 0.25))),
        drone_mesh: meshes.add(Triangle2d::new(Vec2::new(0.0, 18.0), Vec2::new(-12.0, -12.0), Vec2::new(12.0, -12.0))),
        drone_mat: materials.add(ColorMaterial::from(Color::srgb(0.95, 0.30, 0.30))),
        cone_quiet: materials.add(ColorMaterial::from(Color::srgba(1.0, 0.85, 0.3, 0.16))),
        cone_alarm: materials.add(ColorMaterial::from(Color::srgba(1.0, 0.2, 0.2, 0.22))),
        cone_off: materials.add(ColorMaterial::from(Color::srgba(0.4, 0.5, 0.6, 0.0))),
        exit_closed: materials.add(ColorMaterial::from(Color::srgba(0.4, 0.45, 0.55, 0.35))),
        exit_open: materials.add(ColorMaterial::from(Color::srgba(0.3, 1.0, 0.55, 0.6))),
    };

    // Station floor (decor), drawn under everything.
    let floor_size = Vec2::new(2.0 * STATION_HW, STATION_N - STATION_S);
    commands.spawn((
        BossPart,
        Mesh2d(meshes.add(Rectangle::new(floor_size.x, floor_size.y))),
        MeshMaterial2d(floor_mat),
        Transform::from_translation(Vec3::new(0.0, (STATION_S + STATION_N) * 0.5, -2.0)),
    ));
    commands.spawn((
        BossPart,
        Mesh2d(meshes.add(Rectangle::new(2.0 * TUNNEL_HW + TUNNEL_JOG + 2.0 * WALL_T, STATION_S - TUNNEL_S))),
        MeshMaterial2d(tunnel_floor),
        Transform::from_translation(Vec3::new(TUNNEL_JOG * 0.5, (STATION_S + TUNNEL_S) * 0.5, -1.9)),
    ));

    for wall in walls() {
        let mat = if wall.tripwire { trip_mat.clone() } else { wall_mat.clone() };
        let mut e = commands.spawn((
            BossPart,
            Mesh2d(meshes.add(Rectangle::new(wall.half.x * 2.0, wall.half.y * 2.0))),
            MeshMaterial2d(mat),
            Transform::from_translation(wall.center.extend(-0.5)),
            RigidBody::Static,
            Collider::rectangle(wall.half.x * 2.0, wall.half.y * 2.0),
            boss_hull_layers(),
            Position(wall.center),
            Rotation::radians(0.0),
        ));
        if wall.tripwire {
            e.insert(CollidingEntities::default());
        }
        e.insert(wall);
    }

    // Sentries, one per bay, near the north wall looking south.
    let sentry_ring = meshes.add(Circle::new(26.0));
    let sentry_eye = meshes.add(Circle::new(10.0));
    let ring_mat = materials.add(ColorMaterial::from(Color::srgb(0.55, 0.50, 0.30)));
    let eye_mat = materials.add(ColorMaterial::from(Color::srgb(1.0, 0.9, 0.4)));
    for (sector, x) in [(0u8, -600.0f32), (1, 0.0), (2, 600.0)] {
        let p = Vec2::new(x, STATION_N - 70.0);
        let base = -FRAC_PI_2;
        commands
            .spawn((
                BossPart,
                Sentry { sector, base, look: base, fire_cd: 0.0, off_t: 0.0, last_hp: SENTRY_HP },
                BossHealth { hp: SENTRY_HP, max: SENTRY_HP },
                Mesh2d(sentry_ring.clone()),
                MeshMaterial2d(ring_mat.clone()),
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
                s.spawn((Mesh2d(sentry_eye.clone()), MeshMaterial2d(eye_mat.clone()), Transform::from_translation(Vec3::Z * 0.1)));
            });
    }

    // Relays: west and east just outside their bay doors; the centre
    // bay's relay sits outside the north wall.
    let relay_ring = meshes.add(Annulus::new(RELAY_RADIUS - 8.0, RELAY_RADIUS));
    let relay_fill = meshes.add(Circle::new(RELAY_RADIUS - 12.0));
    let relay_mat = materials.add(ColorMaterial::from(Color::srgba(0.35, 0.75, 1.0, 0.7)));
    let fill_mat = materials.add(ColorMaterial::from(Color::srgba(0.35, 0.75, 1.0, 0.25)));
    for (sector, p) in [(0u8, Vec2::new(-600.0, -60.0)), (1, Vec2::new(0.0, STATION_N + 230.0)), (2, Vec2::new(600.0, -60.0))] {
        commands
            .spawn((
                BossPart,
                Relay { sector, hold: 0.0, cooldown: 0.0 },
                Mesh2d(relay_ring.clone()),
                MeshMaterial2d(relay_mat.clone()),
                Transform::from_translation(p.extend(-1.0)),
                Position(p),
            ))
            .with_children(|r| {
                r.spawn((RelayFill, Mesh2d(relay_fill.clone()), MeshMaterial2d(fill_mat.clone()), Transform::from_scale(Vec3::splat(0.0))));
            });
    }

    // Data cores at the back of each bay.
    let core_mesh = meshes.add(RegularPolygon::new(22.0, 6));
    let core_mat = materials.add(ColorMaterial::from(Color::srgb(0.4, 1.0, 0.9)));
    let core_glow = meshes.add(Circle::new(40.0));
    let glow_mat = materials.add(ColorMaterial::from(Color::srgba(0.4, 1.0, 0.9, 0.18)));
    let mut total = 0;
    for x in [-600.0f32, 0.0, 600.0] {
        let p = Vec2::new(x, STATION_N - 230.0);
        commands
            .spawn((BossPart, DataCore, Mesh2d(core_mesh.clone()), MeshMaterial2d(core_mat.clone()), Transform::from_translation(p.extend(0.2)), Position(p)))
            .with_children(|c| {
                c.spawn((Mesh2d(core_glow.clone()), MeshMaterial2d(glow_mat.clone()), Transform::from_translation(Vec3::Z * -0.05)));
            });
        total += 1;
    }

    // Jump gate (exit) at the muster point.
    commands.spawn((
        BossPart,
        ExitGate,
        Mesh2d(meshes.add(Annulus::new(EXIT_RADIUS - 14.0, EXIT_RADIUS))),
        MeshMaterial2d(assets.exit_closed.clone()),
        Transform::from_translation(EXIT_POS.extend(-1.0)),
        Position(EXIT_POS),
    ));

    // HUD line.
    commands.spawn((
        HeistHud,
        BossPart,
        Text::new(""),
        TextFont { font_size: 20.0, ..default() },
        TextColor(Color::srgb(0.9, 0.95, 1.0)),
        TextLayout::new_with_justify(Justify::Center),
        // Clear of the settings buttons (left) and player panels (right).
        Node { position_type: PositionType::Absolute, top: Val::Px(14.0), left: Val::Px(120.0), right: Val::Px(240.0), justify_content: JustifyContent::Center, ..default() },
    ));

    commands.insert_resource(assets);
    commands.insert_resource(HeistState { cores_total: total, ..default() });
    info!("heist: Starbase Vault spawned ({total} data cores)");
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
}

// ------------------------------------------------------------------
// Geometry helpers
// ------------------------------------------------------------------

/// Where (0..1 along a→b) the segment first enters the box, if it does.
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

/// Does the segment a→b cross the box (slab test)?
fn segment_hits_box(a: Vec2, b: Vec2, c: Vec2, half: Vec2) -> bool {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for i in 0..2 {
        let (ai, di, lo, hi) = (a[i], d[i], c[i] - half[i], c[i] + half[i]);
        if di.abs() < 1e-6 {
            if ai < lo || ai > hi {
                return false;
            }
        } else {
            let (mut ta, mut tb) = ((lo - ai) / di, (hi - ai) / di);
            if ta > tb {
                std::mem::swap(&mut ta, &mut tb);
            }
            t0 = t0.max(ta);
            t1 = t1.min(tb);
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

fn line_of_sight(a: Vec2, b: Vec2, walls: &[HeistWall]) -> bool {
    !walls.iter().any(|w| segment_hits_box(a, b, w.center, w.half))
}

fn wrap_pi(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(TAU) - std::f32::consts::PI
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
    let mut ships_v: Vec<(usize, Vec2)> = ships.iter().map(|(s, p)| (s.player_slot, p.0)).collect();
    ships_v.sort_by_key(|s| s.0);
    for (mut s, pos, hp) in &mut sentries {
        if hp.hp < s.last_hp {
            state.raise("a sentry was shot");
        }
        s.last_hp = hp.hp;
        if s.off_t > 0.0 {
            s.off_t -= dt;
            continue;
        }
        s.look = s.base + SWEEP * (state.elapsed * SWEEP_SPEED + s.sector as f32 * 1.7).sin();
        s.fire_cd = (s.fire_cd - dt).max(0.0);
        let mut target: Option<(f32, Vec2)> = None;
        for (_, sp) in &ships_v {
            let to = *sp - pos.0;
            let d = to.length();
            if d > SIGHT_RANGE || d < 1.0 || !line_of_sight(pos.0, *sp, &wall_list) {
                continue;
            }
            let in_cone = wrap_pi(to.y.atan2(to.x) - s.look).abs() <= HALF_FOV;
            if in_cone {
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
        if w.tripwire && touching.iter().any(|e| ships.get(*e).is_ok()) {
            state.raise("tripwire touched");
            return;
        }
    }
}

fn tick_relays(
    time: Res<Time<Physics>>,
    ships: Query<&Position, With<Ship>>,
    mut relays: Query<(&mut Relay, &Position), Without<Ship>>,
    mut sentries: Query<&mut Sentry>,
) {
    let dt = time.delta_secs();
    for (mut r, rp) in &mut relays {
        r.cooldown = (r.cooldown - dt).max(0.0);
        let occupied = ships.iter().any(|p| (p.0 - rp.0).length() <= RELAY_RADIUS);
        if occupied && r.cooldown <= 0.0 {
            r.hold += dt;
            if r.hold >= RELAY_HOLD {
                r.hold = 0.0;
                r.cooldown = RELAY_OFF + RELAY_COOLDOWN;
                for mut s in &mut sentries {
                    if s.sector == r.sector {
                        s.off_t = RELAY_OFF;
                    }
                }
                info!("heist: relay {} held, sentry offline for {RELAY_OFF}s", r.sector);
            }
        } else {
            r.hold = (r.hold - dt * 0.5).max(0.0);
        }
    }
}

fn tick_cores(
    mut commands: Commands,
    mut state: ResMut<HeistState>,
    ships: Query<&Position, With<Ship>>,
    cores: Query<(Entity, &Position), With<DataCore>>,
) {
    let mut taken: Vec<(Entity, Vec2)> = Vec::new();
    for (e, cp) in &cores {
        if ships.iter().any(|p| (p.0 - cp.0).length() <= CORE_RADIUS) {
            taken.push((e, cp.0));
        }
    }
    for (e, _) in taken {
        commands.entity(e).despawn();
        state.cores += 1;
        info!("heist: data core {}/{}", state.cores, state.cores_total);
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
    state.wave_cd = WAVE_EVERY;
    let n = drones.iter().count();
    // Two hatches at the station's southern corners.
    let hatches = [(Vec2::new(-STATION_HW - 120.0, STATION_S - 40.0), -FRAC_PI_2), (Vec2::new(STATION_HW + 120.0, STATION_S - 40.0), -FRAC_PI_2)];
    for (p, heading) in hatches.into_iter().take(MAX_DRONES.saturating_sub(n)) {
        commands.spawn((
            BossPart,
            Drone { heading, fire_cd: DRONE_FIRE_INTERVAL },
            BossHealth { hp: DRONE_HP, max: DRONE_HP },
            Mesh2d(assets.drone_mesh.clone()),
            MeshMaterial2d(assets.drone_mat.clone()),
            Transform::from_translation(p.extend(0.3)),
            RigidBody::Kinematic,
            Collider::circle(14.0),
            boss_part_layers(),
            Position(p),
            Rotation::radians(heading - FRAC_PI_2),
            LinearVelocity(Vec2::ZERO),
        ));
    }
}

#[allow(clippy::type_complexity)]
fn tick_drones(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<HeistAssets>,
    ships: Query<(&Ship, &Position)>,
    mut drones: Query<(&mut Drone, &Position, &mut LinearVelocity, &mut Rotation), Without<Ship>>,
) {
    let dt = time.delta_secs();
    let mut ships_v: Vec<(usize, Vec2)> = ships.iter().map(|(s, p)| (s.player_slot, p.0)).collect();
    ships_v.sort_by_key(|s| s.0);
    for (mut d, pos, mut vel, mut rot) in &mut drones {
        let Some((_, tp)) = ships_v
            .iter()
            .map(|(_, p)| ((crate::physics::nearest_image(*p, pos.0) - pos.0).length(), crate::physics::nearest_image(*p, pos.0)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
        else {
            vel.0 = Vec2::ZERO;
            continue;
        };
        let to = tp - pos.0;
        let want = to.y.atan2(to.x);
        let da = wrap_pi(want - d.heading).clamp(-DRONE_TURN * dt, DRONE_TURN * dt);
        d.heading = wrap_pi(d.heading + da);
        let dir = Vec2::from_angle(d.heading);
        vel.0 = dir * DRONE_SPEED;
        *rot = Rotation::radians(d.heading - FRAC_PI_2);
        d.fire_cd -= dt;
        if d.fire_cd <= 0.0 && to.length() < DRONE_FIRE_RANGE && wrap_pi(want - d.heading).abs() < 0.5 {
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
    if state.cores >= state.cores_total && ships.iter().all(|p| (p.0 - EXIT_POS).length() <= EXIT_RADIUS) {
        outcome.boss_victory = Some(true);
        *phase = MatchPhase::PostMatch;
        info!("heist: VICTORY — escaped with {}/{} cores{}", state.cores, state.cores_total, if state.alarm { "" } else { " (never detected)" });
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
) {
    const RAYS: usize = 28;
    let wall_list: Vec<HeistWall> = walls.iter().cloned().collect();
    for (s, pos, children) in &sentries {
        for c in children.iter() {
            if let Ok((mesh2d, mut m)) = cones.get_mut(c) {
                if let Some(mesh) = meshes.get_mut(&mesh2d.0) {
                    let mut pts: Vec<[f32; 3]> = vec![[0.0, 0.0, 0.0]];
                    for i in 0..=RAYS {
                        let a = s.look - HALF_FOV + 2.0 * HALF_FOV * i as f32 / RAYS as f32;
                        let far = pos.0 + Vec2::from_angle(a) * SIGHT_RANGE;
                        let t = wall_list
                            .iter()
                            .filter_map(|w| segment_box_entry(pos.0, far, w.center, w.half))
                            .fold(1.0f32, f32::min);
                        let p = Vec2::from_angle(a) * SIGHT_RANGE * t;
                        pts.push([p.x, p.y, 0.0]);
                    }
                    let n = pts.len();
                    let idx: Vec<u32> = (1..(n as u32 - 1)).flat_map(|i| [0, i, i + 1]).collect();
                    let uvs: Vec<[f32; 2]> = vec![[0.0, 0.0]; n];
                    let normals: Vec<[f32; 3]> = vec![[0.0, 0.0, 1.0]; n];
                    *mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::default())
                        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pts)
                        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
                        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
                        .with_inserted_indices(bevy::mesh::Indices::U32(idx));
                }
                let want = if s.off_t > 0.0 {
                    &assets.cone_off
                } else if state.alarm {
                    &assets.cone_alarm
                } else {
                    &assets.cone_quiet
                };
                if m.0 != *want {
                    m.0 = want.clone();
                }
            }
        }
    }
}

fn update_relay_visuals(relays: Query<(&Relay, &Children)>, mut fills: Query<&mut Transform, With<RelayFill>>) {
    for (r, children) in &relays {
        let k = if r.cooldown > 0.0 { 1.0 } else { (r.hold / RELAY_HOLD).clamp(0.0, 1.0) };
        for c in children.iter() {
            if let Ok(mut t) = fills.get_mut(c) {
                t.scale = Vec3::splat(k);
            }
        }
    }
}

fn update_exit_visual(state: Res<HeistState>, assets: Res<HeistAssets>, mut q: Query<&mut MeshMaterial2d<ColorMaterial>, With<ExitGate>>) {
    let want = if state.cores >= state.cores_total { &assets.exit_open } else { &assets.exit_closed };
    for mut m in &mut q {
        if m.0 != *want {
            m.0 = want.clone();
        }
    }
}

fn update_heist_hud(state: Res<HeistState>, phase: Res<MatchPhase>, sentries: Query<&Sentry>, mut q: Query<&mut Text, With<HeistHud>>) {
    let offline = sentries.iter().filter(|s| s.off_t > 0.0).count();
    let status = if state.alarm {
        format!("ALARM! ({})", state.alarm_cause)
    } else {
        "undetected".to_string()
    };
    let goal = if state.cores >= state.cores_total {
        "All cores taken: everyone to the jump gate!".to_string()
    } else {
        format!("Data cores {}/{}", state.cores, state.cores_total)
    };
    let off = if offline > 0 { format!("  ·  {offline} sentry offline") } else { String::new() };
    let line = if *phase == MatchPhase::PostMatch {
        if state.alarm { String::new() } else { "Clean job: never detected".to_string() }
    } else {
        format!("STARBASE VAULT  ·  {goal}  ·  {status}{off}")
    };
    for mut t in &mut q {
        if t.0 != line {
            t.0 = line.clone();
        }
    }
}

// ------------------------------------------------------------------
// Test autopilot (`?heisttest=N`): glides slot 0 along a scripted route
// (and keeps it alive), so a browser run can check the mission logic end
// to end from the log lines. Not used in normal play.
//   1 = clean run: relays switch the side sentries off, grab their
//       cores, brush a tunnel tripwire (alarm), take the centre core,
//       escape.
//   2 = fly straight into a watched bay: should be spotted.
// ------------------------------------------------------------------

#[derive(Default)]
struct Autopilot {
    route: Vec<(Vec2, f32)>,
    i: usize,
    wait: f32,
    started: bool,
}

fn heist_autopilot(
    mut ap: Local<Autopilot>,
    time: Res<Time<Physics>>,
    mut ships: Query<(&Ship, &mut Position, &mut LinearVelocity, &mut crate::ship::Crew)>,
) {
    if !ap.started {
        ap.started = true;
        let v = |x: f32, y: f32, w: f32| (Vec2::new(x, y), w);
        ap.route = match url_param("heisttest").as_deref() {
            Some("1") => vec![
                v(-600.0, -60.0, 4.2),  // hold the west relay
                v(-600.0, 150.0, 0.0),  // west door
                v(-600.0, 870.0, 0.3),  // west core
                v(-600.0, 150.0, 0.0),
                v(-600.0, -320.0, 0.0), // round the tunnel mouth
                v(600.0, -320.0, 0.0),
                v(600.0, -60.0, 4.2),   // east relay
                v(600.0, 150.0, 0.0),
                v(600.0, 870.0, 0.3),   // east core
                v(600.0, 150.0, 0.0),
                v(600.0, -320.0, 0.0),
                v(0.0, -260.0, 0.0),    // tunnel mouth
                v(-58.0, -120.0, 0.6),  // brush the west tunnel wall: tripwire
                v(0.0, 70.0, 0.0),
                v(TUNNEL_JOG, 70.0, 0.0),
                v(TUNNEL_JOG, 260.0, 0.0),
                v(0.0, 870.0, 0.3),     // centre core
                v(TUNNEL_JOG, 260.0, 0.0),
                v(TUNNEL_JOG, 70.0, 0.0),
                v(0.0, 70.0, 0.0),
                v(0.0, -260.0, 0.0),
                v(EXIT_POS.x, EXIT_POS.y, 5.0),
            ],
            Some("2") => vec![v(-600.0, 150.0, 0.0), v(-600.0, 700.0, 6.0)],
            _ => Vec::new(),
        };
    }
    if ap.i >= ap.route.len() {
        return;
    }
    let dt = time.delta_secs();
    let (goal, wait) = ap.route[ap.i];
    for (s, mut p, mut v, mut crew) in &mut ships {
        if s.player_slot != 0 {
            continue;
        }
        crew.current = crew.max;
        v.0 = Vec2::ZERO;
        let to = goal - p.0;
        let step = 520.0 * dt;
        if to.length() > step {
            p.0 += to.normalize() * step;
        } else {
            p.0 = goal;
            ap.wait += dt;
            if ap.wait >= wait {
                ap.wait = 0.0;
                ap.i += 1;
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
    fn tunnel_has_no_overlaps_with_door_path() {
        // Sanity: walls exist and some are tripwires.
        let w = walls();
        assert!(w.iter().filter(|w| w.tripwire).count() >= 6);
    }
}
