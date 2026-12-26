//! Rogue Squadron (TimeWarp, GeomanNL): a port of `shprogsq.cpp`.
//!
//! The ship the player flies is a "virtual" leader: it never collides,
//! takes no damage and can't be targeted (canon `collide_flag_anyone = 0`,
//! `mass = 0`, `handle_damage` returns 0). It always moves: at
//! `[Fighter] Velocity` while thrusting, `VelocityMin` otherwise. Around it
//! fly `CrewMax` (11) RogueFighters, each with `[Fighter] Crew` (2) crew of
//! its own, holding the slots of one of the `[Formations]` lists (x y pairs
//! relative to the leader, leader heading up). The ship's crew is the
//! number of fighters still flying; when the last one dies, so does the
//! ship.
//!
//! - Fire: every fighter fires a pulse laser (a 20 px yellow line, 1
//!   damage) along its own heading.
//! - Special: if a fighter has died since the last regroup, close the gaps
//!   in the formation; otherwise switch to the next formation.
//! - Fighters steer for their slot (turning at most one turn a second,
//!   speed `distance / frame` capped at `VelocityMax`), and swerve away
//!   (`EvadeRotationPerSec`) from the nearest other object within
//!   `AvoidanceRange`. Ramming a ship (or, with `AsteroidsKill`, a rock)
//!   destroys the fighter and deals `SuicideDamage`.
//!
//! The fighters are `SubEntity`s with `SubEntityAi::RogueFighter`, so
//! shots, beams and point defence hit them through the engine's normal
//! sub-entity paths, and they die with the leader.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::OnceLock;

use avian2d::prelude::*;
use bevy::prelude::*;

use crate::input;
use crate::rollback::SimDespawnExt;
use crate::ship::{
    frames_s, rot_shot_from, Asteroid, Battery, Crew, Planet, Projectile, RogsqState, Ship, ShipClass, SubEntity,
    SubEntityAi, SC2_RANGE_SCALE, SC2_VEL_SCALE,
};

const INI: &str = include_str!("../assets/ships/rogsq.ini");
const FIGHTER_SPRITE: &str = "ships/rogsq/sprites/shot_a01.png";

/// The fighter's sprite: the HD rotation set (64 frames at 2x, from the art
/// session: assets/ships_hd/rogsq/shot_a01/) when HD art is on, else the
/// classic single image rotated at runtime.
fn fighter_sprite(assets: &AssetServer) -> (Sprite, crate::ship::ShotRotFrames) {
    if crate::hdart::use_hd(ShipClass::Rogsq) {
        let frames: Vec<Handle<Image>> =
            (0..64).map(|i| assets.load(format!("ships_hd/rogsq/shot_a01/r{i:02}.png"))).collect();
        // Original 32x32 canvas, drawn at 2x in HD.
        let sprite = Sprite { image: frames[0].clone(), custom_size: Some(Vec2::splat(32.0)), ..default() };
        return (sprite, crate::ship::ShotRotFrames(frames));
    }
    rot_shot_from(vec![assets.load(FIGHTER_SPRITE)])
}
/// Fighter contact radius: the 32×32 art's hull is ~19×29 px.
const FIGHTER_RADIUS: f32 = 11.0;
/// Collision membership of the fighters. They're one ship in canon
/// (`collide_flag_sameship = 0`), so they pass through each other.
const FIGHTER_LAYER_BIT: u32 = 1 << 12;
/// Canon fighter mass (`RogueFighter` ctor).
const FIGHTER_MASS: f32 = 4.0;

/// The `[Weapon]`, `[Fighter]` and `[Formations]` sections of rogsq.ini,
/// in world units / seconds.
pub struct RogsqConfig {
    pub fighter_crew: i32,
    pub vel: f32,
    pub vel_max: f32,
    pub vel_min: f32,
    pub asteroids_kill: bool,
    pub avoid_range: f32,
    /// Radians per second.
    pub evade_rate: f32,
    pub suicide_damage: i32,
    pub laser_damage: i32,
    pub laser_speed: f32,
    /// Canon passes `iround(scale_range(Range))` as the pulse's frame
    /// count in milliseconds (shprogsq.cpp:584), so it lives that many ms.
    pub laser_life_s: f32,
    pub laser_length: f32,
    pub laser_color: Color,
    /// Per formation, the slot offsets in TW coordinates (x right, y down,
    /// leader heading up).
    pub formations: Vec<Vec<Vec2>>,
}

fn val<'a>(ini: &'a ini::Ini, sec: &str, key: &str) -> Option<&'a str> {
    ini.section(Some(sec))?.get(key).map(|v| v.split(';').next().unwrap_or("").trim())
}

fn num(ini: &ini::Ini, sec: &str, key: &str, def: f32) -> f32 {
    val(ini, sec, key).and_then(|v| v.parse().ok()).unwrap_or(def)
}

pub fn config() -> &'static RogsqConfig {
    static CFG: OnceLock<RogsqConfig> = OnceLock::new();
    CFG.get_or_init(|| {
        let ini = ini::Ini::load_from_str(INI).expect("rogsq.ini");
        let n = num(&ini, "Formations", "Nformations", 0.0) as usize;
        let crew = num(&ini, "Ship", "CrewMax", 11.0) as usize;
        let mut formations = Vec::with_capacity(n);
        for j in 0..n {
            let raw = val(&ini, "Formations", &format!("Formation{:02}", j + 1)).unwrap_or("");
            let xs: Vec<f32> = raw.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            let pts: Vec<Vec2> = xs.chunks_exact(2).take(crew).map(|p| Vec2::new(p[0], p[1])).collect();
            assert_eq!(pts.len(), crew, "rogsq.ini Formation{:02}: need {crew} x y pairs", j + 1);
            formations.push(pts);
        }
        let color = val(&ini, "Weapon", "Color")
            .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x").trim_start_matches("0X"), 16).ok())
            .unwrap_or(0xFFFF00);
        RogsqConfig {
            fighter_crew: num(&ini, "Fighter", "Crew", 2.0) as i32,
            vel: num(&ini, "Fighter", "Velocity", 0.0) * SC2_VEL_SCALE,
            vel_max: num(&ini, "Fighter", "VelocityMax", 0.0) * SC2_VEL_SCALE,
            vel_min: num(&ini, "Fighter", "VelocityMin", 0.0) * SC2_VEL_SCALE,
            asteroids_kill: num(&ini, "Fighter", "AsteroidsKill", 0.0) != 0.0,
            avoid_range: num(&ini, "Fighter", "AvoidanceRange", 0.0),
            evade_rate: num(&ini, "Fighter", "EvadeRotationPerSec", 0.0).to_radians(),
            suicide_damage: num(&ini, "Fighter", "SuicideDamage", 1.0) as i32,
            laser_damage: num(&ini, "Weapon", "Damage", 0.0) as i32,
            laser_speed: num(&ini, "Weapon", "Velocity", 0.0) * SC2_VEL_SCALE,
            laser_life_s: (num(&ini, "Weapon", "Range", 0.0) * SC2_RANGE_SCALE).round() / 1000.0,
            laser_length: num(&ini, "Weapon", "Length", 0.0),
            laser_color: Color::srgb_u8((color >> 16) as u8, (color >> 8) as u8, color as u8),
            formations,
        }
    })
}

/// A formation slot in world space relative to the leader. TW's
/// `rotate(pos, angle - PI/2)` in screen coordinates (y down) comes out as
/// the local offset `(-x, y)` (x right, y forward) turned by the leader's
/// rotation.
fn slot_offset(tw: Vec2, rot: &Rotation) -> Vec2 {
    let l = Vec2::new(-tw.x, tw.y);
    Vec2::new(l.x * rot.cos - l.y * rot.sin, l.x * rot.sin + l.y * rot.cos)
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

pub struct RogsqPlugin;

impl Plugin for RogsqPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            tick_rogsq
                .after(crate::input::SlotInputProducerSet)
                .before(crate::ship::handle_projectile_hits)
                .run_if(crate::netcode::role_is_authoritative),
        );
        app.add_systems(FixedPostUpdate, rogsq_leader_motion.after(crate::ship::apply_ship_motion));
    }
}

/// The leader's velocity is set, not accelerated (shprogsq.cpp:357):
/// `Velocity` along its heading while thrusting, `VelocityMin` otherwise.
/// Runs after the generic thrust/turn step so it has the last word.
fn rogsq_leader_motion(
    mut q: Query<(&Rotation, &crate::ship::ThrustForce, &mut LinearVelocity), With<RogsqState>>,
) {
    let cfg = config();
    for (rot, thrust, mut vel) in &mut q {
        let speed = if thrust.0 != Vec2::ZERO { cfg.vel } else { cfg.vel_min };
        vel.0 = Vec2::new(-rot.sin, rot.cos) * speed;
    }
}

struct FighterInfo {
    e: Entity,
    owner: Entity,
    idx: u8,
    hp: i32,
    pos: Vec2,
}

/// Everything a fighter swerves from (canon `nearest_location`: objects,
/// asteroids and shots that aren't its own ship's).
struct Obstacle {
    pos: Vec2,
    /// Player slot it belongs to; `usize::MAX` for rocks and planets.
    slot: usize,
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_rogsq(
    mut commands: Commands,
    time: Res<Time<Physics>>,
    assets: Res<AssetServer>,
    slot_inputs: Res<input::SlotInputs>,
    mut leaders: Query<
        (Entity, &Ship, &Position, &Rotation, &mut RogsqState, &mut Battery, &mut Crew),
        Without<SubEntity>,
    >,
    mut subs: ParamSet<(
        Query<(Entity, &SubEntity, &SubEntityAi, &Position)>,
        Query<(&mut SubEntity, &mut SubEntityAi, &mut Rotation, &mut LinearVelocity), Without<Ship>>,
    )>,
    ships: Query<(&Ship, &ShipClass, &Position)>,
    shots: Query<(&Projectile, &Position)>,
    rocks: Query<&Position, Or<(With<Asteroid>, With<Planet>)>>,
) {
    if leaders.is_empty() {
        return;
    }
    let cfg = config();
    let dt = time.delta_secs();
    if dt <= 0.0 {
        return;
    }
    let slot_of = |owner: Entity| ships.get(owner).map_or(usize::MAX - 1, |(s, ..)| s.player_slot);

    // Fighters, and everything they might swerve from.
    let mut fighters: Vec<FighterInfo> = Vec::new();
    let mut obstacles: Vec<Obstacle> = Vec::new();
    for (e, sub, ai, pos) in &subs.p0() {
        if let SubEntityAi::RogueFighter { idx, .. } = ai {
            fighters.push(FighterInfo { e, owner: sub.owner, idx: *idx, hp: sub.hp, pos: pos.0 });
        }
        obstacles.push(Obstacle { pos: pos.0, slot: slot_of(sub.owner) });
    }
    for (s, class, pos) in &ships {
        // The squadron leaders are virtual (ATTRIB_UNDETECTABLE).
        if *class != ShipClass::Rogsq {
            obstacles.push(Obstacle { pos: pos.0, slot: s.player_slot });
        }
    }
    for (p, pos) in &shots {
        obstacles.push(Obstacle { pos: pos.0, slot: slot_of(p.owner) });
    }
    for pos in &rocks {
        obstacles.push(Obstacle { pos: pos.0, slot: usize::MAX });
    }
    fighters.sort_by_key(|f| f.idx);

    let mut order: Vec<(usize, u64, Entity)> =
        leaders.iter().map(|(e, s, p, ..)| (s.player_slot, crate::rng::ship_key(s.player_slot, p.0), e)).collect();
    order.sort();

    for (slot, _, le) in order {
        let Ok((_, ship, lpos, lrot, mut st, mut batt, mut crew)) = leaders.get_mut(le) else { continue };
        let lpos = lpos.0;
        let lrot = *lrot;

        // Launch the squadron (canon `materialize`), in formation 0 around
        // the leader, at rest, facing its way.
        if !st.materialized {
            st.materialized = true;
            st.formation = 0;
            let slots = &cfg.formations[0];
            for (i, tw) in slots.iter().enumerate() {
                let rel = slot_offset(*tw, &lrot);
                spawn_fighter(&mut commands, &assets, le, slot, lpos + rel, lrot, i as u8, rel, cfg.fighter_crew);
            }
            st.crew_set = slots.len() as i32;
            if crew.current != st.crew_set {
                crew.current = st.crew_set;
            }
            continue;
        }

        let mut mine: Vec<&mut FighterInfo> = fighters.iter_mut().filter(|f| f.owner == le && f.hp > 0).collect();

        // Damage that reached the leader itself (weapons that aim at a
        // ship's position rather than collide with its bodies) lands on
        // the fighter flying the leader's own slot.
        let deficit = st.crew_set - crew.current;
        if deficit > 0 {
            if let Some(f) = mine.first_mut() {
                f.hp -= deficit;
                if let Ok((mut sub, ..)) = subs.p1().get_mut(f.e) {
                    sub.hp = f.hp;
                }
                if f.hp <= 0 {
                    crate::ship::spawn_asteroid_explosion(&mut commands, &assets, f.pos, 14.0);
                    commands.entity(f.e).sim_despawn();
                }
            }
        }
        mine.retain(|f| f.hp > 0);

        // Each lost fighter costs the ship one crew (canon `--crew`).
        let alive = mine.len() as i32;
        if alive < st.crew_set {
            st.regroup = true;
        }
        st.crew_set = alive;
        if crew.current != alive {
            crew.current = alive;
        }
        if alive == 0 {
            info!("ship destroyed: P{} ({}) — squadron wiped out", ship.player_slot + 1, ship.stats.name);
            commands.entity(le).sim_despawn();
            continue;
        }

        // Weapon / special (Ship::calculate gating, mship.cpp:940).
        if st.weapon_cd_s > 0.0 {
            st.weapon_cd_s -= dt;
        }
        if st.special_cd_s > 0.0 {
            st.special_cd_s -= dt;
        }
        let s = &ship.stats;
        let fire = slot_inputs.pressed(slot, input::INPUT_FIRE)
            && st.weapon_cd_s <= 0.0
            && batt.current >= s.weapon_drain;
        if fire {
            batt.current -= s.weapon_drain;
            st.weapon_cd_s += frames_s(s.weapon_rate);
            commands.spawn((
                AudioPlayer::<AudioSource>(assets.load("ships/rogsq/sounds/wave_a01.wav")),
                PlaybackSettings::DESPAWN,
            ));
        }
        if slot_inputs.pressed(slot, input::INPUT_SPECIAL)
            && st.special_cd_s <= 0.0
            && batt.current >= s.special_drain
        {
            batt.current -= s.special_drain;
            st.special_cd_s += frames_s(s.special_rate);
            if st.regroup {
                // Close the gaps, keeping the fighters' order.
                for (rank, f) in mine.iter_mut().enumerate() {
                    f.idx = rank as u8;
                }
                st.regroup = false;
            } else {
                st.formation = ((st.formation as usize + 1) % cfg.formations.len()) as u8;
            }
            commands.spawn((
                AudioPlayer::<AudioSource>(assets.load("ships/rogsq/sounds/wave_b01.wav")),
                PlaybackSettings::DESPAWN,
            ));
        }

        // Fly the squadron.
        let slots = &cfg.formations[st.formation as usize % cfg.formations.len()];
        let relax = dt.min(1.0);
        for f in mine.iter() {
            let mut p1 = subs.p1();
            let Ok((_, mut ai, mut rot, mut vel)) = p1.get_mut(f.e) else { continue };
            let SubEntityAi::RogueFighter { idx, ideal_rel } = &mut *ai else { continue };
            *idx = f.idx;
            // The grid relaxes toward the formation's slot over ~1 s.
            let target_rel = slot_offset(slots[(f.idx as usize).min(slots.len() - 1)], &lrot);
            *ideal_rel = *ideal_rel * (1.0 - relax) + target_rel * relax;
            let ideal = lpos + *ideal_rel;

            // Turn toward the slot, at most a full turn per second; fly
            // there in one frame if possible, capped at VelocityMax.
            let mut heading = rot.as_radians() + FRAC_PI_2;
            let d = crate::physics::min_image(ideal - f.pos);
            let r = d.length();
            if r > 0.0 {
                heading += wrap_pi(d.y.atan2(d.x) - heading).clamp(-TAU * dt, TAU * dt);
            }
            let speed = (r / dt).min(cfg.vel_max);
            vel.0 = Vec2::from_angle(heading) * speed;

            // Swerve from the nearest other object in range (the turn
            // only; this frame's velocity is already set, as in canon).
            if cfg.avoid_range > 0.0 {
                let mut best: Option<(f32, u64, Vec2)> = None;
                for o in obstacles.iter().filter(|o| o.slot != slot) {
                    let rel = crate::physics::min_image(o.pos - f.pos);
                    let d2 = rel.length_squared();
                    let key = crate::rng::pos_key(o.pos);
                    if best.is_none_or(|(bd, bk, _)| d2 < bd || (d2 == bd && key < bk)) {
                        best = Some((d2, key, rel));
                    }
                }
                if let Some((d2, _, rel)) = best {
                    if d2 < cfg.avoid_range * cfg.avoid_range {
                        let side = wrap_pi(rel.y.atan2(rel.x) - heading);
                        heading += if side < 0.0 { cfg.evade_rate * dt } else { -cfg.evade_rate * dt };
                    }
                }
            }
            *rot = Rotation::radians(heading - FRAC_PI_2);

            if fire {
                let dir = Vec2::from_angle(heading);
                // From the nose (half the sprite ahead); the line runs
                // `Length` forward from there.
                let centre = f.pos + dir * (16.0 + cfg.laser_length * 0.5);
                spawn_pulse(&mut commands, le, centre, heading, cfg);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_fighter(
    commands: &mut Commands,
    assets: &AssetServer,
    owner: Entity,
    slot: usize,
    pos: Vec2,
    rot: Rotation,
    idx: u8,
    ideal_rel: Vec2,
    crew: i32,
) {
    let own_proj = 1u32 << (5 + slot.min(3));
    commands.spawn((
        SubEntity { owner, remaining_s: f32::MAX, hp: crew },
        SubEntityAi::RogueFighter { idx, ideal_rel },
        fighter_sprite(assets),
        Transform::from_translation(pos.extend(0.4)),
        (
            RigidBody::Dynamic,
            Collider::circle(FIGHTER_RADIUS),
            CollisionLayers::from_bits(FIGHTER_LAYER_BIT, 0xffff_ffff & !FIGHTER_LAYER_BIT & !own_proj),
            Mass(FIGHTER_MASS),
            LockedAxes::ROTATION_LOCKED,
            Position(pos),
            rot,
            LinearVelocity::ZERO,
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ),
    ));
}

/// Canon `PulseLaser`: a `Length`-long line in the weapon colour, flying
/// at `Velocity` (not adding the fighter's own), gone after its first hit.
fn spawn_pulse(commands: &mut Commands, owner: Entity, centre: Vec2, heading: f32, cfg: &RogsqConfig) {
    commands.spawn((
        Projectile { owner, damage: cfg.laser_damage, lifetime: cfg.laser_life_s },
        Sprite::from_color(cfg.laser_color, Vec2::new(1.5, cfg.laser_length)),
        Transform::from_translation(centre.extend(0.5)),
        RigidBody::Dynamic,
        Collider::rectangle(2.0, cfg.laser_length),
        Sensor,
        Mass(0.3),
        Position(centre),
        Rotation::radians(heading - FRAC_PI_2),
        LinearVelocity(Vec2::from_angle(heading) * cfg.laser_speed),
        AngularVelocity::ZERO,
        LinearDamping(0.0),
        AngularDamping(0.0),
        CollisionEventsEnabled,
    ));
}

/// A RogueFighter touched something (canon `RogueFighter::handle_damage`
/// on a collision). Same-side contacts are ignored. Ramming a ship, an
/// enemy fighter/drone or (with `AsteroidsKill`) an asteroid destroys the
/// fighter and deals `SuicideDamage` to what it hit; a planet deals
/// `ceil(crew / 3)` (mcbodies.cpp `Planet::inflict_damage`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn fighter_contact(
    commands: &mut Commands,
    assets: &AssetServer,
    fighter: Entity,
    other: Entity,
    subs: &mut Query<(&mut SubEntity, &mut SubEntityAi)>,
    crews: &mut Query<&mut Crew>,
    ships: &Query<&Ship>,
    planets: &Query<(), With<Planet>>,
    asteroids: &Query<(), With<Asteroid>>,
    asteroid_pos: &Query<&Position, (With<Asteroid>, Without<SubEntity>)>,
    sub_positions: &Query<&Position, With<SubEntity>>,
) {
    let cfg = config();
    let Ok((sub, _)) = subs.get(fighter) else { return };
    if sub.hp <= 0 {
        return;
    }
    let owner = sub.owner;
    let my_slot = ships.get(owner).map(|s| s.player_slot).ok();
    let fpos = sub_positions.get(fighter).map(|p| p.0).unwrap_or_default();
    let mut hp = sub.hp;
    if other == owner {
        return;
    }
    if let Ok(target) = ships.get(other) {
        if Some(target.player_slot) == my_slot {
            return;
        }
        hp = 0;
        if let Ok(mut c) = crews.get_mut(other) {
            c.current = (c.current - cfg.suicide_damage).max(0);
        }
    } else if let Ok((other_sub, other_ai)) = subs.get(other) {
        let other_slot = ships.get(other_sub.owner).map(|s| s.player_slot).ok();
        if other_sub.owner == owner
            || (other_slot.is_some() && other_slot == my_slot)
            || matches!(other_ai, SubEntityAi::DriftAndCollect { .. })
        {
            return;
        }
        hp = 0;
        if let Ok((mut o, _)) = subs.get_mut(other) {
            o.hp -= cfg.suicide_damage;
            if o.hp <= 0 {
                if let Ok(p) = sub_positions.get(other) {
                    crate::ship::spawn_asteroid_explosion(commands, assets, p.0, 12.0);
                }
                commands.entity(other).sim_despawn();
            }
        }
    } else if asteroids.contains(other) {
        if !cfg.asteroids_kill {
            return;
        }
        hp = 0;
        // Its suicide damage (1) is enough to shatter the rock.
        if let Ok(p) = asteroid_pos.get(other) {
            crate::ship::spawn_asteroid_explosion(commands, assets, p.0, 24.0);
        }
        commands.entity(other).sim_despawn();
    } else if planets.contains(other) {
        hp -= (hp + 2) / 3;
    } else {
        return;
    }
    if let Ok((mut s, _)) = subs.get_mut(fighter) {
        s.hp = hp;
    }
    if hp <= 0 {
        crate::ship::spawn_asteroid_explosion(commands, assets, fpos, 14.0);
        commands.entity(fighter).sim_despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_formations_parse() {
        let cfg = config();
        assert_eq!(cfg.formations.len(), 5);
        assert!(cfg.formations.iter().all(|f| f.len() == 11 && f[0] == Vec2::ZERO));
        assert_eq!(cfg.formations[0][10], Vec2::new(0.0, -1000.0));
        assert_eq!(cfg.fighter_crew, 2);
        assert!((cfg.laser_life_s - 1.6).abs() < 1e-6);
        // Heading up, TW y = -100 (behind) is world y = -100; TW x = -100
        // lands on the leader's right.
        let up = Rotation::radians(0.0);
        assert_eq!(slot_offset(Vec2::new(0.0, -100.0), &up), Vec2::new(0.0, -100.0));
        assert_eq!(slot_offset(Vec2::new(-100.0, 0.0), &up), Vec2::new(100.0, 0.0));
    }
}
