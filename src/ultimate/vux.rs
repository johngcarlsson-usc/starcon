//! VUX hyper combo: The Great Infestation.
//!
//! The Intruder ejects one enormous, pulsating limpet that chases the
//! nearest enemy (700 wu/s, turning 3.5 rad/s, for up to 2.5 s). If it
//! lands it deals 3 damage and the infestation starts: little green
//! limpets breed across the enemy hull (one every 5 ticks, up to 24, so
//! the ship is covered in under 2 s), gnawing 1 crew every 0.5 s for 4 s
//! (8 more) and dragging it down to 45% of its top speed while they
//! cling. Then they drop off. The slowdown is temporary, unlike a normal
//! limpet's. The VUX pilot keeps flying throughout.
//!
//! Sim (rolled back): the giant limpet is a sensor body with `VuxGiant`;
//! the victim and the infestation run off `UltimateState::vux_victim`
//! and the phase timer. The little limpets are render-only.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::{render_phase_t, render_pos, UltRenderClock, UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::ShotFx;
use crate::rollback::SimDespawnExt;
use crate::ship::Ship;

pub(super) const VUX_CHASE_S: f32 = 2.5;
pub(super) const VUX_INFEST_S: f32 = 4.0;
const GIANT_SPEED: f32 = 700.0;
const GIANT_TURN: f32 = 3.5;
const GIANT_SIZE: f32 = 46.0;
const GIANT_DAMAGE: i32 = 3;
const BREED_TICKS: u32 = 5;
const MAX_LIMPETS: u32 = 24;
const GNAW_TICKS: u32 = 32;
const SLOW: f32 = 0.45;

/// The giant limpet (rolled back).
#[derive(Component, Debug, Clone)]
pub struct VuxGiant {
    pub owner_slot: usize,
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (tick_infestation, giant_hits)
            .chain()
            .after(crate::ship::apply_player_input)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw_limpets.after(super::sync_ultimate_fx));
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<VuxGiant>();
}

#[allow(clippy::type_complexity)]
fn tick_infestation(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut ships: Query<(Entity, &Ship, &Position, &Rotation, &mut LinearVelocity, &crate::ship::ShipPhysicsDerived), Without<VuxGiant>>,
    mut giants: Query<(Entity, &Position, &mut LinearVelocity), (With<VuxGiant>, Without<Ship>)>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Vux {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, mpos, mrot, ..)) = ships.get(p1) else { return };
    let (slot, at, back) = (me.player_slot, mpos.0, Vec2::new(mrot.sin, -mrot.cos));
    match state.phase {
        UltimatePhase::VuxChase => {
            if state.phase_ticks == 0 {
                state.vux_victim = None;
                // Ejected out of the back, like the normal limpets.
                let from = at + back * 40.0;
                commands.spawn((
                    VuxGiant { owner_slot: slot },
                    ShotFx { color: Vec3::new(0.6, 2.0, 0.5), flash: 30.0, tracer: 26.0, smoke: false },
                    Sprite {
                        image: assets.load("ships/vuxin/sprites/shot_a01.png"),
                        color: Color::srgb(0.7, 1.0, 0.6),
                        custom_size: Some(Vec2::splat(GIANT_SIZE)),
                        ..default()
                    },
                    Transform::from_translation(from.extend(0.5)),
                    RigidBody::Dynamic,
                    Collider::circle(GIANT_SIZE * 0.4),
                    Sensor,
                    Mass(1.0),
                    Position(from),
                    Rotation::default(),
                    LinearVelocity(back * GIANT_SPEED * 0.5),
                    AngularVelocity(2.0),
                    CollisionEventsEnabled,
                ));
                return;
            }
            // Steer onto the nearest enemy (ties by slot, key).
            let target = ships
                .iter()
                .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
                .map(|(_, s, p, ..)| (p.0, s.player_slot, crate::rng::ship_key(s.player_slot, p.0)))
                .collect::<Vec<_>>();
            let last = state.phase_ticks + 1 >= super::phase_total_ticks(state.phase);
            for (e, gp, mut gv) in &mut giants {
                if state.vux_victim.is_some() || last {
                    if let Ok(mut ec) = commands.get_entity(e) {
                        ec.sim_despawn();
                    }
                    continue;
                }
                let Some(tp) = target
                    .iter()
                    .min_by(|a, b| {
                        let (da, db) = (crate::physics::min_image(a.0 - gp.0).length_squared(), crate::physics::min_image(b.0 - gp.0).length_squared());
                        da.total_cmp(&db).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2))
                    })
                    .map(|t| t.0)
                else {
                    continue;
                };
                let want = crate::physics::min_image(tp - gp.0).normalize_or(Vec2::Y);
                let cur = gv.0.normalize_or(want);
                let turn = cur.angle_to(want).clamp(-GIANT_TURN * DT, GIANT_TURN * DT);
                gv.0 = Vec2::from_angle(turn).rotate(cur) * GIANT_SPEED;
            }
        }
        UltimatePhase::VuxInfest => {
            let Some(v) = state.vux_victim else { return };
            if state.phase_ticks % GNAW_TICKS == GNAW_TICKS - 1 {
                if let Ok(mut c) = crews.get_mut(v) {
                    c.current = (c.current - 1).max(0);
                }
            }
            if let Ok((.., mut vel, derived)) = ships.get_mut(v) {
                let cap = derived.speed_max * SLOW;
                if vel.0.length() > cap {
                    vel.0 = vel.0.normalize_or_zero() * cap;
                }
            }
        }
        _ => {}
    }
}

/// The giant limpet latches onto the first enemy it touches.
fn giant_hits(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    mut reader: MessageReader<CollisionStart>,
    giants: Query<(&VuxGiant, &Position)>,
    ships: Query<&Ship>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
    assets: Res<AssetServer>,
) {
    let chasing = state.variant == UltimateVariant::Vux && state.phase == UltimatePhase::VuxChase;
    for ev in reader.read() {
        if !chasing || state.vux_victim.is_some() {
            continue;
        }
        let (ge, other) = if giants.contains(ev.collider1) {
            (ev.collider1, ev.collider2)
        } else if giants.contains(ev.collider2) {
            (ev.collider2, ev.collider1)
        } else {
            continue;
        };
        let Ok((g, gp)) = giants.get(ge) else { continue };
        let Ok(ship) = ships.get(other) else { continue };
        if !crate::ship::hostile(ship.player_slot, g.owner_slot) {
            continue;
        }
        let factor = shields.get(other).map(|s| s.damage_factor).unwrap_or(1.0);
        let dmg = ((GIANT_DAMAGE as f32 * factor).round() as i32).max(0);
        if let Ok(mut c) = crews.get_mut(other) {
            c.current = (c.current - dmg).max(0);
        }
        crate::ship::spawn_asteroid_explosion(&mut commands, &assets, gp.0, 20.0);
        state.vux_victim = Some(other);
        if let Ok(mut ec) = commands.get_entity(ge) {
            ec.sim_despawn();
        }
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Component)]
struct LittleLimpet;

/// The giant limpet pulsates; the little ones breed across the victim's
/// hull (spots fixed in its frame, so they turn with it), wriggle, and
/// pop off at the end.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw_limpets(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut little: Local<Vec<Entity>>,
    mut giants: Query<(&mut Sprite, &mut Transform), (With<VuxGiant>, Without<LittleLimpet>)>,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<LittleLimpet>, Without<VuxGiant>)>,
    mut drawn: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<LittleLimpet>, Without<VuxGiant>)>,
) {
    let now = time.elapsed_secs();
    for (mut s, mut xf) in &mut giants {
        let pulse = 1.0 + 0.18 * (now * 9.0).sin();
        s.custom_size = Some(Vec2::splat(GIANT_SIZE * pulse));
        let _ = &mut xf;
    }
    let infest = state.variant == UltimateVariant::Vux && state.phase == UltimatePhase::VuxInfest;
    let victim = state.vux_victim.filter(|_| infest).and_then(|v| ships.get(v).ok());
    let Some((vp, vr)) = victim else {
        for e in little.drain(..) {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let at = render_pos(vp.0, focus);
    let t = render_phase_t(&state, &clock);
    let count = ((t / (BREED_TICKS as f32 * DT)) as u32 + 1).min(MAX_LIMPETS) as usize;
    let fade = ((VUX_INFEST_S - t) / 0.3).clamp(0.0, 1.0);
    while little.len() < MAX_LIMPETS as usize {
        little.push(
            commands
                .spawn((
                    LittleLimpet,
                    Sprite { image: assets.load("ships/vuxin/sprites/shot_a01.png"), custom_size: Some(Vec2::splat(10.0)), ..default() },
                    Transform::default(),
                    Visibility::Hidden,
                ))
                .id(),
        );
    }
    let rot = Quat::from_rotation_z(vr.sin.atan2(vr.cos));
    for (i, &e) in little.iter().enumerate() {
        let Ok((mut s, mut xf, mut vis)) = drawn.get_mut(e) else { continue };
        if i >= count {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Visible;
        // A spot on the hull (golden-angle spiral), fixed in the ship's frame.
        let a = i as f32 * 2.399_963;
        let r = 6.0 + 24.0 * ((i as f32 + 0.5) / MAX_LIMPETS as f32).sqrt();
        let local = Vec2::from_angle(a) * r;
        let off = (rot * local.extend(0.0)).truncate();
        // Newborns pop in; all of them wriggle; at the end they fly off.
        let age = (t - i as f32 * BREED_TICKS as f32 * DT).max(0.0);
        let grow = (age / 0.15).min(1.0);
        let fly = off.normalize_or(Vec2::Y) * (1.0 - fade) * 60.0;
        xf.translation = (at + off + fly).extend(0.55);
        xf.rotation = Quat::from_rotation_z(now * 3.0 + i as f32);
        let w = 1.0 + 0.15 * (now * 14.0 + i as f32).sin();
        s.custom_size = Some(Vec2::splat(11.0 * grow * w));
        s.color = Color::srgba(0.6, 1.0, 0.45, fade);
    }
}
