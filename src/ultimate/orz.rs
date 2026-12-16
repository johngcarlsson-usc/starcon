//! Orz hyper combo: the silver gunner.
//!
//! Frozen beat: the Nemesis snaps a half barrel roll and shows its silver
//! underside. Then, with time running, the pilot keeps full normal flight
//! control while the silver turret on the underside tracks the nearest
//! opponent by itself (fast, but with a capped turn rate so it visibly
//! swings) and fires the Orz's normal cannon shot as a machine gun, with
//! no battery cost. At the end it rolls back upright.
//!
//! Sim (rolled back): the turret's world heading is `UltimateState::
//! orz_aim`; the gun fires on fixed ticks with a keyed-random spread. The
//! normal primary is held off during the combo (the turret cooldown is
//! pinned), the special (space marines) stays usable, and
//! `OrzTurret.offset_rad` is pointed at the aim so the regular turret
//! code and overlay agree with it.
//!
//! Render: the real HD art from `assets/ships_hd/orzne/hyper/`
//! (see its README.md / manifest.json):
//!   roll/f00..f18.png   — the half roll, ship-local nose-up, 60 Hz (0.3 s),
//!                         upright → upside down, both turrets drawn aimed
//!                         ahead (the turret overlay is hidden meanwhile);
//!                         played backwards to roll back
//!   under/r00..r63.png  — silver underside hull, HD hull convention
//!   turret/r00..r63.png — silver turret, same frame order as orzne/shot_d,
//!                         pivot = canvas centre = ship centre, drawn above
//! All 120×120 at 2 px per unit (drawn at 1/HD_SCALE). With classic art
//! (ShipArt HD off) a stand-in is used instead: the classic hull squashed
//! across its wings and back during the roll, everything tinted silver.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::{render_phase_t, UltRenderClock, UltimatePhase, UltimateSim, UltimateState, UltimateVariant, DT};
use crate::ship::{OrzTurret, Ship, SC2_RANGE_SCALE, SC2_VEL_SCALE};

/// Frozen half roll (the art's 19 frames at 60 Hz).
pub(super) const ORZ_ROLL_S: f32 = 0.3;
/// The OrzRoll phase itself: one tick (the roll now plays during the
/// zoom-in). Kept as a phase so the turret aim is seeded on its first tick.
pub(super) const ORZ_ROLL_PHASE_S: f32 = 1.0 / 64.0;
/// Gunner phase, time running; the last `ORZ_ROLL_S` of it rolls back.
pub(super) const ORZ_GUN_S: f32 = 5.0;
/// One round every this many ticks: 64/5 = 12.8 rounds per second.
const GUN_EVERY_TICKS: u32 = 5;
/// Damage per round (the normal cannon does 3 at 5 shots/s; the machine
/// gun does 1 at 12.8/s).
const GUN_DAMAGE: i32 = 1;
/// Spread either side of the turret's heading (rad).
const GUN_SPREAD: f32 = 0.07;
/// Turret slew limit (rad/s): fast, but it visibly swings.
const TURRET_TURN: f32 = 6.0;
/// The normal Orz cannon: velocity 120, range 20, 8 px shot.
const SHOT_SPEED: f32 = 120.0 * SC2_VEL_SCALE;
const SHOT_LIFE: f32 = (20.0 * SC2_RANGE_SCALE) / SHOT_SPEED;
const SHOT_SIZE: f32 = 8.0;
const MUZZLE: f32 = 28.0;

const SILVER: Color = Color::srgb(0.82, 0.88, 1.0);

pub(super) fn build(app: &mut App) {
    app.init_resource::<OrzArt>()
        .add_systems(
            UltimateSim,
            tick_orz_roll.after(super::advance_ultimate).run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(
            FixedUpdate,
            tick_orz_gunner
                .after(crate::ship::apply_player_input)
                .run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(Update, preload_orz_art)
        .add_systems(
            PostUpdate,
            draw_orz_hyper
                .after(crate::starfield::apply_toroidal_render_offset)
                .before(bevy::transform::TransformSystems::Propagate),
        );
}

fn heading_of(rot: &Rotation) -> f32 {
    rot.sin.atan2(rot.cos)
}

fn wrap_pi(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

/// First tick of the roll: the turret starts where it was aimed.
fn tick_orz_roll(mut state: ResMut<UltimateState>, ships: Query<(&Rotation, Option<&OrzTurret>), With<Ship>>) {
    if state.variant != UltimateVariant::Orz || state.phase != UltimatePhase::OrzRoll || state.phase_ticks != 0 {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((rot, turret)) = ships.get(p1) else { return };
    state.orz_aim = wrap_pi(heading_of(rot) + turret.map_or(0.0, |t| t.offset_rad));
}

/// Gunner phase (FixedUpdate): slew the turret onto the nearest opponent
/// and fire a round every `GUN_EVERY_TICKS` ticks (not during the roll
/// back). Order-independent with `ship::tick_orz_turret`: the aim lives
/// in `UltimateState`, and the turret cooldown is pinned every tick.
#[allow(clippy::type_complexity)]
fn tick_orz_gunner(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    rand: crate::rng::SimRand,
    mut ships: Query<(Entity, &Ship, &Position, &Rotation, &LinearVelocity, Option<&mut OrzTurret>)>,
) {
    if state.variant != UltimateVariant::Orz || state.phase != UltimatePhase::OrzGunner {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, firer, fpos, frot, fvel, _)) = ships.get(p1) else { return };
    let (slot, pos, heading, vel) = (firer.player_slot, fpos.0, heading_of(frot), fvel.0);
    // Nearest opponent (wrap-aware; ties by slot then ship key).
    let target = ships
        .iter()
        .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
        .map(|(_, s, p, _, v, _)| {
            let d = crate::physics::min_image(p.0 - pos);
            (d.length_squared(), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), d, v.0)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
        // Lead the target: rounds inherit the Orz's velocity, so in the
        // Orz's frame they fly at SHOT_SPEED and the target moves at its
        // velocity relative to the Orz. Aim where they'd meet (first
        // order); with no solution, aim straight at it.
        .map(|t| {
            let (d, rel_v) = (t.3, t.4 - vel);
            match super::intercept_time(d, rel_v, SHOT_SPEED) {
                Some(time) if time < SHOT_LIFE => d + rel_v * time,
                _ => d,
            }
        });
    if let Some(d) = target {
        // Heading convention: forward = (-sin h, cos h).
        let want = (-d.x).atan2(d.y);
        let step = wrap_pi(want - state.orz_aim).clamp(-TURRET_TURN * DT, TURRET_TURN * DT);
        state.orz_aim = wrap_pi(state.orz_aim + step);
    }
    if let Ok((.., Some(mut turret))) = ships.get_mut(p1) {
        turret.offset_rad = wrap_pi(state.orz_aim - heading);
        // Hold the normal primary off while the machine gun runs.
        turret.fire_cooldown_s = 1.0;
    }
    if state.phase_ticks % GUN_EVERY_TICKS != 0 || state.phase_timer_s > ORZ_GUN_S - ORZ_ROLL_S {
        return;
    }
    let mut rng = rand.keyed(crate::rng::salt("orz_gunner"), crate::rng::ship_key(slot, pos));
    let h = state.orz_aim + rng.signed_unit() * GUN_SPREAD;
    let dir = Vec2::new(-h.sin(), h.cos());
    let muzzle = pos + dir * MUZZLE;
    commands.spawn((
        crate::ship::Projectile { owner: p1, damage: GUN_DAMAGE, lifetime: SHOT_LIFE },
        Sprite {
            image: assets.load("ships/orzne/sprites/shot_a01.png"),
            custom_size: Some(Vec2::splat(SHOT_SIZE)),
            ..default()
        },
        Transform::from_translation(muzzle.extend(0.5)),
        RigidBody::Dynamic,
        Collider::circle(SHOT_SIZE * 0.5),
        // Unlike the normal shot, a sensor: 12.8 rounds a second of
        // physical impacts would shove the target clean out of range.
        Sensor,
        Mass(0.5 + GUN_DAMAGE as f32 * 0.4),
        Position(muzzle),
        Rotation::radians(h),
        LinearVelocity(vel + dir * SHOT_SPEED),
        AngularVelocity::ZERO,
        LinearDamping(0.0),
        AngularDamping(0.0),
        CollisionEventsEnabled,
    ));
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

/// The hyper art, loaded once an Orz is in the match.
#[derive(Resource, Default)]
struct OrzArt {
    roll: Vec<Handle<Image>>,
    under: Vec<Handle<Image>>,
    turret: Vec<Handle<Image>>,
}

fn preload_orz_art(mut art: ResMut<OrzArt>, assets: Res<AssetServer>, ships: Query<&crate::ship::ShipClass, Added<crate::ship::ShipClass>>) {
    if !art.roll.is_empty() || !ships.iter().any(|c| *c == crate::ship::ShipClass::Orzne) {
        return;
    }
    let base = "ships_hd/orzne/hyper";
    art.roll = (0..19).map(|i| assets.load(format!("{base}/roll/f{i:02}.png"))).collect();
    art.under = (0..64).map(|i| assets.load(format!("{base}/under/r{i:02}.png"))).collect();
    art.turret = (0..64).map(|i| assets.load(format!("{base}/turret/r{i:02}.png"))).collect();
}

/// Frame index + leftover rotation for heading `a` (frame 0 north,
/// clockwise — the rounding `ship::swap_rotation_frame` uses).
fn frame_for(a: f32, n: usize) -> (usize, f32) {
    use std::f32::consts::TAU;
    let nf = n as f32;
    let idx = (((-a) / TAU * nf).rem_euclid(nf).round() as usize) % n;
    (idx, wrap_pi(a + idx as f32 * TAU / nf))
}

/// Marker on the stand-in hull / silver turret sprites.
#[derive(Component)]
struct OrzHyperSprite;

/// Draw the combo (PostUpdate, after the toroidal render offset, so the
/// ship's `Transform` already holds where it's drawn). While it plays the
/// real hull and its turret overlay are hidden (alpha 0, restored after)
/// and our own hull + silver turret are drawn in their place.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_orz_hyper(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    art: Res<OrzArt>,
    mut commands: Commands,
    mut ours: Local<Option<(Entity, Entity)>>,
    mut hidden: Local<Vec<(Entity, Color)>>,
    mut shimmered: Local<Option<(Entity, u64)>>,
    mut shimmer: ResMut<crate::fxlab::ShimmerRequests>,
    mut ships: Query<(&Rotation, &crate::ship::ShipFrames, &mut Sprite, &Transform), (With<Ship>, Without<OrzHyperSprite>)>,
    mut overlays: Query<(Entity, &crate::ship::OverlaySprite, &mut Sprite), (Without<Ship>, Without<OrzHyperSprite>)>,
    mut drawn: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<OrzHyperSprite>, Without<Ship>)>,
) {
    // The half roll plays during the camera's zoom-in (finishing as it
    // peaks); the ship stays flipped through the zoom-out and the
    // one-tick OrzRoll phase.
    let roll = state.variant == UltimateVariant::Orz
        && matches!(
            state.phase,
            UltimatePhase::DramaticZoomIn | UltimatePhase::DramaticZoomOut | UltimatePhase::OrzRoll
        );
    let gun = state.variant == UltimateVariant::Orz && state.phase == UltimatePhase::OrzGunner;
    let ship_e = state.player_entity.filter(|_| roll || gun);
    // Put back whatever we hid that isn't the current gunner any more.
    hidden.retain(|(e, col)| {
        if Some(*e) == ship_e || overlays.get(*e).is_ok_and(|o| Some(o.1.parent) == ship_e) {
            return true;
        }
        if let Ok((.., mut s, _)) = ships.get_mut(*e) {
            s.color = *col;
        } else if let Ok((_, _, mut s)) = overlays.get_mut(*e) {
            s.color = *col;
        }
        false
    });
    let Some(p1) = ship_e else {
        if let Some((a, b)) = ours.take() {
            commands.entity(a).try_despawn();
            commands.entity(b).try_despawn();
        }
        return;
    };
    let (hull_e, turret_e) = *ours.get_or_insert_with(|| {
        let mk = |c: &mut Commands, z: f32| c.spawn((OrzHyperSprite, Sprite::default(), Transform::from_xyz(0.0, 0.0, z), Visibility::Hidden)).id();
        (mk(&mut commands, 0.49), mk(&mut commands, 0.495))
    });
    let Ok((rot, frames, mut ship_sprite, ship_xf)) = ships.get_mut(p1) else { return };
    let heading = heading_of(rot);
    let at = ship_xf.translation.truncate();
    let scale = ship_xf.scale;
    let hd = frames.scale > 1.0 && art.roll.len() == 19 && art.under.len() == 64 && art.turret.len() == 64;
    if !hidden.iter().any(|(e, _)| *e == p1) {
        hidden.push((p1, ship_sprite.color));
    }
    ship_sprite.color = ship_sprite.color.with_alpha(0.0);
    let classic_frames = frames.frames.clone();
    let classic_size = ship_sprite.custom_size;
    let mut overlay_frames = Vec::new();
    let mut overlay_size = None;
    for (oe, ov, mut os) in &mut overlays {
        if ov.parent != p1 {
            continue;
        }
        if !hidden.iter().any(|(e, _)| *e == oe) {
            hidden.push((oe, os.color));
        }
        os.color = os.color.with_alpha(0.0);
        overlay_frames = ov.frames.clone();
        overlay_size = os.custom_size;
    }

    // Roll progress 0 (upright) .. 1 (upside down).
    let t = render_phase_t(&state, &clock);
    let roll_k = if state.phase == UltimatePhase::DramaticZoomIn {
        ((t - (super::PHASE_ZOOM_IN_S - ORZ_ROLL_S)) / ORZ_ROLL_S).clamp(0.0, 1.0)
    } else if roll {
        1.0
    } else {
        ((ORZ_GUN_S - t) / ORZ_ROLL_S).clamp(0.0, 1.0)
    };
    let rolling = roll_k < 1.0;
    // A shimmer sweeps over the hull as the roll begins (once per combo).
    if roll_k > 0.0 && *shimmered != state.key() {
        *shimmered = state.key();
        let hull = 120.0 / crate::hdart::HD_SCALE * scale.x;
        shimmer.0.push((at, heading, hull));
    }
    let hd_size = Some(Vec2::splat(120.0 / crate::hdart::HD_SCALE));

    if let Ok((mut s, mut xf, mut vis)) = drawn.get_mut(hull_e) {
        *vis = Visibility::Visible;
        xf.translation = at.extend(0.49);
        xf.scale = scale;
        if hd {
            if rolling {
                let i = ((roll_k * 18.0).round() as usize).min(18);
                s.image = art.roll[i].clone();
                xf.rotation = Quat::from_rotation_z(heading);
            } else {
                let (i, r) = frame_for(heading, 64);
                s.image = art.under[i].clone();
                xf.rotation = Quat::from_rotation_z(r);
            }
            s.custom_size = hd_size;
            s.color = Color::WHITE;
        } else if !classic_frames.is_empty() {
            // Stand-in: the classic hull, squashed across its wings as it
            // rolls, tinted silver.
            let silver = Color::WHITE.mix(&SILVER, roll_k);
            if rolling {
                s.image = classic_frames[0].clone();
                xf.rotation = Quat::from_rotation_z(heading);
                let squash = (roll_k * std::f32::consts::PI).cos().abs().max(0.06);
                xf.scale = Vec3::new(scale.x * squash, scale.y, scale.z);
            } else {
                let (i, r) = frame_for(heading, classic_frames.len());
                s.image = classic_frames[i].clone();
                xf.rotation = Quat::from_rotation_z(r);
            }
            s.custom_size = classic_size;
            s.color = silver;
        }
    }
    if let Ok((mut s, mut xf, mut vis)) = drawn.get_mut(turret_e) {
        // The roll frames have both turrets drawn in.
        let show = !rolling && (hd || !overlay_frames.is_empty());
        *vis = if show { Visibility::Visible } else { Visibility::Hidden };
        if show {
            let aim = state.orz_aim;
            xf.translation = at.extend(0.495);
            xf.scale = scale;
            if hd {
                let (i, r) = frame_for(aim, 64);
                s.image = art.turret[i].clone();
                s.custom_size = hd_size;
                s.color = Color::WHITE;
                xf.rotation = Quat::from_rotation_z(r);
            } else {
                let (i, r) = frame_for(aim, overlay_frames.len());
                s.image = overlay_frames[i].clone();
                s.custom_size = overlay_size;
                s.color = SILVER;
                xf.rotation = Quat::from_rotation_z(r);
            }
        }
    }
}
