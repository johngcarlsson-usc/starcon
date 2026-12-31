//! Alary BattleCruiser turrets (render only). The sim (`tick_alary_turrets`
//! in ship.rs) fires from the three canon mounts; this draws a turret on
//! each mount that swings toward the nearest enemy within its 180 deg arc
//! (canon AlaryBCTurret: std angle +/- 90 deg, TurnRate 2) and shows its
//! firing frame briefly after a shot. HD sets (64 frames at 2x) when HD art
//! is on, else the classic 128-frame sets (`shot_t0_NNN_tga.png` idle,
//! `shot_t1_NNN_tga.png` firing).

use bevy::prelude::*;

use crate::ship::{AlaryTurrets, Ship, ShipClass};

const R: f32 = 70.7;
/// Canon mounts (shpalabc.cpp: radius 70.7 at 0/120/240 deg from the
/// nose), ship-local with +Y forward.
pub const TURRET_MOUNTS: [Vec2; 3] = [
    Vec2::new(0.0, R),
    Vec2::new(R * 0.866_025_4, -R * 0.5),
    Vec2::new(-R * 0.866_025_4, -R * 0.5),
];
/// Each turret's rest angle (ship-local, CCW from the nose): it faces out
/// from its mount.
const REST: [f32; 3] = [0.0, -2.094_395_1, 2.094_395_1];
/// How long the firing frame shows after a shot (s).
const FLASH_S: f32 = 0.12;
/// Turret turn rate (rad/s): canon TurnRate 2 (`sc2_turning(2.0)`).
fn turn_rate() -> f32 {
    crate::ship::sc2_turning(2.0)
}

pub struct AlaryFxPlugin;

impl Plugin for AlaryFxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            draw_turrets
                .after(crate::starfield::apply_toroidal_render_offset)
                .before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

#[derive(Component)]
struct TurretVis {
    ship: Entity,
    idx: usize,
    /// Ship-local angle, eased toward the aim.
    angle: f32,
}

struct Frames {
    hd: bool,
    idle: Vec<Handle<Image>>,
    fire: Vec<Handle<Image>>,
}

fn load_frames(assets: &AssetServer) -> Frames {
    if crate::hdart::use_hd(ShipClass::Alabc) {
        let set = |s: &str| (0..64).map(|i| assets.load(format!("ships_hd/alabc/{s}/r{i:02}.png"))).collect();
        Frames { hd: true, idle: set("shot_t0"), fire: set("shot_t1") }
    } else {
        let set = |s: &str| (0..128).map(|i| assets.load(format!("ships/alabc/sprites/{s}_{i:03}_tga.png"))).collect();
        Frames { hd: false, idle: set("shot_t0"), fire: set("shot_t1") }
    }
}

#[allow(clippy::type_complexity)]
fn draw_turrets(
    mut commands: Commands,
    time: Res<Time<Real>>,
    assets: Res<AssetServer>,
    mut frames: Local<Option<Frames>>,
    ships: Query<(Entity, &Ship, &ShipClass, &Transform, &avian2d::prelude::Rotation, Option<&AlaryTurrets>), Without<TurretVis>>,
    mut turrets: Query<(Entity, &mut TurretVis, &mut Sprite, &mut Transform, &mut Visibility), Without<Ship>>,
) {
    let alarys: Vec<_> = ships.iter().filter(|(_, _, c, ..)| **c == ShipClass::Alabc).collect();
    // Despawn turrets whose ship is gone (dead ships are disabled).
    let mut have = std::collections::HashSet::new();
    for (e, t, ..) in &turrets {
        if alarys.iter().any(|(s, ..)| *s == t.ship) {
            have.insert((t.ship, t.idx));
        } else {
            commands.entity(e).despawn();
        }
    }
    if alarys.is_empty() {
        return;
    }
    let f = frames.get_or_insert_with(|| load_frames(&assets));
    if f.hd != crate::hdart::use_hd(ShipClass::Alabc) {
        *f = load_frames(&assets);
    }
    for (e, ..) in &alarys {
        for idx in 0..3 {
            if !have.contains(&(*e, idx)) {
                commands.spawn((
                    TurretVis { ship: *e, idx, angle: REST[idx] },
                    Sprite { image: f.idle[0].clone(), ..default() },
                    Transform::default(),
                    Visibility::Hidden,
                ));
            }
        }
    }
    let dt = time.delta_secs().min(0.05);
    let n = f.idle.len();
    let step = std::f32::consts::TAU / n as f32;
    for (_, mut t, mut sprite, mut tf, mut vis) in &mut turrets {
        let Some((_, ship, _, stf, srot, st)) = alarys.iter().find(|(s, ..)| *s == t.ship) else { continue };
        // The hull's transform holds only the sub-frame residual: take the
        // heading from the physics rotation.
        let heading = srot.sin.atan2(srot.cos);
        let scale = stf.scale.x.abs().max(0.01);
        let mount = TURRET_MOUNTS[t.idx] * scale;
        let at = stf.translation.truncate() + Vec2::from_angle(heading).rotate(mount);
        // Aim: nearest enemy ship, if the turrets are on and it is inside
        // this turret's arc; else back to rest.
        let mut want = REST[t.idx];
        if st.is_some_and(|s| s.on) {
            let enemy = ships
                .iter()
                .filter(|(_, s, ..)| crate::ship::hostile(s.player_slot, ship.player_slot))
                .map(|(_, _, _, etf, _, _)| crate::physics::min_image(etf.translation.truncate() - at))
                .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
            if let Some(d) = enemy {
                // Ship-local angle of the enemy, CCW from the nose.
                let local = (d.y.atan2(d.x) - std::f32::consts::FRAC_PI_2) - heading;
                let off = wrap(local - REST[t.idx]);
                if off.abs() <= std::f32::consts::FRAC_PI_2 {
                    want = REST[t.idx] + off;
                }
            }
        }
        let d = wrap(want - t.angle);
        let max = turn_rate() * dt;
        t.angle = wrap(t.angle + d.clamp(-max, max));
        let firing = st.is_some_and(|s| s.on && s.recharge_s[t.idx] > 6.0 / 20.0 - FLASH_S);
        let world = heading + t.angle;
        let idx = (((-world) / std::f32::consts::TAU * n as f32).rem_euclid(n as f32).round() as usize) % n;
        let set = if firing { &f.fire } else { &f.idle };
        if sprite.image != set[idx] {
            sprite.image = set[idx].clone();
        }
        // Both sets draw at the original 32 px (HD frames are 2x).
        sprite.custom_size = Some(Vec2::splat(32.0 * scale));
        let residual = wrap(world + idx as f32 * step);
        tf.translation = at.extend(stf.translation.z + 0.01);
        tf.rotation = Quat::from_rotation_z(residual);
        if *vis != Visibility::Inherited {
            *vis = Visibility::Inherited;
        }
    }
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}
