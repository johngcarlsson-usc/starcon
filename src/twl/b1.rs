//! TW-Light ports, batch b1: Aktun Gunner (aktgu), Alchero Kronos (alckr),
//! Arilou Trapper (aritr), Arch Tempest (artem), Ayron Battleship (ayrbs),
//! Bahoid Buzzsaw (bahbu), Batha Deviant (batde), Bipole Katamaran
//! (bipka), Bogg Centurion (bogce), Bubalos Executioner (bubex) and
//! Chmmr Battleship (chmba).
//!
//! Ported from `reference/tw-light/src/ships/shp<code>.cpp` + `.ini`, in
//! the style of `crate::sc3`. Unit conversions follow `mhelpers.cpp`:
//! velocity ×9.6, range ×40, `scale_frames(f)` = (f+1)·50 ms,
//! `scale_acceleration(a)` = a·192 u/s². A TW local offset `(x, y)` is
//! `x` across the hull (+ = starboard), `y` along the nose.
//!
//! Weapon/special drains and rates are hard-coded from each `.ini`
//! (several of these inis use fractional rates or inline comments that
//! the generic integer parser reads as 0).
//!
//! Netplay: everything that affects gameplay runs in `FixedUpdate` on the
//! authoritative peer, lives in rollback-registered components, draws
//! randomness from `SimRand` keyed on entity state, and applies any
//! cross-entity mutation in an order derived from component state.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use avian2d::prelude::*;
use bevy::prelude::*;

use crate::ability::ShipAbilities;
use crate::input;
use crate::rollback::SimDespawnExt;
use crate::ship::{
    sc2_turning, Asteroid, Battery, ControlJam, Crew, Homing, Invisible, OverspeedAllowance, Planet,
    Projectile, RechargeTimer, ShieldActive, Ship, ShipClass, ShipFrames, ShipPhysicsDerived,
    SC2_RANGE_SCALE, SC2_VEL_SCALE,
};

pub const CLASSES: &[ShipClass] = &[
    ShipClass::Aktgu,
    ShipClass::Alckr,
    ShipClass::Aritr,
    ShipClass::Artem,
    ShipClass::Ayrbs,
    ShipClass::Bahbu,
    ShipClass::Batde,
    ShipClass::Bipka,
    ShipClass::Bogce,
    ShipClass::Bubex,
    ShipClass::Chmba,
];

const VEL: f32 = SC2_VEL_SCALE;
const RANGE: f32 = SC2_RANGE_SCALE;
/// `scale_acceleration(a, 0)` in world units / s².
const ACC: f32 = 192.0;
const DEG: f32 = PI / 180.0;

/// TW `scale_frames` / weapon & special rates: (frames + 1) × 50 ms.
fn frames_s(frames: f32) -> f32 {
    (frames + 1.0) * 0.05
}

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    let r = match class {
        ShipClass::Aktgu => 28.0,
        ShipClass::Alckr => 30.0,
        ShipClass::Aritr => 22.0,
        ShipClass::Artem => 26.0,
        ShipClass::Ayrbs => 90.0,
        ShipClass::Bahbu => 26.0,
        ShipClass::Batde => 26.0,
        ShipClass::Bipka => 22.0,
        ShipClass::Bogce => 32.0,
        ShipClass::Bubex => 28.0,
        ShipClass::Chmba => 36.0,
        _ => return None,
    };
    Some(r)
}

/// Every ship here drives its own weapons (`crate::twl::managed`).
pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    None
}

/// Ships whose 64 rotation frames were extracted under odd names. (The
/// single-image hulls — aktgu, artem, ayrbs, batde — are handled by the
/// shared single-sprite support, so they return `None` here.)
pub fn rotation_frame_filename(class: ShipClass, frame: usize) -> Option<String> {
    match class {
        ShipClass::Bogce => Some(format!("ship_s{:04}_bmp.png", frame)),
        ShipClass::Bubex => Some(format!("ship_s{:02}_bmp.png", frame)),
        ShipClass::Chmba => Some(format!("ship_sp2{:04}_bmp.png", frame)),
        _ => None,
    }
}

// ---------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------

/// Per-ship runtime state shared by every b1 class. Fields are grouped by
/// the class that uses them; the rest stay at their defaults.
#[derive(Component, Debug, Default, Clone)]
pub struct B1State {
    pub weapon_cd: f32,
    /// `weapon_cd` as last seen by `ship::recharge_reset_on_fire`; a rise
    /// since then means the weapon fired.
    pub cd_seen: f32,
    pub special_cd: f32,
    /// Crew seen at the end of the last tick (damage bookkeeping:
    /// Arilou cloak, Ayron parts, Bipole hulls, Bogg herd).
    pub last_crew: i32,
    /// Fractional-damage carry (Arilou half damage, Bogg herd, Bipole tether).
    pub resid: f32,
    /// Alchero laser in flight / Arch wave / Bipole second hull.
    pub linked: Option<Entity>,
    // Alchero Kronos
    pub turbo: f32,
    pub dial: f32,
    // Arilou Trapper
    pub cloak: bool,
    pub cloak_t: f32,
    pub regen: bool,
    pub regen_t: f32,
    // Arch Tempest
    pub ready: bool,
    // Ayron Battleship
    pub parts: Vec<i32>,
    pub gun_cd: Vec<f32>,
    pub gun_ang: Vec<f32>,
    pub hits: Vec<(Vec2, i32)>,
    pub recharge_t: f32,
    // Batha Deviant
    pub drain_dist: f32,
    // Bipole Katamaran
    pub hull_spawned: bool,
    /// 0 = both hulls, 1 = only the left (main) hull, 2 = only the right.
    pub single: u8,
    pub left_crew: i32,
    pub range: f32,
    pub od: f32,
    pub oangle: f32,
    pub shoot_left: bool,
    // Bogg Centurion
    pub gun_speed: f32,
    pub gun_pos: f32,
    pub gun_phase: i32,
    pub old_phase: i32,
    pub slowing: bool,
    pub full_speed: bool,
    pub delay: f32,
    pub slot_n: i32,
    pub exhaust_t: f32,
    pub exhaust_n: i32,
    pub links: i32,
    // Bubalos Executioner
    pub offset: i32,
    pub rev_frame: i32,
    pub rev_t: f32,
    // Chmmr Battleship
    pub crystal_cd: Vec<f32>,
}

/// A TW `Laser` / `PointLaser`: a line that follows its anchor, deals its
/// damage once to the first enemy ship it crosses, and lingers for `life`.
#[allow(dead_code)]
#[derive(Component, Debug, Clone)]
pub struct B1Laser {
    pub owner: Entity,
    pub slot: usize,
    /// Entity the laser is mounted on (ship, mine, comsat).
    pub anchor: Entity,
    /// Mount point in the anchor's frame (x starboard, y nose).
    pub local: Vec2,
    /// Direction relative to the anchor's nose, radians CCW.
    pub rel_angle: f32,
    /// Point laser: always aims at this entity.
    pub target: Option<Entity>,
    pub range: f32,
    pub damage: i32,
    pub life: f32,
    pub color: Color,
    // Visual (written by the sim, drawn in `Update`).
    pub from: Vec2,
    pub dir: Vec2,
    pub len: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjKind {
    /// Aktun ComSat: point-laser defence satellite.
    ComSat,
    /// Bahoid baby buzzsaw: a stationary saw mine.
    BuzzMine,
    /// Batha gas cloud: decoy that pops on contact.
    Cloud,
}

/// Stationary deployable (no physics body; contacts are distance tests).
#[derive(Component, Debug, Clone)]
pub struct B1Object {
    pub owner: Entity,
    pub slot: usize,
    pub kind: ObjKind,
    /// Spawn armour (live armour is on its `twl::TwlHittable`).
    #[allow(dead_code)]
    pub armour: i32,
    pub radius: f32,
    pub age: f32,
    pub timer: f32,
    pub flag: bool,
}

/// Alchero growing laser: grows while fire is held, then flies off and
/// decelerates. Hits each enemy at most once per 50 ms step.
#[derive(Component, Debug, Clone)]
pub struct AlcLaser {
    pub owner: Entity,
    pub slot: usize,
    pub released: bool,
    pub pos: Vec2,
    pub dir: Vec2,
    pub vel: Vec2,
    pub len: f32,
    pub olen: f32,
    pub step: f32,
    pub armed: bool,
}

/// Arch Tempest wave: distance travelled (re-arms the gun at half range,
/// picks the wave's growth sprite).
#[derive(Component, Debug, Clone)]
pub struct ArtemWave {
    pub dist: f32,
}

/// Arilou quasi-space trap missile: accelerating, perfectly homing.
#[derive(Component, Debug, Clone)]
pub struct AritrTrap {
    pub v: f32,
    pub step: f32,
    pub dist: f32,
}

/// A ship caught by the Arilou trap: frozen while its battery drains.
#[derive(Component, Debug, Clone)]
pub struct AritrTrapped {
    pub period: f32,
    pub timer: f32,
}

/// Bipole Katamaran's second (right) hull.
#[allow(dead_code)]
#[derive(Component, Debug, Clone)]
pub struct B1Hull {
    pub owner: Entity,
    pub slot: usize,
}

/// Bogg Centurion rocket: thrusts for its fuel time; kicks what it hits.
#[derive(Component, Debug, Clone)]
pub struct BoggMissile {
    pub fuel: f32,
    pub dir: Vec2,
}

/// Visual-only puff (exhaust) that lives `life` seconds.
#[derive(Component, Debug, Clone)]
pub struct B1Fx {
    pub life: f32,
    pub decay: f32,
}

/// Chmmr Battleship missile (marks what it hits).
#[derive(Component, Debug, Clone)]
pub struct ChmbMissile;

/// Number of Chmmr Battleship missile hits on this object.
#[derive(Component, Debug, Clone)]
pub struct ChmbMarks(pub u32);

/// Chmmr Battleship crystal laser (`ChmmrBattleshipLaser`).
#[allow(dead_code)]
#[derive(Component, Debug, Clone)]
pub struct ChmbLaser {
    pub owner: Entity,
    pub slot: usize,
    pub crystal: usize,
    pub angle: f32,
    pub target: Option<Entity>,
    pub power_left: i32,
    pub frame: f32,
    pub ready: bool,
    pub aim: f32,
    pub base_len: f32,
    pub color: Color,
    pub from: Vec2,
    pub len: f32,
}

/// An enemy homing missile lured onto a Batha gas cloud.
#[derive(Component, Debug, Clone)]
pub struct B1Decoy {
    pub cloud: Entity,
    pub turn_rate: f32,
}

/// Visual marker for Ayron part / gun sprites (children of the ship).
#[derive(Component, Debug, Clone)]
pub struct AyronPartVis {
    pub part: usize,
    pub gun: Option<usize>,
}

// ---------------------------------------------------------------------
// Ayron layout (`shpayrbs_layout.txt`)
// ---------------------------------------------------------------------

/// Part types: crew, battery, dynamo, turning, thrust.
const AYRON_TYPES: [(i32, i32, i32, i32, i32); 7] = [
    (8, 0, 0, 0, 0),  // llaser
    (14, 5, 2, 0, 0), // head
    (8, 0, 0, 0, 0),  // rlaser
    (4, 0, 0, 1, 0),  // lhull
    (6, 5, 2, 0, 0),  // chull
    (4, 0, 0, 1, 0),  // rhull
    (9, 5, 8, 0, 1),  // engine
];
const AYRON_NX: usize = 3;
const AYRON_NY: usize = 8;
const AYRON_GRID: [usize; 24] = [1, 2, 3, 4, 5, 6, 4, 5, 6, 4, 5, 6, 4, 5, 6, 4, 5, 6, 4, 5, 6, 0, 7, 0];
/// Auto-guns: (grid index, neutral angle in TW degrees, 0 = nose, 90 = starboard).
const AYRON_GUNS: [(usize, f32); 6] = [(5, 90.0), (6, -90.0), (11, 90.0), (12, -90.0), (17, 90.0), (18, -90.0)];
const AYRON_W: f32 = 50.0;

fn ayron_part_local(k: usize) -> Vec2 {
    let ix = (k % AYRON_NX) as f32;
    let iy = (k / AYRON_NX) as f32;
    Vec2::new((ix - 0.5 * (AYRON_NX as f32 - 1.0)) * AYRON_W, (0.5 * (AYRON_NY as f32 - 1.0) - iy) * AYRON_W)
}

fn ayron_type(k: usize) -> Option<(i32, i32, i32, i32, i32)> {
    let t = AYRON_GRID[k];
    (t > 0).then(|| AYRON_TYPES[t - 1])
}

/// Insert the b1 components on a freshly spawned ship.
pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, _assets: &AssetServer) {
    if !CLASSES.contains(&class) {
        return;
    }
    let mut st = B1State { turbo: 1.0, ready: true, range: 48.0, od: 0.0, slot_n: 2, ..default() };
    match class {
        ShipClass::Ayrbs => {
            st.parts = (0..24).map(|k| ayron_type(k).map_or(0, |t| t.0)).collect();
            st.gun_cd = vec![0.0; 6];
            st.gun_ang = vec![0.0; 6];
            let crew: i32 = st.parts.iter().sum();
            st.last_crew = crew;
            ec.insert(Crew { current: crew, max: crew });
            ec.insert(Battery { current: 40, max: 40 });
            // The hull is the grid of parts: one 50×50 box per part.
            let boxes: Vec<(Position, Rotation, Collider)> = (0..24)
                .filter(|k| AYRON_GRID[*k] > 0)
                .map(|k| (Position(ayron_part_local(k)), Rotation::IDENTITY, Collider::rectangle(AYRON_W, AYRON_W)))
                .collect();
            ec.insert(Collider::compound(boxes));
        }
        ShipClass::Bipka => {
            // `crew_max *= 2; batt_max *= 2`: two 12-crew hulls, one pool.
            st.left_crew = 12;
            st.last_crew = 24;
            st.shoot_left = true;
            ec.insert(Crew { current: 24, max: 24 });
            ec.insert(Battery { current: 20, max: 20 });
        }
        ShipClass::Chmba => st.crystal_cd = vec![0.0; 8],
        _ => {}
    }
    ec.insert(st);
}

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

fn sprite_path(code: &str, file: &str) -> String {
    format!("ships/{code}/sprites/{file}")
}

fn fwd(rot: &Rotation) -> Vec2 {
    Vec2::new(-rot.sin, rot.cos)
}
fn right(rot: &Rotation) -> Vec2 {
    Vec2::new(rot.cos, rot.sin)
}
fn local(pos: Vec2, rot: &Rotation, off: Vec2) -> Vec2 {
    pos + right(rot) * off.x + fwd(rot) * off.y
}
fn turn(v: Vec2, rad: f32) -> Vec2 {
    let (s, c) = rad.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}
fn rotation_for(dir: Vec2) -> Rotation {
    Rotation::radians(dir.y.atan2(dir.x) - FRAC_PI_2)
}
fn angle_of(rot: &Rotation) -> f32 {
    rot.sin.atan2(rot.cos)
}
fn md(a: Vec2, b: Vec2) -> Vec2 {
    crate::physics::min_image(b - a)
}
fn wrap_pi(mut a: f32) -> f32 {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}
/// Signed angle from `a` to `b`.
fn angle_between(a: Vec2, b: Vec2) -> f32 {
    a.perp_dot(b).atan2(a.dot(b))
}

/// TW `SpaceLocation::_accelerate`: add `dv` along `dir`, but never push
/// the speed past `max` (a ship already faster may keep its speed).
fn accelerate_tw(vel: &mut Vec2, dir: Vec2, dv: f32, max: f32) {
    let ovm = vel.length_squared();
    let nv = *vel + dir * dv;
    let nvm = nv.length_squared();
    if nvm <= max * max || nvm <= ovm {
        *vel = nv;
    } else {
        let o = if ovm <= max * max { max } else { ovm.sqrt() };
        *vel = nv * o / (o + dv.abs());
    }
}

/// First intersection of the ray `o + d·t` (`d` unit, `t ∈ [0, len]`)
/// with a circle, wrap-aware.
fn ray_circle(o: Vec2, d: Vec2, len: f32, c: Vec2, r: f32) -> Option<f32> {
    let rel = md(o, c);
    let t = rel.dot(d);
    let perp2 = rel.length_squared() - t * t;
    if perp2 > r * r {
        return None;
    }
    let th = (r * r - perp2).sqrt();
    let t0 = t - th;
    if t0 > len || t + th < 0.0 {
        return None;
    }
    Some(t0.max(0.0))
}

/// Spawn a sprite projectile (copied from `crate::sc3::shot`).
#[allow(clippy::too_many_arguments)]
fn shot(
    commands: &mut Commands,
    assets: &AssetServer,
    owner: Entity,
    at: Vec2,
    dir: Vec2,
    inherit: Vec2,
    speed: f32,
    damage: i32,
    life: f32,
    sprite: String,
    size: f32,
) -> Entity {
    let dir = dir.normalize_or_zero();
    commands
        .spawn((
            Projectile { owner, damage, lifetime: life },
            Sprite { image: assets.load(sprite), custom_size: Some(Vec2::splat(size)), ..default() },
            Transform::from_translation(at.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle((size * 0.35).max(3.0)),
            Sensor,
            Mass(0.3),
            Position(at),
            rotation_for(dir),
            LinearVelocity(inherit + dir * speed),
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ))
        .id()
}

#[allow(clippy::too_many_arguments)]
fn laser(
    commands: &mut Commands,
    owner: Entity,
    slot: usize,
    anchor: Entity,
    local: Vec2,
    rel_angle: f32,
    target: Option<Entity>,
    range: f32,
    damage: i32,
    life: f32,
    color: Color,
    from: Vec2,
) {
    commands.spawn((
        B1Laser { owner, slot, anchor, local, rel_angle, target, range, damage, life, color, from, dir: Vec2::Y, len: 0.0 },
        Sprite::from_color(color, Vec2::ZERO),
        Transform::from_translation(from.extend(0.45)),
    ));
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct ShipInfo {
    e: Entity,
    slot: usize,
    class: ShipClass,
    pos: Vec2,
    vel: Vec2,
    angle: f32,
    radius: f32,
    mass: f32,
    invisible: bool,
}

type ShipInfoQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Ship, &'static Position, &'static LinearVelocity, &'static Rotation, &'static ShipClass, Has<Invisible>),
>;

fn gather(q: &ShipInfoQuery) -> Vec<ShipInfo> {
    let mut v: Vec<ShipInfo> = q
        .iter()
        .map(|(e, s, p, v, r, c, inv)| ShipInfo {
            e,
            slot: s.player_slot,
            class: *c,
            pos: p.0,
            vel: v.0,
            angle: angle_of(r),
            radius: crate::ship::physics_spec(*c).collider_radius,
            mass: s.stats.mass.max(0.1),
            invisible: inv,
        })
        .collect();
    // Stable order (never query order): slot, then position bits.
    v.sort_by_key(|s| (s.slot, crate::rng::pos_key(s.pos)));
    v
}

fn pick_target(ships: &[ShipInfo], me: &Ship, my_pos: Vec2) -> Option<ShipInfo> {
    if let Some(t) = me.target {
        if let Some(s) = ships.iter().find(|s| s.e == t && !s.invisible) {
            return Some(*s);
        }
    }
    nearest_enemy(ships, me.player_slot, my_pos, f32::INFINITY)
}

fn nearest_enemy(ships: &[ShipInfo], slot: usize, from: Vec2, within: f32) -> Option<ShipInfo> {
    let mut best: Option<(ShipInfo, f32)> = None;
    for s in ships {
        if !crate::ship::hostile(s.slot, slot) || s.invisible {
            continue;
        }
        let d = md(from, s.pos).length();
        if d < within && best.map_or(true, |(_, bd)| d < bd) {
            best = Some((*s, d));
        }
    }
    best.map(|(s, _)| s)
}

/// First enemy ship crossed by a ray (invisible ships still block).
fn ray_ships(ships: &[ShipInfo], slot: usize, o: Vec2, d: Vec2, len: f32) -> Option<(ShipInfo, f32)> {
    let mut best: Option<(ShipInfo, f32)> = None;
    for s in ships {
        if !crate::ship::hostile(s.slot, slot) {
            continue;
        }
        if let Some(t) = ray_circle(o, d, len, s.pos, s.radius) {
            if best.map_or(true, |(_, bt)| t < bt) {
                best = Some((*s, t));
            }
        }
    }
    best
}

fn hurt(crew: &mut Crew, shield: Option<&ShieldActive>, dmg: i32) {
    let f = shield.map_or(1.0, |s| s.damage_factor);
    let d = ((dmg as f32) * f).round() as i32;
    crew.current = (crew.current - d.max(0)).max(0);
}

type CrewQuery<'w, 's> = Query<'w, 's, (&'static mut Crew, Option<&'static ShieldActive>)>;

fn apply_damage(crews: &mut CrewQuery, list: &[(Entity, i32)]) {
    for (e, d) in list {
        if let Ok((mut c, sh)) = crews.get_mut(*e) {
            hurt(&mut c, sh, *d);
        }
    }
}

fn gate(held: bool, cd: f32, batt: &Battery, drain: i32) -> bool {
    held && cd <= 0.0 && batt.current >= drain
}

/// An enemy projectile (owner slot, position, damage).
#[derive(Clone, Copy)]
struct ShotInfo {
    e: Entity,
    slot: usize,
    pos: Vec2,
    #[allow(dead_code)]
    damage: i32,
}

fn gather_shots(shots: &Query<(Entity, &Projectile, &Position)>, owners: &Query<&Ship>) -> Vec<ShotInfo> {
    let mut v: Vec<ShotInfo> = shots
        .iter()
        .map(|(e, p, pos)| ShotInfo {
            e,
            slot: owners.get(p.owner).map(|s| s.player_slot).unwrap_or(usize::MAX),
            pos: pos.0,
            damage: p.damage,
        })
        .collect();
    v.sort_by_key(|s| crate::rng::pos_key(s.pos));
    v
}

// ---------------------------------------------------------------------
// Shared lasers
// ---------------------------------------------------------------------

#[allow(clippy::type_complexity)]
fn tick_lasers(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    anchors: Query<(&Position, &Rotation)>,
    targets: Query<&Position>,
    mut lasers: Query<(Entity, &mut B1Laser)>,
    mut crews: CrewQuery,
    mut lw: ResMut<super::LaserWorld>,
    assets: Res<AssetServer>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let mut dmg: Vec<(Entity, i32)> = Vec::new();
    for (e, mut l) in &mut lasers {
        let Ok((ap, ar)) = anchors.get(l.anchor) else {
            commands.entity(e).sim_despawn();
            continue;
        };
        let from = local(ap.0, ar, l.local);
        let (dir, reach) = match l.target {
            Some(t) => match targets.get(t) {
                Ok(tp) => {
                    let to = md(from, tp.0);
                    (to.normalize_or(fwd(ar)), to.length())
                }
                Err(_) => (l.dir, l.len),
            },
            None => (turn(fwd(ar), l.rel_angle), l.range),
        };
        let mut len = reach;
        if l.target.is_none() {
            // Nearest enemy ship, shot, asteroid or planet stops the beam.
            let ship = ray_ships(&ships, l.slot, from, dir, l.range);
            let (t, ship_hit) = lw.trace(&mut commands, &assets, from, dir, l.range, l.slot, ship.map(|h| h.1), l.damage);
            len = t;
            if ship_hit || t < l.range {
                if let (true, Some((s, _))) = (ship_hit, ship) {
                    if l.damage > 0 {
                        dmg.push((s.e, l.damage));
                    }
                }
                l.damage = 0;
            }
        }
        l.from = from;
        l.dir = dir;
        l.len = len;
        l.life -= dt;
        if l.life <= 0.0 {
            commands.entity(e).sim_despawn();
        }
    }
    apply_damage(&mut crews, &dmg);
}

// ---------------------------------------------------------------------
// Aktun Gunner
// ---------------------------------------------------------------------

const AKTGU_YELLOW: Color = Color::srgb(1.0, 1.0, 0.33);
const AKTGU_COMSAT: Color = Color::srgb(0.4, 0.55, 1.0);

/// Aktun: a short laser from the port gun every 50 ms, plus a long laser
/// from the starboard gun while 3 extra battery is spare; neither fires
/// while special is held. Special deploys a ComSat (max 5; the oldest is
/// removed).
#[allow(clippy::type_complexity)]
fn tick_aktgu(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    sats: Query<(Entity, &B1Object)>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B1State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, _rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Aktgu {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        if !special && gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, 1) {
            laser(&mut commands, e, slot, e, Vec2::new(-10.0, 8.0), 0.0, None, 2.0 * RANGE, 1, 0.05, AKTGU_YELLOW, pos.0);
            if batt.current >= 1 + 3 {
                laser(&mut commands, e, slot, e, Vec2::new(10.0, 8.0), 0.0, None, 10.0 * RANGE, 1, 0.05, AKTGU_YELLOW, pos.0);
                batt.current -= 3;
            }
            batt.current -= 1;
            st.weapon_cd += frames_s(0.0);
        }
        if gate(special, st.special_cd, &batt, 21) {
            let mut mine: Vec<(f32, Entity)> = sats
                .iter()
                .filter(|(_, o)| o.owner == e && o.kind == ObjKind::ComSat)
                .map(|(se, o)| (o.age, se))
                .collect();
            if mine.len() >= 5 {
                mine.sort_by(|a, b| b.0.total_cmp(&a.0));
                commands.entity(mine[0].1).sim_despawn();
            }
            commands.spawn((
                B1Object { owner: e, slot, kind: ObjKind::ComSat, armour: 10, radius: 14.0, age: 0.0, timer: 0.0, flag: false },
                // `AktunComSat`: a SpaceObject (blocks shots) in the special
                // layer with [Extra] Armour 10; ignores planets.
                super::TwlHittable { slot, radius: 14.0, armour: 10, damage: 0, blocks: true, shots: true, planet: false, despawn: true, boom: 20.0 },
                Position(pos.0),
                Rotation::IDENTITY,
                Sprite {
                    image: assets.load(sprite_path("aktgu", "shot_c01.png")),
                    custom_size: Some(Vec2::splat(40.0)),
                    ..default()
                },
                Transform::from_translation(pos.0.extend(0.4)),
            ));
            batt.current -= 21;
            st.special_cd += frames_s(6.0);
        }
    }
}

// ---------------------------------------------------------------------
// Deployables: ComSat, buzzsaw mine, gas cloud
// ---------------------------------------------------------------------

#[allow(clippy::type_complexity)]
fn tick_objects(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    shots_q: Query<(Entity, &Projectile, &Position)>,
    owners: Query<&Ship>,
    decoys: Query<&B1Decoy>,
    asteroids: Query<&Position, With<Asteroid>>,
    mut objs: Query<(Entity, &mut B1Object, &Position, &mut Rotation), Without<Ship>>,
    mut crews: CrewQuery,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shots = gather_shots(&shots_q, &owners);
    let mut dmg: Vec<(Entity, i32)> = Vec::new();
    let mut killed_shots: Vec<Entity> = Vec::new();
    for (oe, mut o, opos, mut orot) in &mut objs {
        let Some(owner) = ships.iter().find(|s| s.e == o.owner).copied() else {
            commands.entity(oe).sim_despawn();
            continue;
        };
        o.age += dt;
        match o.kind {
            ObjKind::ComSat => {
                // `AktunComSat::calculate`: 400 ms recharge, then one
                // point laser at an enemy object within 7 range.
                if o.timer > 0.0 {
                    o.timer -= dt;
                    continue;
                }
                let reach = 7.0 * RANGE;
                let mut best: Option<(f32, Entity, Option<Entity>)> = None;
                for s in ships.iter().filter(|s| crate::ship::hostile(s.slot, o.slot) && !s.invisible) {
                    let d = md(opos.0, s.pos).length();
                    if d < reach && best.map_or(true, |b| d < b.0) {
                        best = Some((d, s.e, None));
                    }
                }
                for s in shots.iter().filter(|s| crate::ship::hostile(s.slot, o.slot)) {
                    let d = md(opos.0, s.pos).length();
                    if d < reach && best.map_or(true, |b| d < b.0) && !killed_shots.contains(&s.e) {
                        best = Some((d, s.e, Some(s.e)));
                    }
                }
                if let Some((_, t, shot_e)) = best {
                    // PointLaser hits on its first frame (damage 1).
                    match shot_e {
                        Some(se) => {
                            killed_shots.push(se);
                            commands.entity(se).sim_despawn();
                        }
                        None => dmg.push((t, 1)),
                    }
                    let from = opos.0;
                    laser(&mut commands, o.owner, o.slot, oe, Vec2::ZERO, 0.0, Some(t), reach, 0, frames_s(1.0), AKTGU_COMSAT, from);
                    o.timer += 0.4;
                }
            }
            ObjKind::BuzzMine => {
                // Until the Bahoid has backed off one range unit, the mine
                // ignores its owner; afterwards touching it picks it up.
                let d_owner = md(opos.0, owner.pos).length();
                if !o.flag {
                    if d_owner > 1.0 * RANGE {
                        o.flag = true;
                    }
                } else if d_owner < o.radius + owner.radius {
                    commands.entity(oe).sim_despawn();
                    continue;
                }
                let reach = 20.0 * RANGE;
                let near = ships.iter().any(|s| crate::ship::hostile(s.slot, o.slot) && !s.invisible && md(opos.0, s.pos).length() < reach)
                    || shots.iter().any(|s| crate::ship::hostile(s.slot, o.slot) && md(opos.0, s.pos).length() < reach)
                    || asteroids.iter().any(|a| md(opos.0, a.0).length() < reach);
                if near {
                    o.timer += dt;
                }
                if near && o.timer > 0.05 {
                    o.timer -= 0.05;
                    bahbu_saw(&mut commands, o.owner, o.slot, oe, opos.0, 0.05);
                    // `angle += weaponSpeed * frame_time` (0.8°/ms, 25 ms frames).
                    let a = angle_of(&orot) - 0.8 * DEG * 25.0;
                    *orot = Rotation::radians(a);
                }
            }
            ObjKind::Cloud => {
                if o.age > 4.0 {
                    commands.entity(oe).sim_despawn();
                    continue;
                }
                // Touching a ship: 1 damage, and the cloud is gone.
                if let Some(s) = ships.iter().find(|s| crate::ship::hostile(s.slot, o.slot) && md(opos.0, s.pos).length() < o.radius + s.radius) {
                    dmg.push((s.e, 1));
                    commands.entity(oe).sim_despawn();
                }
            }
        }
    }
    apply_damage(&mut crews, &dmg);

    // Enemy shots touching gas clouds (ComSats and buzzsaw mines are
    // `TwlHittable`: `twl::twl_hittable_contacts` resolves their armour).
    // Clouds don't block: they just vanish. A missile lured onto this
    // cloud dies with it. Resolved in shot-position order.
    let mut gone: Vec<Entity> = killed_shots;
    let mut contacts: Vec<(u64, Entity, Entity)> = Vec::new();
    for (oe, o, opos, _) in objs.iter().filter(|(_, o, ..)| o.kind == ObjKind::Cloud) {
        for s in shots.iter().filter(|s| crate::ship::hostile(s.slot, o.slot)) {
            if md(opos.0, s.pos).length() < o.radius + 6.0 {
                contacts.push((crate::rng::pos_key(s.pos), s.e, oe));
            }
        }
    }
    contacts.sort_by_key(|c| c.0);
    for (_, se, oe) in contacts {
        if gone.contains(&se) || gone.contains(&oe) {
            continue;
        }
        gone.push(oe);
        commands.entity(oe).sim_despawn();
        if decoys.get(se).is_ok_and(|d| d.cloud == oe) {
            gone.push(se);
            commands.entity(se).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Alchero Kronos
// ---------------------------------------------------------------------

const ALC_GROWTH: f32 = 12.0 * VEL;
const ALC_MIN_LEN: f32 = 0.2 * RANGE;
const ALC_VEL: f32 = 93.0 * VEL;
/// `DeccelRate 4 · distance_ratio / time_ratio²` per ms → per s.
const ALC_DECCEL: f32 = 4.0 * 0.48 / 2500.0 * 1000.0;
const ALC_MIN_SPEED: f32 = 2.0 * VEL;

/// Alchero: hold fire to grow a laser at the nose (3 battery / 200 ms);
/// release and it flies off, slowing down. Hold special to slow time
/// around the ship (here: speed the Alchero up relative to everything
/// else), release to let it recover.
#[allow(clippy::type_complexity)]
fn tick_alckr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    lasers: Query<&AlcLaser>,
    mut q: Query<(
        Entity,
        &Ship,
        &ShipClass,
        &Position,
        &mut LinearVelocity,
        &mut B1State,
        &mut Battery,
        &mut ShipPhysicsDerived,
        &mut RechargeTimer,
    )>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, mut vel, mut st, mut batt, mut derived, mut recharge) in &mut q {
        if *class != ShipClass::Alckr {
            continue;
        }
        let t = st.turbo.clamp(0.15, 1.0);
        // The ship's own clock runs 1/t times faster than the world's.
        let my_dt = dt / t;
        if st.weapon_cd > 0.0 { st.weapon_cd -= my_dt; }
        if st.special_cd > 0.0 { st.special_cd -= my_dt; }
        recharge.remaining_s -= my_dt - dt;
        let slot = ship.player_slot;
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        if st.linked.is_some_and(|l| lasers.get(l).map_or(true, |l| l.released)) || !fire || batt.current == 0 {
            st.linked = None;
        }
        if gate(fire, st.weapon_cd, &batt, 3) {
            if st.linked.is_none() {
                let l = commands
                    .spawn((
                        AlcLaser {
                            owner: e,
                            slot,
                            released: false,
                            pos: pos.0,
                            dir: Vec2::Y,
                            vel: Vec2::ZERO,
                            len: ALC_MIN_LEN,
                            olen: ALC_MIN_LEN,
                            step: 0.0,
                            armed: true,
                        },
                        Sprite::from_color(Color::srgb(1.0, 0.85, 0.5), Vec2::ZERO),
                        Transform::from_translation(pos.0.extend(0.45)),
                    ))
                    .id();
                st.linked = Some(l);
            }
            batt.current -= 3;
            st.weapon_cd += frames_s(3.0);
        }
        // `calculate_fire_special`: each 100 ms of the ship's clock,
        // holding slows the world by 0.08 (to 0.15), releasing restores
        // 0.13.
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        if st.special_cd <= 0.0 {
            if special && batt.current >= 1 {
                st.turbo = (st.turbo - 0.08).max(0.15);
                batt.current -= 1;
            } else if st.turbo < 1.0 {
                st.turbo = (st.turbo + 0.13).min(1.0);
            }
            st.special_cd += frames_s(1.0);
        }
        // Dial turns with the time warp (visual).
        st.dial = wrap_pi(st.dial + (st.turbo - 1.0) * dt * 1000.0 / st.turbo * DEG);
        // `compensate(t)`: speed, accel and turning in world time.
        let base = ShipPhysicsDerived::from_stats(&ship.stats, crate::ship::physics_spec(*class).collider_radius);
        let t = st.turbo;
        derived.speed_max = base.speed_max / t;
        derived.thrust_force = base.thrust_force / (t * t);
        derived.target_omega = base.target_omega / t;
        let sp = vel.0.length();
        if sp > derived.speed_max {
            vel.0 *= derived.speed_max / sp;
        }
    }
}

#[allow(clippy::type_complexity)]
fn tick_alc_lasers(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    info: ShipInfoQuery,
    owners: Query<(&Position, &Rotation, &LinearVelocity, &Battery), With<Ship>>,
    mut lasers: Query<(Entity, &mut AlcLaser)>,
    mut crews: CrewQuery,
    mut lw: ResMut<super::LaserWorld>,
    assets: Res<AssetServer>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let mut dmg: Vec<(Entity, i32)> = Vec::new();
    for (e, mut l) in &mut lasers {
        l.step -= dt;
        if l.step <= 0.0 {
            l.step += 0.05;
            l.armed = true;
        }
        let owner = owners.get(l.owner).ok();
        if !l.released {
            let holding = owner.is_some_and(|o| o.3.current > 0) && inputs.pressed(l.slot, input::INPUT_FIRE);
            match owner {
                Some((op, or, ov, _)) if holding => {
                    l.pos = local(op.0, or, Vec2::new(0.0, 50.0));
                    l.dir = fwd(or);
                    let _ = ov;
                }
                _ => {
                    // Released: fly off along the ship's heading.
                    if let Some((_, or, ov, _)) = owner {
                        l.dir = fwd(or);
                        l.vel = l.dir * ALC_VEL + ov.0;
                    } else {
                        l.vel = l.dir * ALC_VEL;
                    }
                    l.released = true;
                }
            }
        }
        if l.released {
            let v = l.vel;
            l.pos += v * dt;
            l.vel *= (-ALC_DECCEL * dt).exp();
        }
        // Collision (once per 50 ms step): the line is cut at the hit.
        let mut hit = false;
        if l.armed {
            let ship = ray_ships(&ships, l.slot, l.pos, l.dir, l.len);
            let (pos, dir, len) = (l.pos, l.dir, l.len);
            if let Some(h) = lw.cast(pos, dir, ship.map_or(len, |s| s.1), l.slot).filter(|h| ship.is_none_or(|s| h.t < s.1)) {
                lw.strike(&mut commands, &assets, &h, pos + dir * h.t, 2);
                l.len = h.t;
                l.armed = false;
                hit = true;
            } else if let Some((s, t)) = ship {
                dmg.push((s.e, 2));
                l.len = t;
                l.armed = false;
                hit = true;
            }
        }
        if !l.released {
            if hit || l.len < l.olen {
                l.len /= 2.0;
            } else {
                l.len += ALC_GROWTH * dt;
            }
            l.olen = l.len;
        }
        if l.len < ALC_MIN_LEN || (l.released && l.vel.length() < ALC_MIN_SPEED) {
            commands.entity(e).sim_despawn();
        }
    }
    apply_damage(&mut crews, &dmg);
}

// ---------------------------------------------------------------------
// Arilou Trapper
// ---------------------------------------------------------------------

/// Arilou Trapper: a fast pellet, or — when cloaked — a homing trap that
/// freezes the victim until its battery is drained. Special toggles the
/// quasi-space cloak (half damage, invisible, faster). Crew regenerates
/// while the battery is full.
#[allow(clippy::type_complexity)]
fn tick_aritr(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(
        Entity,
        &Ship,
        &ShipClass,
        &Position,
        &Rotation,
        &LinearVelocity,
        &mut B1State,
        &mut Battery,
        &mut Crew,
        &mut ShipPhysicsDerived,
        Has<Invisible>,
    )>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, vel, mut st, mut batt, mut crew, mut derived, invisible) in &mut q {
        if *class != ShipClass::Aritr {
            continue;
        }
        // Half damage while cloaked: refund half of what was lost.
        let lost = st.last_crew - crew.current;
        if st.cloak && lost > 0 && crew.current > 0 {
            let taken_f = lost as f32 * 0.5 + st.resid;
            let taken = taken_f.floor();
            st.resid = taken_f - taken;
            crew.current += lost - taken as i32;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        let s = &ship.stats;
        let mut uncloak = false;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, 2) {
            if st.cloak {
                uncloak = true;
                let m = shot(
                    &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 64.0)), fwd(rot), Vec2::ZERO,
                    0.2 * 1000.0, 0, 60.0, sprite_path("aritr", "shot_b01.png"), 24.0,
                );
                commands.entity(m).insert((
                    Homing { target: ship.target, turn_rate: 40.0 },
                    AritrTrap { v: 200.0, step: 0.0, dist: 0.0 },
                ));
            } else {
                shot(
                    &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 64.0 / 3.0)), fwd(rot), vel.0,
                    100.0 * VEL, 2, 20.0 * RANGE / (100.0 * VEL), sprite_path("aritr", "shot_a01.png"), 12.0,
                );
            }
            batt.current -= 2;
            st.weapon_cd += frames_s(3.0);
        }
        if inputs.pressed(slot, input::INPUT_SPECIAL) && st.special_cd <= 0.0 {
            if st.cloak {
                uncloak = true;
                st.special_cd += frames_s(7.0);
            } else if batt.current >= 9 {
                st.cloak = true;
                batt.current -= 9;
                st.special_cd += frames_s(7.0);
            }
        }
        if uncloak && st.cloak {
            st.cloak = false;
            let sp = vel.0.length();
            if sp > s.speed_max * VEL {
                commands.entity(e).try_insert(OverspeedAllowance(sp));
            }
        }
        st.cloak_t = if st.cloak { (st.cloak_t + dt).min(0.3) } else { (st.cloak_t - dt).max(0.0) };
        let want_invis = st.cloak_t >= 0.3;
        if want_invis && !invisible {
            commands.entity(e).try_insert(Invisible);
        } else if !want_invis && invisible {
            commands.entity(e).try_remove::<Invisible>();
        }
        derived.speed_max = if st.cloak { 75.0 * VEL } else { s.speed_max * VEL };
        // Regeneration: one crew per 400 ms while the battery is full.
        if st.regen {
            if batt.current < batt.max || crew.current >= crew.max {
                st.regen = false;
            } else {
                st.regen_t -= dt;
                if st.regen_t < 0.0 {
                    crew.current += 1;
                    st.regen_t = 0.4;
                }
            }
        } else if crew.current < crew.max && batt.current == batt.max {
            st.regen = true;
            st.regen_t = 0.4;
        }
        st.last_crew = crew.current;
    }
}

/// Turning fires side thrusters (1/3 thrust, 135° off the nose);
/// left+right together backs the ship up at half thrust.
fn aritr_move(
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(&Ship, &ShipClass, &Rotation, &mut LinearVelocity)>,
) {
    let dt = time.delta_secs();
    for (ship, class, rot, mut vel) in &mut q {
        if *class != ShipClass::Aritr {
            continue;
        }
        let slot = ship.player_slot;
        let l = inputs.pressed(slot, input::INPUT_LEFT);
        let r = inputs.pressed(slot, input::INPUT_RIGHT);
        let a = crate::ship::sc2_accel(ship.stats.accel_rate, ship.stats.hotspot_rate) * dt;
        let max = ship.stats.speed_max * VEL;
        if l && r {
            accelerate_tw(&mut vel.0, -fwd(rot), a / 2.0, max);
        } else if l {
            accelerate_tw(&mut vel.0, turn(fwd(rot), -0.75 * PI), a / 3.0, max);
        } else if r {
            accelerate_tw(&mut vel.0, turn(fwd(rot), 0.75 * PI), a / 3.0, max);
        }
    }
}

fn tick_aritr_traps(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut q: Query<(Entity, &mut AritrTrap, &mut Projectile, &mut LinearVelocity)>,
) {
    let dt = time.delta_secs();
    let range = 20.0 * RANGE * 1.5;
    for (e, mut t, mut p, mut vel) in &mut q {
        // `v += accel` every 6 frames (150 ms).
        t.step += dt;
        while t.step >= 0.15 {
            t.step -= 0.15;
            t.v += 0.05 * 1000.0;
        }
        t.dist += t.v * dt;
        let d = vel.0.normalize_or(Vec2::Y);
        vel.0 = d * t.v;
        p.lifetime = 60.0;
        if t.dist >= range {
            commands.entity(e).sim_despawn();
        }
    }
}

/// Trapped ships: all controls frozen while the battery drains.
fn tick_trapped(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    mut q: Query<(Entity, &mut AritrTrapped, &mut Battery, Option<&ControlJam>)>,
) {
    let dt = time.delta_secs();
    for (e, mut t, mut batt, jam) in &mut q {
        if batt.current <= 0 {
            commands.entity(e).try_remove::<AritrTrapped>();
            continue;
        }
        if jam.map_or(true, |j| j.remaining < 0.06) {
            commands.entity(e).try_insert(ControlJam { mask: 0xff, remaining: 0.06 });
        }
        t.timer += dt;
        while t.timer >= t.period {
            t.timer -= t.period;
            batt.current = (batt.current - 1).max(0);
        }
    }
}

// ---------------------------------------------------------------------
// Arch Tempest
// ---------------------------------------------------------------------

/// Arch Tempest: a wave cannon that can't refire until the last wave has
/// travelled half its range. Hold special to lock the nose onto the
/// target; the turn keys then become strafing jets.
#[allow(clippy::type_complexity)]
fn tick_artem(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    waves: Query<&ArtemWave>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &LinearVelocity, &mut B1State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let speed = 90.0 * VEL;
    let range = 10.0 * RANGE;
    for (e, ship, class, pos, rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Artem {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if let Some(w) = st.linked {
            match waves.get(w) {
                Ok(wave) if wave.dist <= range / 2.0 => {}
                _ => {
                    st.ready = true;
                    st.linked = None;
                }
            }
        }
        if st.ready && gate(inputs.pressed(ship.player_slot, input::INPUT_FIRE), st.weapon_cd, &batt, 1) {
            let w = shot(
                &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 32.0)), fwd(rot), vel.0, speed, 1,
                range / speed, sprite_path("artem", "shot_a01.png"), 40.0,
            );
            commands.entity(w).insert(ArtemWave { dist: 0.0 });
            st.linked = Some(w);
            st.ready = false;
            batt.current -= 1;
            st.weapon_cd += frames_s(0.0);
        }
    }
}

fn tick_artem_waves(time: Res<Time<Physics>>, mut q: Query<(&mut ArtemWave, &LinearVelocity)>) {
    let dt = time.delta_secs();
    for (mut w, _) in &mut q {
        w.dist += 90.0 * VEL * dt;
    }
}

#[allow(clippy::type_complexity)]
fn artem_move(
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(
            &Ship,
            &ShipClass,
            &Position,
            &mut Rotation,
            &mut LinearVelocity,
            &mut AngularVelocity,
            &mut crate::ship::ThrustForce,
            &mut ConstantTorque,
        )>,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    for (ship, class, pos, mut rot, mut vel, mut av, mut force, mut torque) in &mut set.p1() {
        if *class != ShipClass::Artem {
            continue;
        }
        let slot = ship.player_slot;
        if !inputs.pressed(slot, input::INPUT_SPECIAL) {
            continue;
        }
        // Nose locked on the target; normal turning and thrust replaced.
        if let Some(t) = pick_target(&ships, ship, pos.0) {
            let to = md(pos.0, t.pos);
            if to.length_squared() > 1.0 {
                *rot = rotation_for(to);
            }
        }
        av.0 = 0.0;
        torque.0 = 0.0;
        force.0 = Vec2::ZERO;
        let l = inputs.pressed(slot, input::INPUT_LEFT);
        let r = inputs.pressed(slot, input::INPUT_RIGHT);
        let th = inputs.pressed(slot, input::INPUT_THRUST);
        let a = crate::ship::sc2_accel(ship.stats.accel_rate, ship.stats.hotspot_rate) * dt;
        let max = ship.stats.speed_max * VEL;
        let f = fwd(&rot);
        if th {
            let dir = if l && !r {
                turn(f, PI / 4.0)
            } else if r && !l {
                turn(f, -PI / 4.0)
            } else {
                f
            };
            accelerate_tw(&mut vel.0, dir, a, max);
        }
        if l && !r {
            accelerate_tw(&mut vel.0, turn(f, FRAC_PI_2), a, max);
        } else if r && !l {
            accelerate_tw(&mut vel.0, turn(f, -FRAC_PI_2), a, max);
        } else if l && r && !th {
            vel.0 = Vec2::ZERO;
        }
    }
}

// ---------------------------------------------------------------------
// Ayron Battleship
// ---------------------------------------------------------------------

const AYRON_LASER: Color = Color::srgb(0.2, 0.9, 0.9);

/// Ayron Battleship: a grid of 22 crewed compartments. Each compartment
/// adds crew and, while crewed, battery capacity, dynamo (recharge),
/// turning or thrust. Twin long lasers from the two front corners, six
/// automatic side cannons; special re-crews a random damaged compartment.
#[allow(clippy::type_complexity)]
fn tick_ayrbs(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    info: ShipInfoQuery,
    mut q: Query<(
        Entity,
        &Ship,
        &ShipClass,
        &mut B1State,
        &mut Battery,
        &mut Crew,
        &mut ShipPhysicsDerived,
        &mut RechargeTimer,
    )>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    for (e, ship, class, mut st, mut batt, mut crew, mut derived, mut recharge) in &mut q {
        if *class != ShipClass::Ayrbs {
            continue;
        }
        let Some(me) = ships.iter().find(|s| s.e == e).copied() else { continue };
        let rot = Rotation::radians(me.angle);
        let slot = ship.player_slot;
        let part_world = |k: usize| local(me.pos, &rot, ayron_part_local(k));
        // Route this tick's crew loss to the compartments that were hit:
        // projectile hits land on the crewed part nearest the impact; any
        // other loss on the part nearest the closest enemy. Overkill on a
        // part is absorbed (`AyronShipPart::handle_damage`).
        let mut lost = (st.last_crew - crew.current).max(0);
        let mut hits = std::mem::take(&mut st.hits);
        hits.sort_by_key(|h| (crate::rng::pos_key(h.0), h.1));
        let enemy_pt = nearest_enemy(&ships, slot, me.pos, f32::INFINITY).map_or(me.pos + fwd(&rot) * 1000.0, |s| s.pos);
        let apply = |st: &mut B1State, at: Vec2, d: i32| {
            let mut best: Option<(usize, f32)> = None;
            for k in 0..24 {
                if st.parts[k] <= 0 {
                    continue;
                }
                let dd = md(at, part_world(k)).length();
                if best.map_or(true, |b| dd < b.1) {
                    best = Some((k, dd));
                }
            }
            if let Some((k, _)) = best {
                st.parts[k] = (st.parts[k] - d).max(0);
            }
        };
        for (at, d) in hits {
            if lost <= 0 {
                break;
            }
            let d = d.min(lost);
            apply(&mut st, at, d);
            lost -= d;
        }
        if lost > 0 {
            apply(&mut st, enemy_pt, lost);
        }
        // Recompute the ship from its crewed compartments.
        let (mut c, mut b, mut dyn_, mut turning, mut thrust) = (0, 0, 0, 0, 0);
        for k in 0..24 {
            if st.parts[k] > 0 {
                let t = ayron_type(k).unwrap_or_default();
                c += st.parts[k];
                b += t.1;
                dyn_ += t.2;
                turning += t.3;
                thrust += t.4;
            }
        }
        crew.current = c;
        batt.max = b;
        batt.current = batt.current.min(b);
        let base = ShipPhysicsDerived::from_stats(&ship.stats, crate::ship::physics_spec(*class).collider_radius);
        derived.target_omega = base.target_omega * turning as f32;
        derived.thrust_force = base.thrust_force * thrust as f32;
        // Recharge: one point every `scale_frames(20) / dynamos`.
        recharge.remaining_s = 1.0e9;
        if dyn_ > 0 {
            st.recharge_t -= dt;
            while st.recharge_t <= 0.0 {
                batt.current = (batt.current + 1).min(batt.max);
                st.recharge_t += frames_s(20.0) / dyn_ as f32;
            }
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, 1) {
            let dy = (AYRON_NY / 2) as f32 * AYRON_W - 25.0;
            if st.parts[0] > 0 {
                laser(&mut commands, e, slot, e, Vec2::new(-75.0, dy), 0.0, None, 25.0 * RANGE, 1, frames_s(1.0), AYRON_LASER, me.pos);
            }
            if st.parts[AYRON_NX - 1] > 0 {
                laser(&mut commands, e, slot, e, Vec2::new(75.0, dy), 0.0, None, 25.0 * RANGE, 1, frames_s(1.0), AYRON_LASER, me.pos);
            }
            batt.current -= 1;
            st.weapon_cd += frames_s(1.0);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, 10) {
            let damaged: Vec<usize> = (0..24)
                .filter(|k| ayron_type(*k).is_some_and(|t| st.parts[*k] < t.0))
                .collect();
            if !damaged.is_empty() {
                let mut rng = rand.keyed(crate::rng::salt("ayrbs-recrew"), crate::rng::ship_key(slot, me.pos));
                let k = damaged[rng.usize_range(0..damaged.len())];
                st.parts[k] += 1;
                crew.current += 1;
                batt.current -= 10;
                st.special_cd += frames_s(40.0);
            }
        }
        // Auto-guns: each tracks the nearest enemy ship within its ±60°
        // arc and 750 units, firing every 0.5 s for 1 battery.
        for (g, (k, center)) in AYRON_GUNS.iter().enumerate() {
            st.gun_cd[g] = (st.gun_cd[g] - dt).max(0.0);
            if st.parts[*k] <= 0 {
                continue;
            }
            let gpos = part_world(*k);
            let neutral = turn(fwd(&rot), -center * DEG);
            let mut best: Option<(f32, f32)> = None;
            for s in ships.iter().filter(|s| crate::ship::hostile(s.slot, slot) && !s.invisible) {
                let to = md(gpos, s.pos);
                let d = to.length();
                let da = angle_between(neutral, to);
                if d < 750.0 && da.abs() < 60.0 * DEG && best.map_or(true, |b| d < b.0) {
                    best = Some((d, da));
                }
            }
            st.gun_ang[g] = best.map_or(0.0, |b| b.1);
            if best.is_some() && batt.current > 1 && st.gun_cd[g] <= 0.0 {
                let dir = turn(neutral, st.gun_ang[g]);
                shot(&mut commands, &assets, e, gpos, dir, Vec2::ZERO, 1000.0, 1, 1.0, sprite_path("ayrbs", "shot_b01.png"), 10.0);
                st.gun_cd[g] = 0.5;
                batt.current -= 1;
            }
        }
        st.last_crew = crew.current;
    }
}

// ---------------------------------------------------------------------
// Bahoid Buzzsaw
// ---------------------------------------------------------------------

const BAHBU_GREEN: Color = Color::srgb(0.33, 1.0, 0.33);
/// 0.8°/ms spin while the saw runs.
const BAHBU_SPIN: f32 = 0.8 * DEG * 1000.0;

/// Six short lasers, one from each hexagon corner, each 60° further round.
fn bahbu_saw(commands: &mut Commands, owner: Entity, slot: usize, anchor: Entity, at: Vec2, life: f32) {
    let (w, h) = (60.0_f32, 60.0_f32);
    let (xo, yo) = (0.866_025_4_f32, 0.5_f32);
    let pts = [
        Vec2::new(0.0, h / 2.0),
        Vec2::new(w / 2.0 * xo, h / 2.0 * yo),
        Vec2::new(w / 2.0 * xo, -h / 2.0 * yo),
        Vec2::new(0.0, -h / 2.0),
        Vec2::new(-w / 2.0 * xo, -h / 2.0 * yo),
        Vec2::new(-w / 2.0 * xo, h / 2.0 * yo),
    ];
    for (i, p) in pts.into_iter().enumerate() {
        let rel = -((i + 1) as f32) * 60.0 * DEG;
        laser(commands, owner, slot, anchor, p, rel, None, 2.0 * RANGE, 1, life, BAHBU_GREEN, at);
    }
}

/// Bahoid: holding fire spins the ship like a saw blade (no steering)
/// with six short lasers; special drops a stationary saw mine (max 2)
/// that spins up its own lasers whenever an enemy is within 20 range.
/// Fly back over a mine to pick it up.
#[allow(clippy::type_complexity)]
fn tick_bahbu(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mines: Query<&B1Object>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut B1State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut st, mut batt) in &mut q {
        if *class != ShipClass::Bahbu {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, 0) {
            bahbu_saw(&mut commands, e, slot, e, pos.0, frames_s(0.0));
            st.weapon_cd += frames_s(0.0);
        }
        let count = mines.iter().filter(|m| m.owner == e && m.kind == ObjKind::BuzzMine).count();
        if count < 2 && gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, 4) {
            commands.spawn((
                B1Object { owner: e, slot, kind: ObjKind::BuzzMine, armour: 10, radius: 15.0, age: 0.0, timer: 0.0, flag: false },
                // `BahaoidBabyBuzzsaw`: an AnimatedShot (damage 0, [Special]
                // Armour 10) — enemy shots pass through it, wearing it down.
                super::TwlHittable { boom: 20.0, ..super::TwlHittable::shot(slot, 15.0, 10, 0) },
                Position(pos.0),
                *rot,
                Sprite {
                    image: assets.load(sprite_path("bahbu", "shot_b01.png")),
                    custom_size: Some(Vec2::splat(30.0)),
                    ..default()
                },
                Transform::from_translation(pos.0.extend(0.4)),
            ));
            batt.current -= 4;
            st.special_cd += frames_s(10.0);
        }
    }
}

fn bahbu_move(
    inputs: Res<input::SlotInputs>,
    mut q: Query<(&Ship, &ShipClass, &mut AngularVelocity, &mut ConstantTorque)>,
) {
    for (ship, class, mut av, mut torque) in &mut q {
        if *class != ShipClass::Bahbu || !inputs.pressed(ship.player_slot, input::INPUT_FIRE) {
            continue;
        }
        // `can_turn = FALSE; turn_step += weaponSpeed` — spins clockwise.
        av.0 = -BAHBU_SPIN;
        torque.0 = 0.0;
    }
}

// ---------------------------------------------------------------------
// Batha Deviant
// ---------------------------------------------------------------------

/// Batha: slow homing plasma missiles; special brakes the ship and puffs
/// a gas cloud that lures one enemy homing missile away. Quirk: an
/// anti-gravity field (stronger with more battery) pushes everything not
/// dead ahead away; the battery drains as the ship travels; ramming
/// hurts both ships.
#[allow(clippy::type_complexity)]
fn tick_batde(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    homers: Query<(Entity, &Projectile, &Homing, &Position)>,
    owners: Query<&Ship, Without<Projectile>>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &Rotation, &mut LinearVelocity, &mut B1State, &mut Battery), Without<Projectile>>,
) {
    let dt = time.delta_secs();
    for (e, ship, class, pos, rot, mut vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Batde {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, 6) {
            let speed = 70.0 * VEL;
            let m = shot(
                &mut commands, &assets, e, local(pos.0, rot, Vec2::new(0.0, 45.0)), fwd(rot), vel.0, speed, 3,
                45.0 * RANGE / speed, sprite_path("batde", "shot_a01.png"), 16.0,
            );
            commands.entity(m).insert(Homing { target: ship.target, turn_rate: sc2_turning(12.0) });
            batt.current -= 6;
            st.weapon_cd += frames_s(6.0);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, 1) {
            // `vel *= 1 - 5·frame_time·1e-3` (25 ms frames).
            vel.0 *= 1.0 - 5.0 * 0.025;
            let mut rng = rand.keyed(crate::rng::salt("batde-cloud"), crate::rng::ship_key(slot, pos.0));
            let r = 50.0 + rng.f32() * 50.0;
            let at = pos.0 + Vec2::from_angle(rng.f32() * TAU) * r;
            let cloud = commands
                .spawn((
                    B1Object { owner: e, slot, kind: ObjKind::Cloud, armour: 1, radius: 14.0, age: 0.0, timer: 0.0, flag: false },
                    // `BathaCloud::handle_damage`: any laser hit pops it
                    // (enemy-shot contacts stay in `tick_objects`).
                    super::TwlHittable { slot, radius: 14.0, armour: 1, damage: 0, blocks: false, shots: false, planet: true, despawn: true, boom: 0.0 },
                    Position(at),
                    *rot,
                    Sprite {
                        image: assets.load(sprite_path("batde", "shot_b01.png")),
                        custom_size: Some(Vec2::splat(32.0)),
                        ..default()
                    },
                    Transform::from_translation(at.extend(0.4)),
                ))
                .id();
            // Lure the nearest enemy homing missile locked on us.
            let lure = homers
                .iter()
                .filter(|(_, p, h, hp)| {
                    h.target == Some(e)
                        && owners.get(p.owner).map_or(true, |o| crate::ship::hostile(o.player_slot, slot))
                        && md(at, hp.0).length() < 1000.0
                })
                .min_by_key(|(_, _, _, hp)| (md(at, hp.0).length().to_bits(), crate::rng::pos_key(hp.0)));
            if let Some((me, _, h, _)) = lure {
                commands.entity(me).try_remove::<Homing>().try_insert(B1Decoy { cloud, turn_rate: h.turn_rate });
            }
            batt.current -= 1;
            st.special_cd += frames_s(0.25);
        }
        // Battery leaks one point per 80 units travelled.
        st.drain_dist += vel.0.length() * dt;
        while st.drain_dist > 80.0 {
            batt.current = (batt.current - 1).max(0);
            st.drain_dist -= 80.0;
        }
    }
}

/// Anti-gravity field. Pushes are collected and applied in a fixed order
/// (pusher slot, then target position) so several fields never race.
#[allow(clippy::type_complexity)]
fn batde_field(
    time: Res<Time<Physics>>,
    mut set: ParamSet<(
        ShipInfoQuery,
        Query<(&Ship, &ShipClass, &Position, &Rotation, &Battery)>,
        Query<(Entity, &Position, &mut LinearVelocity), Or<(With<Ship>, With<Asteroid>)>>,
    )>,
    planets: Query<&Position, With<Planet>>,
) {
    let dt = time.delta_secs();
    let ships = gather(&set.p0());
    let well = 15.0 * RANGE;
    let grav_range = 25.0 * RANGE;
    let mut bathas: Vec<(usize, Entity, Vec2, Vec2, f32, f32)> = Vec::new();
    for s in ships.iter().filter(|s| s.class == ShipClass::Batde) {
        if let Ok((ship, _, _, rot, batt)) = set.p1().get(s.e) {
            let g = ACC * (0.05 + 0.95 * batt.current as f32 / batt.max.max(1) as f32);
            bathas.push((ship.player_slot, s.e, s.pos, fwd(rot), g, ship.stats.speed_max * VEL));
        }
    }
    if bathas.is_empty() {
        return;
    }
    let mut objects: Vec<(u64, Entity, Vec2, bool)> = Vec::new();
    for (e, p, _) in set.p2().iter() {
        objects.push((crate::rng::pos_key(p.0), e, p.0, false));
    }
    let planet_pos: Vec<Vec2> = planets.iter().map(|p| p.0).collect();
    objects.sort_by_key(|o| o.0);
    let mut pushes: Vec<(usize, u64, Entity, Vec2)> = Vec::new();
    let mut self_dv: Vec<(usize, Entity, Vec<Vec2>, f32)> = Vec::new();
    for (slot, me, mpos, f, g, smax) in &bathas {
        let mut mine: Vec<Vec2> = Vec::new();
        let mut consider = |opos: Vec2, planet: bool, key: u64, oe: Option<Entity>| {
            let vd = md(opos, *mpos); // from object to me
            let r = vd.length();
            if !(1.0..=grav_range).contains(&r) {
                return;
            }
            let rs = r / well;
            let mut bb = if rs > 1.0 { 1.0 / (rs * rs.sqrt()) } else { 1.0 };
            let ang = angle_between(*f, -vd);
            bb *= (0.5 * ang).sin().abs();
            let vacc = -(vd / r) * g * bb * dt; // away from me, for the object
            if let Some(oe) = oe {
                pushes.push((*slot, key, oe, vacc));
            }
            if planet {
                mine.push(-vacc);
            }
            mine.push(-vacc);
        };
        for (key, oe, opos, _) in &objects {
            if oe == me {
                continue;
            }
            consider(*opos, false, *key, Some(*oe));
        }
        for pp in &planet_pos {
            consider(*pp, true, crate::rng::pos_key(*pp), None);
        }
        self_dv.push((*slot, *me, mine, *smax));
    }
    pushes.sort_by_key(|p| (p.0, p.1));
    self_dv.sort_by_key(|s| s.0);
    let mut bodies = set.p2();
    for (_, _, oe, dv) in pushes {
        if let Ok((_, _, mut v)) = bodies.get_mut(oe) {
            v.0 += dv;
        }
    }
    for (_, me, dvs, smax) in self_dv {
        if let Ok((_, _, mut v)) = bodies.get_mut(me) {
            for dv in dvs {
                v.0 += dv;
                let l = v.0.length();
                if l > smax {
                    v.0 *= smax / l;
                }
            }
        }
    }
}

/// Lured missiles chase their cloud; once it's gone they home again.
fn tick_decoys(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    clouds: Query<&Position, With<B1Object>>,
    mut q: Query<(Entity, &B1Decoy, &Position, &mut LinearVelocity), Without<B1Object>>,
) {
    let dt = time.delta_secs();
    for (e, d, pos, mut vel) in &mut q {
        let Ok(cp) = clouds.get(d.cloud) else {
            commands.entity(e).try_remove::<B1Decoy>().try_insert(Homing { target: None, turn_rate: d.turn_rate });
            continue;
        };
        let speed = vel.0.length();
        let to = md(pos.0, cp.0);
        if speed <= 0.0 || to.length_squared() == 0.0 {
            continue;
        }
        let cur = vel.0 / speed;
        let a = angle_between(cur, to.normalize());
        let max = d.turn_rate * dt;
        vel.0 = turn(cur, a.clamp(-max, max)) * speed;
    }
}

// ---------------------------------------------------------------------
// Collision hooks (run before the generic projectile handler)
// ---------------------------------------------------------------------

/// Reads contacts before `handle_projectile_hits` despawns projectiles:
/// Arilou traps, Chmmr marks, Bogg rocket kicks, Ayron impact points and
/// Batha ramming damage.
#[allow(clippy::type_complexity)]
fn b1_collisions(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut reader: MessageReader<CollisionStart>,
    projectiles: Query<(&Projectile, &Position, Has<AritrTrap>, Has<ChmbMissile>, Has<BoggMissile>)>,
    asteroids: Query<&Position, (With<Asteroid>, Without<Projectile>)>,
    planets: Query<(), With<Planet>>,
    mut ships: Query<
        (&Ship, &ShipClass, &Position, Option<&mut B1State>, &mut LinearVelocity, &mut Crew, Option<&ShieldActive>, Option<&mut ChmbMarks>),
        Without<Projectile>,
    >,
) {
    let mut kicks: Vec<(u64, Entity, Vec2)> = Vec::new();
    let mut dmg: Vec<(Entity, i32)> = Vec::new();
    let mut marks: Vec<Entity> = Vec::new();
    let mut gone: Vec<Entity> = Vec::new();
    for ev in reader.read() {
        for (a, b) in [(ev.collider1, ev.collider2), (ev.collider2, ev.collider1)] {
            if let Ok((p, ppos, trap, chmb, bogg)) = projectiles.get(a) {
                let firer = ships.get(p.owner).map(|s| s.0.player_slot).ok();
                let Ok((victim, vclass, vpos, vstate, ..)) = ships.get_mut(b) else { continue };
                if firer.is_some_and(|f| !crate::ship::hostile(f, victim.player_slot)) {
                    continue;
                }
                let vslot = victim.player_slot;
                let vstats = victim.stats.clone();
                let vpos = vpos.0;
                if *vclass == ShipClass::Ayrbs {
                    if let Some(mut st) = vstate {
                        st.hits.push((ppos.0, p.damage));
                    }
                }
                if trap {
                    // `trapShip`: drain 1 battery per `drainDelay` frames,
                    // faster if the victim would out-recharge it.
                    let rr_ms = (vstats.recharge_rate + 1.0) * 50.0;
                    let mut delay = 4;
                    while (rr_ms as i32) < vstats.recharge_amount * delay * 25 {
                        delay -= 1;
                        if delay < 1 {
                            delay = 1;
                            break;
                        }
                    }
                    let _ = vslot;
                    commands.entity(b).try_insert(AritrTrapped { period: delay as f32 * 0.025, timer: 0.0 });
                }
                if chmb {
                    marks.push(b);
                }
                if bogg {
                    let dir = md(ppos.0, vpos).normalize_or_zero();
                    kicks.push((crate::rng::pos_key(ppos.0), b, dir * (90.0 * VEL / vstats.mass.max(0.1))));
                }
                continue;
            }
            // Batha ramming.
            let Ok((s, class, ..)) = ships.get(a) else { continue };
            if *class != ShipClass::Batde {
                continue;
            }
            let _ = s;
            if ships.get(b).is_ok() {
                dmg.push((a, 4));
                dmg.push((b, 4));
            } else if let Ok(ap) = asteroids.get(b) {
                dmg.push((a, 1));
                if !gone.contains(&b) {
                    gone.push(b);
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ap.0, 24.0);
                    commands.entity(b).sim_despawn();
                }
            } else if planets.get(b).is_ok() {
                dmg.push((a, 8));
            }
        }
    }
    kicks.sort_by_key(|k| k.0);
    for (_, e, dv) in kicks {
        if let Ok((.., mut v, _, _, _)) = ships.get_mut(e) {
            let dir = dv.normalize_or_zero();
            accelerate_tw(&mut v.0, dir, dv.length(), 23.0 * VEL);
        }
    }
    for (e, d) in dmg {
        if let Ok((.., mut c, sh, _)) = ships.get_mut(e) {
            hurt(&mut c, sh, d);
        }
    }
    for e in marks {
        if let Ok((.., Some(mut m))) = ships.get_mut(e) {
            m.0 += 1;
        } else {
            // First mark: insert (several in one tick count as one more
            // each via the loop above on later ticks; first is enough).
            commands.entity(e).try_insert(ChmbMarks(1));
        }
    }
}

// ---------------------------------------------------------------------
// Bipole Katamaran
// ---------------------------------------------------------------------

const BIPKA_TETHER: Color = Color::srgb(1.0, 0.25, 0.25);
const BIPKA_MIN: f32 = 48.0;
const BIPKA_MAX: f32 = 500.0;

/// Bipole: two hulls joined by a damaging laser tether. Fire launches
/// missiles alternately from each hull; special spreads the hulls apart
/// (the gap slowly closes again). Steering is by differential thrust.
/// When one hull is destroyed the other flies on alone.
#[allow(clippy::type_complexity)]
fn tick_bipka(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut hulls: Query<(Entity, &B1Hull, &Position, &Rotation, &LinearVelocity, &mut Crew), Without<Ship>>,
    mut q: Query<
        (Entity, &Ship, &ShipClass, &mut Position, &Rotation, &mut LinearVelocity, &mut B1State, &mut Battery, &mut Crew),
        Without<B1Hull>,
    >,
) {
    let dt = time.delta_secs();
    // Orphaned hulls.
    for (he, h, ..) in &hulls {
        if q.get(h.owner).is_err() {
            commands.entity(he).sim_despawn();
        }
    }
    for (e, ship, class, mut pos, rot, mut vel, mut st, mut batt, mut crew) in &mut q {
        if *class != ShipClass::Bipka {
            continue;
        }
        let slot = ship.player_slot;
        if !st.hull_spawned {
            st.hull_spawned = true;
            let at = local(pos.0, rot, Vec2::new(BIPKA_MIN, 0.0));
            let mut layers = crate::ship::ship_layers(slot);
            // The two hulls never collide with each other.
            layers.filters = LayerMask(layers.filters.0 & !(1u32 << (1 + slot.min(3))));
            let h = commands
                .spawn((
                    B1Hull { owner: e, slot },
                    Crew { current: 12, max: 12 },
                    RigidBody::Dynamic,
                    Collider::circle(20.0),
                    Mass(ship.stats.mass.max(0.5)),
                    layers,
                    Position(at),
                    *rot,
                    LinearVelocity(vel.0),
                    AngularVelocity::ZERO,
                    LinearDamping(0.0),
                    AngularDamping(0.0),
                    CollisionEventsEnabled,
                    Sprite {
                        image: assets.load(sprite_path("bipka", "shot_b01.png")),
                        custom_size: Some(Vec2::splat(80.0)),
                        ..default()
                    },
                    Transform::from_translation(at.extend(0.0)),
                ))
                .id();
            st.linked = Some(h);
            st.oangle = angle_of(rot);
            // The hull exists from the next tick on.
            continue;
        }
        // Crew bookkeeping: hits on the main entity are the left hull's.
        let lost_left = (st.last_crew - crew.current).max(0);
        st.left_crew -= lost_left;
        let hull = st.linked.and_then(|h| hulls.get_mut(h).ok());
        let right_crew = hull.as_ref().map_or(0, |h| h.5.current);
        if st.single == 0 {
            if st.left_crew <= 0 && right_crew > 0 {
                // The left hull is gone: the right one carries on alone.
                if let Some((he, _, hp, _, hv, _)) = hull {
                    pos.0 = hp.0;
                    vel.0 = hv.0;
                    commands.entity(he).sim_despawn();
                }
                st.single = 2;
                st.left_crew = 0;
                let frames: Vec<Handle<Image>> = (1..=64).map(|i| assets.load(sprite_path("bipka", &format!("shot_b{i:02}.png")))).collect();
                commands.entity(e).try_insert(ShipFrames::classic(frames));
                st.linked = None;
                st.left_crew = right_crew;
            } else if right_crew <= 0 {
                if let Some((he, ..)) = hull {
                    commands.entity(he).sim_despawn();
                }
                st.single = 1;
                st.linked = None;
            }
        }
        let total = if st.single == 0 { st.left_crew.max(0) + right_crew } else { st.left_crew.max(0) };
        crew.current = total;
        st.last_crew = crew.current;

        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let speed = 87.0 * VEL;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, 2) {
            // Each activation toggles both hulls' `shooting`; they take turns.
            let from_left = st.single == 1 || (st.single == 0 && st.shoot_left);
            let src = if st.single == 0 && !from_left {
                st.linked.and_then(|h| hulls.get(h).ok()).map(|h| (h.2 .0, *h.3, h.4 .0))
            } else {
                None
            };
            let (spos, srot, svel) = src.unwrap_or((pos.0, *rot, vel.0));
            shot(
                &mut commands, &assets, e, local(spos, &srot, Vec2::new(0.0, 40.0)), fwd(&srot), svel, speed, 1,
                21.0 * RANGE / speed, sprite_path("bipka", "shot_a01.png"), 25.0,
            );
            if st.single == 0 {
                st.shoot_left = !st.shoot_left;
            }
            batt.current -= 2;
            st.weapon_cd += frames_s(1.0);
        }
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        if st.single == 0 {
            if gate(special, st.special_cd, &batt, 2) && st.range < BIPKA_MAX {
                st.range = (st.range + 24.0).min(BIPKA_MAX);
                batt.current -= 2;
                st.special_cd += frames_s(0.0);
            }
            if st.range > BIPKA_MIN {
                st.range -= 0.075 * 1000.0 * dt;
            }
            st.range = st.range.clamp(BIPKA_MIN, BIPKA_MAX);
        } else if gate(special, st.special_cd, &batt, 1) && vel.0 != Vec2::ZERO {
            // A lone hull's special is a brake.
            let old = vel.0;
            let brake = crate::ship::sc2_accel(ship.stats.accel_rate, ship.stats.hotspot_rate) * 0.5 * 0.025;
            let d = old.normalize();
            accelerate_tw(&mut vel.0, d, -brake, ship.stats.speed_max * VEL);
            if vel.0.dot(old) < 0.0 {
                vel.0 = Vec2::ZERO;
            }
            batt.current -= 1;
            st.special_cd += frames_s(0.0);
        }
    }
}

/// Tether damage + hull coordination (runs after the generic input so it
/// can replace turning and thrust while both hulls live).
#[allow(clippy::type_complexity)]
fn bipka_move(
    time: Res<Time<Physics>>,
    inputs: Res<input::SlotInputs>,
    mut set: ParamSet<(ShipInfoQuery, BipkaQ)>,
    mut hulls: Query<(&B1Hull, &Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity), Without<Ship>>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>), With<Ship>>,
) {
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    let ships = gather(&set.p0());
    let mut dmg: Vec<(Entity, i32)> = Vec::new();
    for (ship, class, lpos, mut lrot, mut lvel, mut lav, mut force, mut torque, mut st) in &mut set.p1() {
        if *class != ShipClass::Bipka || st.single != 0 {
            continue;
        }
        let Some(he) = st.linked else { continue };
        let Ok((_, rpos, mut rrot, mut rvel, mut rav)) = hulls.get_mut(he) else { continue };
        let slot = ship.player_slot;
        let a = crate::ship::sc2_accel(ship.stats.accel_rate, ship.stats.hotspot_rate);
        let smax = ship.stats.speed_max * VEL;
        let l = inputs.pressed(slot, input::INPUT_LEFT);
        let r = inputs.pressed(slot, input::INPUT_RIGHT);
        let th = inputs.pressed(slot, input::INPUT_THRUST);
        force.0 = Vec2::ZERO;
        torque.0 = 0.0;
        let f = fwd(&lrot);
        // `calculate_thrust` / `calculate_turn_*`: differential thrust.
        if th && !l && !r {
            accelerate_tw(&mut lvel.0, f, a * dt, smax);
            accelerate_tw(&mut rvel.0, f, a * dt, smax);
        }
        if l {
            accelerate_tw(&mut lvel.0, f, -0.5 * a * dt, smax);
            accelerate_tw(&mut rvel.0, f, a * dt, smax);
        }
        if r {
            accelerate_tw(&mut lvel.0, f, a * dt, smax);
            accelerate_tw(&mut rvel.0, f, -0.5 * a * dt, smax);
        }
        // Heading: perpendicular to the tether.
        let lr = md(lpos.0, rpos.0);
        let d = lr.length().max(1e-3);
        let nf = turn(lr / d, FRAC_PI_2);
        let angle = nf.y.atan2(nf.x) - FRAC_PI_2;
        *lrot = Rotation::radians(angle);
        *rrot = *lrot;
        lav.0 = 0.0;
        rav.0 = 0.0;
        // Damp spinning (`extraMaxSpin` is effectively 0 in TW).
        let dangle = wrap_pi(angle - st.oangle);
        st.oangle = angle;
        let k = dangle / DEG * 0.0025 * a;
        accelerate_tw(&mut lvel.0, nf, k, 0.5 * smax);
        accelerate_tw(&mut rvel.0, nf, -k, 0.5 * smax);
        // Keep the gap near `range` (BIPOLE_STABILITY = 0.4).
        let dist = d - st.range;
        let dd = dist - st.od;
        st.od = dist;
        let to_r = lr / d;
        let big = 1.0e6;
        if dist > 0.0 {
            if dd < dist {
                accelerate_tw(&mut lvel.0, to_r, 0.4 * dist * a * dt, smax);
                accelerate_tw(&mut rvel.0, -to_r, 0.4 * dist * a * dt, smax);
            } else if dd > dist {
                accelerate_tw(&mut lvel.0, -to_r, 0.4 * dd * a * dt, smax);
                accelerate_tw(&mut rvel.0, to_r, 0.4 * dd * a * dt, smax);
            }
        } else if dist < 0.0 {
            if dd < dist {
                accelerate_tw(&mut lvel.0, -to_r, 0.4 * dist * a * dt, big);
                accelerate_tw(&mut rvel.0, to_r, 0.4 * dist * a * dt, big);
            } else if dd > dist {
                accelerate_tw(&mut lvel.0, to_r, 0.4 * dd * a * dt, big);
                accelerate_tw(&mut rvel.0, -to_r, 0.4 * dd * a * dt, big);
            }
        }
        // Tether: 0.033 damage/ms, carried as a fraction; two lines (at the
        // hull and 10 units ahead), each hurting the first enemy it crosses.
        let total = 0.033 * dt * 1000.0 + st.resid;
        let n = total.floor();
        st.resid = total - n;
        if n >= 1.0 {
            for off in [0.0, 10.0] {
                let o = lpos.0 + nf * off;
                if let Some((s, _)) = ray_ships(&ships, slot, o, to_r, d) {
                    dmg.push((s.e, n as i32));
                }
            }
        }
    }
    for (e, d) in dmg {
        if let Ok((mut c, sh)) = crews.get_mut(e) {
            hurt(&mut c, sh, d);
        }
    }
}

type BipkaQ<'w, 's> = Query<
    'w,
    's,
    (
        &'static Ship,
        &'static ShipClass,
        &'static Position,
        &'static mut Rotation,
        &'static mut LinearVelocity,
        &'static mut AngularVelocity,
        &'static mut crate::ship::ThrustForce,
        &'static mut ConstantTorque,
        &'static mut B1State,
    ),
    Without<B1Hull>,
>;

// ---------------------------------------------------------------------
// Bogg Centurion
// ---------------------------------------------------------------------

/// Bogg: a gatling gun that spins up before it fires invisible tracer
/// rounds (random spread and reach); special launches a pair of rockets
/// (from alternating pod slots) that kick what they hit. Thrusting
/// leaves a scorching exhaust. Other Bogg Centurions nearby (the herd)
/// cut damage taken by 25 % (one) or 50 % (two or more).
#[allow(clippy::type_complexity)]
fn tick_bogce(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    info: ShipInfoQuery,
    mut q: Query<(Entity, &Ship, &ShipClass, &mut B1State, &mut Battery, &mut Crew), Without<Projectile>>,
    mut crews: Query<(&mut Crew, Option<&ShieldActive>), (Without<B1State>, Without<Projectile>)>,
    mut lw: ResMut<super::LaserWorld>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let weapon_rate = frames_s(1.5);
    let mut dmg: Vec<(Entity, i32)> = Vec::new();
    for (e, ship, class, mut st, mut batt, mut crew) in &mut q {
        if *class != ShipClass::Bogce {
            continue;
        }
        let Some(me) = ships.iter().find(|s| s.e == e).copied() else { continue };
        let rot = Rotation::radians(me.angle);
        let slot = ship.player_slot;
        let mut rng = rand.keyed(crate::rng::salt("bogce"), crate::rng::ship_key(slot, me.pos));
        // Herd damage sharing.
        st.links = ships
            .iter()
            .filter(|s| s.e != e && s.class == ShipClass::Bogce && md(me.pos, s.pos).length() < 40.0 * RANGE)
            .count() as i32;
        let lost = st.last_crew - crew.current;
        if lost > 0 && st.links > 0 && crew.current > 0 {
            let d = lost as f32 * if st.links < 2 { 0.75 } else { 0.5 };
            let mut tot = d.floor();
            st.resid += d - tot;
            let extra = st.resid.floor();
            tot += extra;
            st.resid -= extra;
            crew.current += lost - tot as i32;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let fire = inputs.pressed(slot, input::INPUT_FIRE);
        // Fires once per barrel revolution at full speed.
        if gate(fire, st.weapon_cd, &batt, 1) && st.gun_phase < st.old_phase && st.full_speed && st.delay >= 0.05 {
            let r = 1.0 - rng.f32() * 2.0;
            let reach = 17.0 * RANGE * rng.f32().sqrt();
            let from = local(me.pos, &rot, Vec2::new(8.0 + 8.0 * r, 21.0));
            let dir = turn(fwd(&rot), -r * 5.0 * DEG);
            let ship = ray_ships(&ships, slot, from, dir, reach);
            let (len, ship_hit) = lw.trace(&mut commands, &assets, from, dir, reach, slot, ship.map(|h| h.1), 2);
            if let (true, Some((s, t))) = (ship_hit, ship) {
                dmg.push((s.e, 2));
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, from + dir * t, 8.0);
            }
            // A faint tracer so the stream is visible.
            commands.spawn((
                B1Laser {
                    owner: e,
                    slot,
                    anchor: e,
                    local: Vec2::ZERO,
                    rel_angle: 0.0,
                    target: None,
                    range: 0.0,
                    damage: 0,
                    life: 0.05,
                    color: Color::srgba(1.0, 0.8, 0.4, 0.5),
                    from,
                    dir,
                    len,
                },
                Sprite::from_color(Color::srgba(1.0, 0.8, 0.4, 0.5), Vec2::ZERO),
                Transform::from_translation(from.extend(0.45)),
                BoggTracer,
            ));
            batt.current -= 1;
            st.weapon_cd += weapon_rate;
        }
        // Barrel spin-up / spin-down.
        if fire && !(batt.current < 1 || st.slowing) {
            st.gun_speed += dt / 0.2;
        } else {
            st.slowing = true;
            st.full_speed = false;
            st.delay = 0.0;
            st.gun_speed -= dt / 1.1;
        }
        if st.gun_speed >= 1.0 {
            st.full_speed = true;
            st.gun_speed = 1.0;
            if st.delay < 0.05 {
                st.delay += dt;
            }
        } else if st.gun_speed <= 0.0 && st.slowing {
            st.gun_speed = 0.0;
            st.slowing = false;
        }
        st.gun_pos += dt * st.gun_speed / weapon_rate;
        while st.gun_pos >= 1.0 {
            st.gun_pos -= 1.0;
        }
        st.old_phase = st.gun_phase;
        st.gun_phase = (st.gun_pos * 8.0).floor() as i32;
        // Rockets.
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, 7) {
            let dx = 19.0 + 6.3 * st.slot_n as f32;
            let dy = 2.0 * st.slot_n as f32;
            for x in [dx, -dx] {
                let m = shot(
                    &mut commands, &assets, e, local(me.pos, &rot, Vec2::new(x, dy)), fwd(&rot), me.vel, 0.0, 3, 2.0,
                    sprite_path("bogce", "shot_c000_bmp.png"), 20.0,
                );
                commands.entity(m).insert(BoggMissile { fuel: 1.5, dir: fwd(&rot) });
            }
            st.slot_n -= 1;
            if st.slot_n < 0 {
                st.slot_n = 2;
            }
            batt.current -= 7;
            st.special_cd += frames_s(2.5);
        }
        // Exhaust: puffs behind the engines; 40 % of them scorch (1 dmg).
        if st.exhaust_t > 0.0 {
            st.exhaust_t -= dt;
        } else if inputs.pressed(slot, input::INPUT_THRUST) {
            st.exhaust_t += 0.025;
            if st.exhaust_n < 7 {
                st.exhaust_n += 1;
            }
            let life = st.exhaust_n as f32 * 0.025;
            for x in [-8.5, 9.5] {
                let at = local(me.pos, &rot, Vec2::new(x, -36.0));
                let v = me.vel - fwd(&rot) * 25.0 * VEL;
                let frame = format!("shot_x{}_{:03}_bmp.png", rng.usize_range(0..4), 9 - (st.exhaust_n as usize).min(9));
                if rng.u32_exclusive(0..100) < 40 {
                    let s = shot(&mut commands, &assets, e, at, v.normalize_or_zero(), Vec2::ZERO, v.length(), 1, life, sprite_path("bogce", &frame), 14.0);
                    commands.entity(s).insert(LinearDamping(2.0));
                } else {
                    commands.spawn((
                        B1Fx { life, decay: 2.0 },
                        Sprite { image: assets.load(sprite_path("bogce", &frame)), custom_size: Some(Vec2::splat(14.0)), ..default() },
                        Transform::from_translation(at.extend(0.3)),
                        RigidBody::Kinematic,
                        Position(at),
                        Rotation::IDENTITY,
                        LinearVelocity(v),
                    ));
                }
            }
        }
        if !inputs.pressed(slot, input::INPUT_THRUST) {
            st.exhaust_n = 0;
        }
        st.last_crew = crew.current;
    }
    for (e, d) in dmg {
        if let Ok((mut c, sh)) = crews.get_mut(e) {
            hurt(&mut c, sh, d);
        } else if let Ok((.., mut c)) = q.get_mut(e) {
            hurt(&mut c, None, d);
        }
    }
}

/// Marks a Bogg gun tracer (visual only; deals no damage).
#[derive(Component, Debug, Clone)]
pub struct BoggTracer;

fn tick_bogg_missiles(time: Res<Time<Physics>>, mut q: Query<(&mut BoggMissile, &mut LinearVelocity)>) {
    let dt = time.delta_secs();
    for (mut m, mut v) in &mut q {
        if m.fuel > 0.0 {
            m.fuel -= dt;
            accelerate_tw(&mut v.0, m.dir, 7.0 * ACC * dt, 130.0 * VEL);
        }
    }
}

fn tick_fx(mut commands: Commands, time: Res<Time<Physics>>, mut q: Query<(Entity, &mut B1Fx, &mut LinearVelocity)>) {
    let dt = time.delta_secs();
    for (e, mut f, mut v) in &mut q {
        f.life -= dt;
        v.0 *= (-f.decay * dt).exp();
        if f.life <= 0.0 {
            commands.entity(e).sim_despawn();
        }
    }
}

// ---------------------------------------------------------------------
// Bubalos Executioner
// ---------------------------------------------------------------------

/// Bubalos: missiles from three rotating barrels; special arms a 0.8 s
/// countdown after which the ship flips 180° (velocity unchanged).
#[allow(clippy::type_complexity)]
fn tick_bubex(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    mut q: Query<(Entity, &Ship, &ShipClass, &Position, &mut Rotation, &LinearVelocity, &mut B1State, &mut Battery)>,
) {
    let dt = time.delta_secs();
    let speed = 105.0 * VEL;
    for (e, ship, class, pos, mut rot, vel, mut st, mut batt) in &mut q {
        if *class != ShipClass::Bubex {
            continue;
        }
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if st.special_cd > 0.0 { st.special_cd -= dt; }
        let slot = ship.player_slot;
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, 2) {
            let at = local(pos.0, &rot, Vec2::new(10.5 * (st.offset - 1) as f32, 44.0));
            shot(&mut commands, &assets, e, at, fwd(&rot), vel.0, speed, 2, 35.0 * RANGE / speed, sprite_path("bubex", "shot_a00_bmp.png"), 16.0);
            st.offset = (st.offset + 1) % 3;
            batt.current -= 2;
            st.weapon_cd += frames_s(1.0);
        }
        if gate(inputs.pressed(slot, input::INPUT_SPECIAL), st.special_cd, &batt, 6) {
            st.rev_frame = 6;
            st.rev_t = 0.0;
            batt.current -= 6;
            st.special_cd += frames_s(1.0);
        }
        if st.rev_frame > 0 {
            if st.rev_t > 0.0 {
                st.rev_t -= dt;
            } else {
                st.rev_frame -= 1;
                st.rev_t += 0.16;
                if st.rev_frame == 0 {
                    *rot = Rotation::radians(angle_of(&rot) + PI);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Chmmr Battleship
// ---------------------------------------------------------------------

/// Crystal `i`: (local offset, facing relative to the nose, CCW).
fn chmba_crystal(i: usize) -> (Vec2, f32) {
    let j = (i % 4) as f32;
    if i < 4 {
        (Vec2::new(-16.0, 1.0 + (j - 1.5) * 12.0), FRAC_PI_2)
    } else {
        (Vec2::new(16.0, 1.0 + (j - 1.5) * 12.0), -FRAC_PI_2)
    }
}

/// Chmmr Battleship: twin missiles that mark what they hit; holding
/// special lets each of eight side crystals (four per beam) lock a laser
/// onto the best target in its 75° arc — marked targets first — burning
/// 4 damage over a second.
#[allow(clippy::type_complexity)]
fn tick_chmba(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    inputs: Res<input::SlotInputs>,
    rand: crate::rng::SimRand,
    info: ShipInfoQuery,
    shots_q: Query<(Entity, &Projectile, &Position)>,
    owners: Query<&Ship>,
    marks: Query<&ChmbMarks>,
    mut q: Query<(Entity, &Ship, &ShipClass, &mut B1State, &mut Battery), Without<Projectile>>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let shots = gather_shots(&shots_q, &owners);
    let speed = 100.0 * VEL;
    for (e, ship, class, mut st, mut batt) in &mut q {
        if *class != ShipClass::Chmba {
            continue;
        }
        let Some(me) = ships.iter().find(|s| s.e == e).copied() else { continue };
        let rot = Rotation::radians(me.angle);
        let slot = ship.player_slot;
        if st.weapon_cd > 0.0 { st.weapon_cd -= dt; }
        if gate(inputs.pressed(slot, input::INPUT_FIRE), st.weapon_cd, &batt, 5) {
            for x in [-6.0, 6.0] {
                let m = shot(
                    &mut commands, &assets, e, local(me.pos, &rot, Vec2::new(x, 45.0)), fwd(&rot), me.vel, speed, 2,
                    25.0 * RANGE / speed, sprite_path("chmba", "shot_a00_bmp.png"), 20.0,
                );
                commands.entity(m).insert(ChmbMissile);
            }
            batt.current -= 5;
            st.weapon_cd += frames_s(4.0);
        }
        let special = inputs.pressed(slot, input::INPUT_SPECIAL);
        let reach = 10.0 * RANGE;
        for i in 0..8 {
            if st.crystal_cd[i] > 0.0 {
                st.crystal_cd[i] -= dt;
                continue;
            }
            if !special || batt.current < 2 {
                continue;
            }
            let (off, face) = chmba_crystal(i);
            let cpos = local(me.pos, &rot, off);
            let facing = turn(fwd(&rot), face);
            let mut best: Option<(f32, Entity, Vec2)> = None;
            let mut consider = |te: Entity, tp: Vec2, visible: bool, m: u32| {
                let to = md(cpos, tp);
                let r1 = to.length();
                if r1 >= reach || angle_between(facing, to).abs() > 75.0 * DEG {
                    return;
                }
                let mut score = m as f32;
                if visible {
                    score += 1.0;
                } else {
                    score *= 0.5;
                }
                if r1 >= 10.0 {
                    score *= 1.0 + 10.0 / r1;
                }
                if score > best.map_or(0.0, |b| b.0) {
                    best = Some((score, te, tp));
                }
            };
            for s in ships.iter().filter(|s| crate::ship::hostile(s.slot, slot)) {
                consider(s.e, s.pos, !s.invisible, marks.get(s.e).map_or(0, |m| m.0));
            }
            for s in shots.iter().filter(|s| crate::ship::hostile(s.slot, slot)) {
                consider(s.e, s.pos, true, 0);
            }
            if let Some((score, te, tp)) = best {
                let mut rng = rand.keyed(crate::rng::salt("chmba") ^ i as u64, crate::rng::ship_key(slot, me.pos));
                let spread = rng.signed_unit() * 20.0 * DEG;
                let to = md(cpos, tp);
                let angle = to.y.atan2(to.x) + spread;
                let c = rng.f32() * 80.0 / 255.0;
                let color = Color::srgb(160.0 / 255.0 + c, 120.0 / 255.0 + c, (175.0 / 255.0 + c).min(1.0));
                commands.spawn((
                    ChmbLaser {
                        owner: e,
                        slot,
                        crystal: i,
                        angle,
                        target: Some(te),
                        power_left: 3,
                        frame: 0.0,
                        ready: true,
                        aim: 20.0 * DEG * score,
                        base_len: reach,
                        color,
                        from: cpos,
                        len: 0.0,
                    },
                    Sprite::from_color(color, Vec2::ZERO),
                    Transform::from_translation(cpos.extend(0.45)),
                ));
                st.crystal_cd[i] += frames_s(40.0);
                batt.current -= 2;
            }
        }
    }
}

#[allow(clippy::type_complexity)]
fn tick_chmb_lasers(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    info: ShipInfoQuery,
    targets: Query<&Position>,
    mut lasers: Query<(Entity, &mut ChmbLaser)>,
    mut crews: CrewQuery,
    mut lw: ResMut<super::LaserWorld>,
    assets: Res<AssetServer>,
) {
    let dt = time.delta_secs();
    let ships = gather(&info);
    let frame_count = 1.0 / 4.0; // Frames 1000 ms / 4 damage
    let reach = 10.0 * RANGE;
    let mut dmg: Vec<(Entity, i32)> = Vec::new();
    for (e, mut l) in &mut lasers {
        let Some(me) = ships.iter().find(|s| s.e == l.owner).copied() else {
            commands.entity(e).sim_despawn();
            continue;
        };
        if l.target.is_some_and(|t| targets.get(t).is_err()) {
            l.target = None;
        }
        if l.frame < frame_count {
            l.frame += dt;
        } else {
            if l.target.is_none() {
                commands.entity(e).sim_despawn();
                continue;
            }
            l.frame = 0.0;
            if l.power_left > 0 {
                l.ready = true;
                l.power_left -= 1;
            } else {
                l.target = None;
            }
        }
        let rot = Rotation::radians(me.angle);
        let (off, face) = chmba_crystal(l.crystal);
        let from = local(me.pos, &rot, off);
        let mut d_a = 0.0;
        match l.target.and_then(|t| targets.get(t).ok()) {
            Some(tp) => {
                let to = md(from, tp.0);
                d_a = wrap_pi(to.y.atan2(to.x) - l.angle);
            }
            None => l.base_len = reach * ((frame_count - l.frame) / frame_count).max(0.0),
        }
        let dir = Vec2::from_angle(l.angle);
        let mut len = l.base_len;
        // Nearest enemy ship, enemy shot, asteroid or planet on the line.
        let ship = ray_ships(&ships, l.slot, from, dir, len);
        let ready = l.ready;
        let (t, ship_hit) = lw.trace(&mut commands, &assets, from, dir, len, l.slot, ship.map(|h| h.1), if ready { 1 } else { 0 });
        if t < len || ship_hit {
            len = t;
            if ready {
                l.ready = false;
                if let (true, Some((s, _))) = (ship_hit, ship) {
                    dmg.push((s.e, 1));
                }
            }
        }
        l.from = from;
        l.len = len;
        let step = l.aim * dt;
        l.angle += d_a.clamp(-step, step);
        // Out of the crystal's arc: let go.
        let facing = turn(fwd(&rot), face);
        if wrap_pi(facing.y.atan2(facing.x) - l.angle).abs() > 75.0 * DEG {
            l.target = None;
        }
    }
    apply_damage(&mut crews, &dmg);
}

// ---------------------------------------------------------------------
// Visuals (Update; never feed back into the simulation)
// ---------------------------------------------------------------------

fn line_xf(from: Vec2, dir: Vec2, len: f32, width: f32, t: &mut Transform, s: &mut Sprite) {
    let mid = from + dir * (len * 0.5);
    t.translation = mid.extend(0.45);
    t.rotation = Quat::from_rotation_z(dir.y.atan2(dir.x) - FRAC_PI_2);
    s.custom_size = Some(Vec2::new(width, len.max(0.5)));
}

#[allow(clippy::type_complexity)]
fn draw_lasers(
    mut a: Query<(&B1Laser, &mut Transform, &mut Sprite), (Without<AlcLaser>, Without<ChmbLaser>)>,
    mut b: Query<(&AlcLaser, &mut Transform, &mut Sprite), (Without<B1Laser>, Without<ChmbLaser>)>,
    mut c: Query<(&ChmbLaser, &mut Transform, &mut Sprite), (Without<B1Laser>, Without<AlcLaser>)>,
    mut lasers: ResMut<crate::vfx::LaserHits>,
) {
    for (l, mut t, mut s) in &mut a {
        line_xf(l.from, l.dir, l.len, 2.0, &mut t, &mut s);
        lasers.line(l.from, l.from + l.dir * l.len, s.color);
    }
    for (l, mut t, mut s) in &mut b {
        line_xf(l.pos, l.dir, l.len, 3.0, &mut t, &mut s);
        s.color = if l.released { Color::srgb(1.0, 0.6, 0.2) } else { Color::srgb(1.0, 0.95, 0.6) };
    }
    for (l, mut t, mut s) in &mut c {
        line_xf(l.from, Vec2::from_angle(l.angle), l.len, 2.0, &mut t, &mut s);
        lasers.line(l.from, l.from + Vec2::from_angle(l.angle) * l.len, s.color);
    }
}

fn draw_objects(
    assets: Res<AssetServer>,
    mut cache: Local<Vec<Handle<Image>>>,
    mut q: Query<(&B1Object, &Position, &Rotation, &mut Transform, &mut Sprite)>,
) {
    if cache.is_empty() {
        cache.extend((1..=40).map(|i| assets.load(sprite_path("aktgu", &format!("shot_c{i:02}.png")))));
        cache.extend((1..=5).map(|i| assets.load(sprite_path("batde", &format!("shot_b{i:02}.png")))));
    }
    for (o, p, r, mut t, mut s) in &mut q {
        t.translation.x = p.0.x;
        t.translation.y = p.0.y;
        t.rotation = Quat::from_rotation_z(angle_of(r));
        match o.kind {
            ObjKind::ComSat => s.image = cache[((o.age / 0.025) as usize) % 40].clone(),
            ObjKind::Cloud => {
                s.image = cache[40 + ((o.age / 0.3) as usize) % 5].clone();
                s.color.set_alpha((1.0 - (o.age - 3.0).max(0.0)).clamp(0.2, 1.0));
            }
            ObjKind::BuzzMine => {}
        }
    }
}

fn draw_waves(assets: Res<AssetServer>, mut cache: Local<Vec<Handle<Image>>>, mut q: Query<(&ArtemWave, &mut Sprite)>) {
    if cache.is_empty() {
        cache.extend((1..=4).map(|i| assets.load(sprite_path("artem", &format!("shot_a{i:02}.png")))));
    }
    let range = 10.0 * RANGE;
    for (w, mut s) in &mut q {
        let i = ((w.dist / range * 4.0) as usize).min(3);
        s.image = cache[i].clone();
    }
}

fn draw_aritr(mut q: Query<(&ShipClass, &B1State, &mut Sprite)>, trapped: Query<&Position, With<AritrTrapped>>, mut gizmos: Gizmos, time: Res<Time>) {
    for (c, st, mut s) in &mut q {
        if *c == ShipClass::Aritr {
            s.color.set_alpha(1.0 - st.cloak_t / 0.3 * 0.88);
        }
    }
    let pulse = 0.5 + 0.5 * (time.elapsed_secs() * 10.0).sin();
    for p in &trapped {
        gizmos.circle_2d(p.0, 34.0 + 4.0 * pulse, Color::srgba(0.4, 0.6, 1.0, 0.8));
    }
}

/// Ayron: draw the hull as its grid of compartments (crewed / wrecked)
/// plus the six gun turrets, as children of the (invisible) ship sprite.
#[allow(clippy::type_complexity)]
fn draw_ayrbs(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut ships: Query<(Entity, &ShipClass, &B1State, &mut Sprite, Option<&Children>), Without<AyronPartVis>>,
    mut parts: Query<(&AyronPartVis, &mut Sprite, &mut Transform), Without<ShipClass>>,
) {
    for (e, class, st, mut sprite, children) in &mut ships {
        if *class != ShipClass::Ayrbs {
            continue;
        }
        sprite.color = Color::NONE;
        let has = children.is_some_and(|c| c.iter().any(|ch| parts.get(ch).is_ok()));
        if !has {
            commands.entity(e).with_children(|p| {
                for k in 0..24 {
                    let t = AYRON_GRID[k];
                    if t == 0 {
                        continue;
                    }
                    let lp = ayron_part_local(k);
                    p.spawn((
                        AyronPartVis { part: k, gun: None },
                        Sprite { image: assets.load(sprite_path("ayrbs", &format!("sp_{t:02}.png"))), ..default() },
                        Transform::from_translation(lp.extend(0.01)),
                    ));
                }
                for (g, (k, _)) in AYRON_GUNS.iter().enumerate() {
                    p.spawn((
                        AyronPartVis { part: *k, gun: Some(g) },
                        Sprite { image: assets.load(sprite_path("ayrbs", "shot_a01.png")), ..default() },
                        Transform::from_translation(ayron_part_local(*k).extend(0.02)),
                    ));
                }
            });
            continue;
        }
        for ch in children.into_iter().flatten() {
            let Ok((v, mut s, mut t)) = parts.get_mut(*ch) else { continue };
            let crewed = st.parts.get(v.part).is_some_and(|c| *c > 0);
            match v.gun {
                None => {
                    let ty = AYRON_GRID[v.part];
                    let f = if crewed { format!("sp_{ty:02}.png") } else { format!("sq_{ty:02}.png") };
                    s.image = assets.load(sprite_path("ayrbs", &f));
                }
                Some(g) => {
                    let center = AYRON_GUNS[g].1;
                    let a = -center * DEG + st.gun_ang.get(g).copied().unwrap_or(0.0);
                    t.rotation = Quat::from_rotation_z(a);
                    s.color.set_alpha(if crewed { 1.0 } else { 0.0 });
                }
            }
        }
    }
}

/// Bipole: pick the right hull's rotation frame and draw the tether.
fn draw_bipka(
    assets: Res<AssetServer>,
    mut cache: Local<Vec<Handle<Image>>>,
    mut hulls: Query<(&B1Hull, &Position, &Rotation, &mut Sprite, &mut Transform)>,
    owners: Query<(&Position, &Rotation, &B1State), With<Ship>>,
    mut gizmos: Gizmos,
) {
    if cache.is_empty() {
        cache.extend((1..=64).map(|i| assets.load(sprite_path("bipka", &format!("shot_b{i:02}.png")))));
    }
    for (h, p, r, mut s, mut t) in &mut hulls {
        let a = angle_of(r);
        let raw = ((-a) / TAU * 64.0).rem_euclid(64.0);
        let idx = (raw.round() as usize) % 64;
        let frame_angle = -(idx as f32) * TAU / 64.0;
        s.image = cache[idx].clone();
        t.rotation = Quat::from_rotation_z(wrap_pi(a - frame_angle));
        if let Ok((op, or, st)) = owners.get(h.owner) {
            if st.single == 0 {
                let to = md(op.0, p.0);
                let f = fwd(or);
                for off in [0.0, 10.0] {
                    let a0 = op.0 + f * off;
                    gizmos.line_2d(a0, a0 + to, BIPKA_TETHER);
                }
            }
        }
    }
}

/// Bubalos flip countdown dots.
fn draw_bubex(q: Query<(&ShipClass, &Position, &Rotation, &B1State)>, mut gizmos: Gizmos) {
    for (c, p, r, st) in &q {
        if *c != ShipClass::Bubex || st.rev_frame <= 0 {
            continue;
        }
        for i in 1..=st.rev_frame {
            let at = local(p.0, r, Vec2::new((i - 3) as f32 * 6.0, 0.0));
            gizmos.circle_2d(at, 2.0, Color::srgb(1.0, 0.9, 0.3));
        }
    }
}

// ---------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            ((
                b1_collisions.before(crate::ship::handle_projectile_hits),
                tick_aktgu,
                tick_objects,
                tick_alckr,
                tick_alc_lasers,
                tick_aritr,
                tick_aritr_traps,
                tick_trapped,
                tick_artem,
                tick_artem_waves,
                tick_ayrbs,
                tick_bahbu,
                tick_batde,
                batde_field,
                tick_decoys,
            )
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(
            FixedUpdate,
            ((
                tick_bipka,
                tick_bogce,
                tick_bogg_missiles,
                tick_fx,
                tick_bubex,
                tick_chmba,
                tick_chmb_lasers,
                tick_lasers,
                aritr_move.after(crate::ship::apply_player_input),
                artem_move.after(crate::ship::apply_player_input),
                bahbu_move.after(crate::ship::apply_player_input),
                bipka_move.after(crate::ship::apply_player_input).after(tick_bipka),
            )
                .run_if(crate::netcode::role_is_authoritative)).in_set(super::TwlSimSet)
        )
        .add_systems(
            Update,
            (
                draw_lasers,
                draw_objects,
                draw_waves,
                draw_aritr,
                draw_ayrbs.after(crate::ship::swap_rotation_frame),
                draw_bipka,
                draw_bubex,
            ),
        );
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<B1State>()
        .rollback_component::<B1Laser>()
        .rollback_component::<B1Object>()
        .rollback_component::<AlcLaser>()
        .rollback_component::<ArtemWave>()
        .rollback_component::<AritrTrap>()
        .rollback_component::<AritrTrapped>()
        .rollback_component::<B1Hull>()
        .rollback_component::<BoggMissile>()
        .rollback_component::<BoggTracer>()
        .rollback_component::<B1Fx>()
        .rollback_component::<ChmbMissile>()
        .rollback_component::<ChmbMarks>()
        .rollback_component::<ChmbLaser>()
        .rollback_component::<B1Decoy>();
}
