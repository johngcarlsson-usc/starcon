//! TW-Light ship ports, one batch module per file (`b1.rs` .. `b11.rs`).
//! Each batch module owns a fixed set of `ShipClass`es and exposes the same
//! small API; this file only dispatches to them, so batches never touch
//! shared code. See `crate::sc3` for the reference implementation style.

use bevy::prelude::*;

use crate::ability::{AbilityKind, AbilitySpec, ShipAbilities};
use crate::ship::ShipClass;

pub mod b1;
pub mod b2;
pub mod b3;
pub mod b4;
pub mod b5;
pub mod b6;
pub mod b7;
pub mod b8;
pub mod b9;
pub mod b10;
pub mod b11;

/// True for every class owned by one of the batch modules.
pub fn owns(class: ShipClass) -> bool {
    b1::CLASSES.contains(&class) || b2::CLASSES.contains(&class) || b3::CLASSES.contains(&class) || b4::CLASSES.contains(&class) || b5::CLASSES.contains(&class) || b6::CLASSES.contains(&class) || b7::CLASSES.contains(&class) || b8::CLASSES.contains(&class) || b9::CLASSES.contains(&class) || b10::CLASSES.contains(&class) || b11::CLASSES.contains(&class)
}

/// Collider radius for the circle fallback before the sprite polygon loads.
pub fn collider_radius(class: ShipClass) -> f32 {
    if let Some(v) = b1::collider_radius(class) {
        return v;
    }
    if let Some(v) = b2::collider_radius(class) {
        return v;
    }
    if let Some(v) = b3::collider_radius(class) {
        return v;
    }
    if let Some(v) = b4::collider_radius(class) {
        return v;
    }
    if let Some(v) = b5::collider_radius(class) {
        return v;
    }
    if let Some(v) = b6::collider_radius(class) {
        return v;
    }
    if let Some(v) = b7::collider_radius(class) {
        return v;
    }
    if let Some(v) = b8::collider_radius(class) {
        return v;
    }
    if let Some(v) = b9::collider_radius(class) {
        return v;
    }
    if let Some(v) = b10::collider_radius(class) {
        return v;
    }
    if let Some(v) = b11::collider_radius(class) {
        return v;
    }
    22.0
}

/// Abilities: a batch may return data-driven abilities; the default is
/// "managed externally" (the batch's own systems read input directly).
pub fn abilities_for(class: ShipClass) -> Option<ShipAbilities> {
    if let Some(v) = b1::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b2::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b3::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b4::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b5::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b6::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b7::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b8::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b9::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b10::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b11::abilities_for(class) {
        return Some(v);
    }
    Some(managed())
}

pub fn managed() -> ShipAbilities {
    ShipAbilities {
        primary: AbilitySpec { kind: AbilityKind::ManagedExternally { ident: "twl-primary" }, cooldown_s: 0.0 },
        special: AbilitySpec { kind: AbilityKind::ManagedExternally { ident: "twl-special" }, cooldown_s: 0.0 },
    }
}

/// TW-Light ships that carry ONE hull image which the original engine
/// rotates at runtime (no 64 pre-rendered frames), with that image's file
/// name. `ship::single_sprite_ship` and `rotation_frame_filename` consult
/// this, so the game rotates the sprite like the GeomanNL single-sprite
/// ships. (Ships listed here with a few extra `ship_sNN` images use them
/// as alternate looks/animation, handled by their batch module.)
pub fn single_sprite_file(class: ShipClass) -> Option<&'static str> {
    match class {
        ShipClass::Aktgu | ShipClass::Artem | ShipClass::Ayrbs | ShipClass::Batde | ShipClass::Clofl | ShipClass::Crapl | ShipClass::Djila | ShipClass::Fopsl | ShipClass::Fweav | ShipClass::Garty | ShipClass::Gerhe | ShipClass::Klidr | ShipClass::Korsn | ShipClass::Mekpi | ShipClass::Moisp | ShipClass::Panav | ShipClass::Phepa | ShipClass::Quawr | ShipClass::Samat | ShipClass::Sefna | ShipClass::Staba | ShipClass::Telno | ShipClass::Tougr | ShipClass::Uosli | ShipClass::Venke | ShipClass::Xilcr | ShipClass::Yevme | ShipClass::Zeksh | ShipClass::Nisha | ShipClass::Deees | ShipClass::Ducla | ShipClass::Koaja | ShipClass::Oliha | ShipClass::Quasi | ShipClass::Radfi | ShipClass::Xxxas | ShipClass::Xxxma => Some("ship_s01.png"),
        ShipClass::Qlore => Some("ship_x00_bmp.png"),
        ShipClass::Rekas => Some("ship_x00_bmp.png"),
        ShipClass::Geror => Some("ship_s0_00_bmp.png"),
        ShipClass::Ostor => Some("ship_s0_00_bmp.png"),
        ShipClass::Plala => Some("ship_s00_bmp.png"),
        _ => None,
    }
}

/// Rotation sprite filename override for ships whose extracted frames
/// don't follow the default naming.
pub fn rotation_frame_filename(class: ShipClass, frame: usize) -> Option<String> {
    if let Some(v) = b1::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b2::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b3::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b4::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b5::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b6::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b7::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b8::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b9::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b10::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b11::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    single_sprite_file(class).map(str::to_string)
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    b1::insert_ship_components(ec, class, assets);
    b2::insert_ship_components(ec, class, assets);
    b3::insert_ship_components(ec, class, assets);
    b4::insert_ship_components(ec, class, assets);
    b5::insert_ship_components(ec, class, assets);
    b6::insert_ship_components(ec, class, assets);
    b7::insert_ship_components(ec, class, assets);
    b8::insert_ship_components(ec, class, assets);
    b9::insert_ship_components(ec, class, assets);
    b10::insert_ship_components(ec, class, assets);
    b11::insert_ship_components(ec, class, assets);
}

/// Every TW-Light batch's simulation systems live in this set, which runs
/// after the tick's `SlotInputs` are final (gathered, scripted, jammed).
/// Without it, Bevy may order a batch system before the input producer,
/// so it reads stale or empty input (seen as "never fires" in shiptest).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TwlSimSet;

pub struct TwlPlugin;

impl Plugin for TwlPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(FixedUpdate, TwlSimSet.after(crate::input::SlotInputProducerSet));
        app.init_resource::<LaserWorld>();
        app.add_systems(
            FixedUpdate,
            (twl_hittable_contacts, gather_laser_world)
                .chain()
                .after(crate::input::SlotInputProducerSet)
                .before(TwlSimSet)
                .before(crate::ship::handle_projectile_hits)
                .run_if(crate::netcode::role_is_authoritative),
        );
        app.add_plugins(b1::BatchPlugin);
        app.add_plugins(b2::BatchPlugin);
        app.add_plugins(b3::BatchPlugin);
        app.add_plugins(b4::BatchPlugin);
        app.add_plugins(b5::BatchPlugin);
        app.add_plugins(b6::BatchPlugin);
        app.add_plugins(b7::BatchPlugin);
        app.add_plugins(b8::BatchPlugin);
        app.add_plugins(b9::BatchPlugin);
        app.add_plugins(b10::BatchPlugin);
        app.add_plugins(b11::BatchPlugin);
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    {
        use crate::rollback::RollbackAppExt;
        app.rollback_component::<TwlHittable>().rollback_component::<TwlDestroyed>();
    }
    b1::register_rollback(app);
    b2::register_rollback(app);
    b3::register_rollback(app);
    b4::register_rollback(app);
    b5::register_rollback(app);
    b6::register_rollback(app);
    b7::register_rollback(app);
    b8::register_rollback(app);
    b9::register_rollback(app);
    b10::register_rollback(app);
    b11::register_rollback(app);
}

// ---------------------------------------------------------------------
// Shared laser obstacle test (canon `SpaceLine`, mframe.cpp:1165,1226)
// ---------------------------------------------------------------------

/// What a laser stopped on (besides ships, which every batch tests with
/// its own ship snapshot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaserHitKind {
    /// An enemy `Projectile` (shot or deployable): the beam's damage comes
    /// off its armour.
    Shot,
    /// An asteroid: any damage destroys it.
    Asteroid,
    /// A planet: blocks the beam, takes no damage.
    Planet,
    /// A non-`Projectile` batch object carrying `TwlHittable`: the beam's
    /// damage comes off its armour.
    Object,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaserHit {
    pub e: Entity,
    pub kind: LaserHitKind,
    /// Distance along the ray to the hit.
    pub t: f32,
}

#[derive(Clone, Copy, Debug)]
struct Obstacle {
    e: Entity,
    side: u64,
    pos: Vec2,
    r: f32,
    kind: LaserHitKind,
    armour: i32,
    alive: bool,
    hit: Option<TwlHittable>,
}

/// Snapshot of every non-ship object a laser can stop on, gathered once
/// per tick before `TwlSimSet` (sorted by entity bits, so the nearest
/// pick is deterministic). Lasers that destroy something mark it dead
/// here, so later beams in the same tick pass through.
#[derive(Resource, Default)]
pub struct LaserWorld {
    obs: Vec<Obstacle>,
}

/// The "side" of a ship slot as used by `LaserWorld` (same encoding as
/// `crate::ship::resolve_shot_collisions`).
pub fn side_of_slot(slot: usize) -> u64 {
    slot as u64
}

fn ray_circle_wrapped(o: Vec2, d: Vec2, len: f32, c: Vec2, r: f32) -> Option<f32> {
    let rel = crate::physics::min_image(c - o);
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

impl LaserWorld {
    /// Nearest obstacle the ray `o + d·t` (`d` unit, `t ∈ [0, len]`)
    /// meets that isn't on `slot`'s side. Same-side shots never block.
    pub fn cast(&self, o: Vec2, d: Vec2, len: f32, slot: usize) -> Option<LaserHit> {
        let side = side_of_slot(slot);
        let mut best: Option<LaserHit> = None;
        for ob in &self.obs {
            if !ob.alive || (matches!(ob.kind, LaserHitKind::Shot | LaserHitKind::Object) && ob.side == side) {
                continue;
            }
            if let Some(t) = ray_circle_wrapped(o, d, len, ob.pos, ob.r) {
                if best.is_none_or(|b| t < b.t) {
                    best = Some(LaserHit { e: ob.e, kind: ob.kind, t });
                }
            }
        }
        best
    }

    /// Apply `dmg` of laser damage to a hit from `cast`: an enemy shot
    /// loses armour (dying at 0), an asteroid is destroyed, a planet is
    /// unharmed. `at` is the impact point (for the spark).
    pub fn strike(&mut self, commands: &mut Commands, assets: &AssetServer, hit: &LaserHit, at: Vec2, dmg: i32) {
        if dmg <= 0 {
            return;
        }
        let Some(ob) = self.obs.iter_mut().find(|o| o.e == hit.e && o.alive) else { return };
        use crate::rollback::SimDespawnExt;
        match ob.kind {
            LaserHitKind::Planet => {}
            LaserHitKind::Asteroid => {
                ob.alive = false;
                crate::ship::spawn_asteroid_explosion(commands, assets, ob.pos, 24.0);
                commands.entity(ob.e).sim_despawn();
            }
            LaserHitKind::Object => {
                let Some(mut h) = ob.hit else { return };
                h.armour = h.armour.saturating_sub(dmg);
                ob.hit = Some(h);
                if h.armour <= 0 {
                    ob.alive = false;
                    destroy_hittable(commands, assets, ob.e, &h, ob.pos);
                } else {
                    commands.entity(ob.e).try_insert(h);
                }
            }
            LaserHitKind::Shot => {
                let left = ob.armour - dmg;
                ob.armour = left;
                if left <= 0 {
                    ob.alive = false;
                    crate::ship::spawn_asteroid_explosion(commands, assets, at, 7.0);
                    commands.entity(ob.e).sim_despawn();
                } else {
                    commands.entity(ob.e).try_insert(crate::ship::ShotArmour(left));
                }
            }
        }
    }

    /// The common laser step: given the distance `ship_t` to the first
    /// enemy ship the caller's own test found (or `None`), find whether a
    /// nearer obstacle blocks the beam first. If so, strike it with
    /// `dmg` and return `(t, false)`: the beam is cut there and the ship
    /// must NOT be damaged. Otherwise return `(ship_t or len, ship_t.is_some())`.
    #[allow(clippy::too_many_arguments)]
    pub fn trace(
        &mut self,
        commands: &mut Commands,
        assets: &AssetServer,
        o: Vec2,
        d: Vec2,
        len: f32,
        slot: usize,
        ship_t: Option<f32>,
        dmg: i32,
    ) -> (f32, bool) {
        let limit = ship_t.map_or(len, |t| t.min(len));
        match self.cast(o, d, limit, slot) {
            Some(h) if ship_t.is_none_or(|st| h.t < st) => {
                self.strike(commands, assets, &h, o + d * h.t, dmg);
                (h.t, false)
            }
            _ => (limit, ship_t.is_some()),
        }
    }
}

#[allow(clippy::type_complexity)]
fn gather_laser_world(
    mut lw: ResMut<LaserWorld>,
    shots: Query<(
        Entity,
        &crate::ship::Projectile,
        &avian2d::prelude::Position,
        Option<&avian2d::prelude::ColliderAabb>,
        Option<&crate::ship::ShotArmour>,
    )>,
    rocks: Query<(Entity, &crate::ship::Asteroid, &avian2d::prelude::Position)>,
    planets: Query<(Entity, &crate::ship::Planet, &avian2d::prelude::Position)>,
    ships: Query<&crate::ship::Ship>,
    torpedoes: Query<(), With<crate::ship::AlaryTorpedo>>,
    objects: Query<(Entity, &TwlHittable, &avian2d::prelude::Position), Without<TwlDestroyed>>,
) {
    lw.obs.clear();
    for (e, h, pos) in &objects {
        lw.obs.push(Obstacle {
            e,
            side: side_of_slot(h.slot),
            pos: pos.0,
            r: h.radius,
            kind: LaserHitKind::Object,
            armour: h.armour,
            alive: true,
            hit: Some(*h),
        });
    }
    for (e, p, pos, aabb, armour) in &shots {
        if torpedoes.get(e).is_ok() {
            continue;
        }
        lw.obs.push(Obstacle {
            e,
            side: ships.get(p.owner).map_or(p.owner.to_bits() | (1 << 63), |s| side_of_slot(s.player_slot)),
            pos: pos.0,
            r: aabb.map_or(5.0, |a| {
                let h = a.size() * 0.5;
                ((h.x + h.y) * 0.5).max(2.0)
            }),
            kind: LaserHitKind::Shot,
            armour: armour.map_or(crate::ship::DEFAULT_SHOT_ARMOUR, |a| a.0),
            alive: true,
            hit: None,
        });
    }
    for (e, a, pos) in &rocks {
        lw.obs.push(Obstacle { e, side: u64::MAX, pos: pos.0, r: a.radius, kind: LaserHitKind::Asteroid, armour: 1, alive: true, hit: None });
    }
    for (e, p, pos) in &planets {
        lw.obs.push(Obstacle { e, side: u64::MAX, pos: pos.0, r: p.radius, kind: LaserHitKind::Planet, armour: i32::MAX, alive: true, hit: None });
    }
    lw.obs.sort_by_key(|o| o.e.to_bits());
}

// ---------------------------------------------------------------------
// Hittable batch objects (shots / deployables that aren't `Projectile`s)
// ---------------------------------------------------------------------

/// A TW-Light shot or deployable that is not a `crate::ship::Projectile`
/// (so the engine's shot-vs-shot pass ignores it) but that canon puts in
/// an object layer: enemy shots and lasers hit it, and (mass 0) planets
/// destroy it. `twl_hittable_contacts` resolves enemy-shot and planet
/// contacts; `LaserWorld` resolves laser hits. Same-slot shots and lasers
/// pass through (`collide_flag_sameship = 0`).
#[derive(Component, Debug, Clone, Copy)]
pub struct TwlHittable {
    pub slot: usize,
    /// Contact / laser radius (world units).
    pub radius: f32,
    /// Remaining armour; at 0 the object is destroyed.
    pub armour: i32,
    /// Damage it deals back to an enemy shot touching it (canon
    /// `damage_factor`); 0 for inert objects.
    pub damage: i32,
    /// Canon `isblockingweapons`: an enemy shot touching it always dies
    /// (true for plain `SpaceObject`s, false for `Shot`s).
    pub blocks: bool,
    /// Whether `twl_hittable_contacts` resolves enemy-shot contacts (false
    /// when the batch handles them itself).
    pub shots: bool,
    /// Canon mass-0 body: a planet destroys it on contact.
    pub planet: bool,
    /// At armour 0: true → explosion of `boom` radius + despawn; false →
    /// tag it `TwlDestroyed` and let the batch finish it (e.g. detonate).
    pub despawn: bool,
    /// Explosion radius on destruction (0 = none).
    pub boom: f32,
}

impl TwlHittable {
    /// A canon `Shot` with `armour`, dealing `damage` to enemy shots it
    /// touches, killed by planets, removed with a small spark.
    pub fn shot(slot: usize, radius: f32, armour: i32, damage: i32) -> Self {
        Self { slot, radius, armour, damage, blocks: false, shots: true, planet: true, despawn: true, boom: 7.0 }
    }
}

/// Set on a `TwlHittable` whose armour ran out when `despawn` is false; the
/// owning batch reacts (detonates it) and despawns it.
#[derive(Component, Debug, Clone, Copy)]
pub struct TwlDestroyed;

fn destroy_hittable(commands: &mut Commands, assets: &AssetServer, e: Entity, h: &TwlHittable, pos: Vec2) {
    use crate::rollback::SimDespawnExt;
    if h.despawn {
        if h.boom > 0.0 {
            crate::ship::spawn_asteroid_explosion(commands, assets, pos, h.boom);
        }
        commands.entity(e).sim_despawn();
    } else {
        commands.entity(e).try_insert((*h, TwlDestroyed));
    }
}

/// Enemy shots and planets touching `TwlHittable` objects (canon
/// `SpaceObject::collide` → both `inflict_damage`). Objects and shots are
/// visited in entity order, so the result is deterministic.
#[allow(clippy::type_complexity)]
fn twl_hittable_contacts(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut objects: Query<(Entity, &mut TwlHittable, &avian2d::prelude::Position), Without<TwlDestroyed>>,
    mut shots: Query<(
        Entity,
        &crate::ship::Projectile,
        &avian2d::prelude::Position,
        Option<&avian2d::prelude::ColliderAabb>,
        Option<&mut crate::ship::ShotArmour>,
    )>,
    planets: Query<(&crate::ship::Planet, &avian2d::prelude::Position)>,
    ships: Query<&crate::ship::Ship>,
    torpedoes: Query<(), With<crate::ship::AlaryTorpedo>>,
) {
    use crate::rollback::SimDespawnExt;
    if objects.is_empty() {
        return;
    }
    struct S {
        e: Entity,
        side: u64,
        pos: Vec2,
        r: f32,
        damage: i32,
        armour: i32,
        alive: bool,
        touched: bool,
    }
    let mut list: Vec<S> = shots
        .iter()
        .filter(|(e, ..)| torpedoes.get(*e).is_err())
        .map(|(e, p, pos, aabb, armour)| S {
            e,
            side: ships.get(p.owner).map_or(p.owner.to_bits() | (1 << 63), |s| side_of_slot(s.player_slot)),
            pos: pos.0,
            r: aabb.map_or(5.0, |a| {
                let h = a.size() * 0.5;
                ((h.x + h.y) * 0.5).max(2.0)
            }),
            damage: p.damage.max(0),
            armour: armour.map_or(crate::ship::DEFAULT_SHOT_ARMOUR, |a| a.0),
            alive: true,
            touched: false,
        })
        .collect();
    list.sort_by_key(|s| s.e.to_bits());
    let mut planet_list: Vec<(Vec2, f32)> = planets.iter().map(|(p, pos)| (pos.0, p.radius)).collect();
    planet_list.sort_by_key(|p| crate::rng::pos_key(p.0));
    let mut order: Vec<Entity> = objects.iter().map(|(e, ..)| e).collect();
    order.sort_by_key(|e| e.to_bits());
    for oe in order {
        let Ok((_, mut h, pos)) = objects.get_mut(oe) else { continue };
        let at = pos.0;
        if h.planet && planet_list.iter().any(|(pp, pr)| crate::physics::min_image(*pp - at).length() < pr + h.radius) {
            let hh = *h;
            destroy_hittable(&mut commands, &assets, oe, &hh, at);
            continue;
        }
        if !h.shots {
            continue;
        }
        let side = side_of_slot(h.slot);
        let mut dead = false;
        for s in list.iter_mut() {
            if !s.alive || s.side == side {
                continue;
            }
            let r = h.radius + s.r;
            if crate::physics::min_image(s.pos - at).length_squared() > r * r {
                continue;
            }
            h.armour = h.armour.saturating_sub(s.damage);
            s.armour -= h.damage.max(0);
            s.touched = true;
            if h.blocks || s.armour <= 0 {
                s.alive = false;
                crate::ship::spawn_asteroid_explosion(&mut commands, &assets, s.pos, 7.0);
                commands.entity(s.e).sim_despawn();
            }
            if h.armour <= 0 {
                dead = true;
                break;
            }
        }
        if dead {
            let hh = *h;
            destroy_hittable(&mut commands, &assets, oe, &hh, at);
        }
    }
    for s in list.iter().filter(|s| s.alive && s.touched) {
        if let Ok((.., Some(mut a))) = shots.get_mut(s.e) {
            a.0 = s.armour;
        } else {
            commands.entity(s.e).try_insert(crate::ship::ShotArmour(s.armour));
        }
    }
}
