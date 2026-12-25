//! Utwig hyper combo: Ultron Discharge.
//!
//! The Jugger raises an enormous glowing version of its absorbing shield
//! for 1.2 s, swinging its nose onto the nearest enemy meanwhile. Every enemy shot that reaches it is swallowed — no damage —
//! and charges the shield (it brightens and crackles; like the normal
//! shield, each hit also tops up the battery). Then it lets go a massive
//! forward beam whose width and damage scale with what it soaked up: 10
//! damage in all with nothing absorbed, rising to 30 at 12+ points of
//! absorbed damage, and 26 → 92 to either side. The beam sweeps after the
//! enemy at 0.7 rad/s, which a fast ship close by outruns.
//!
//! Sim (rolled back): the absorbed total is `UltimateState::utw_absorbed`;
//! shots are absorbed by distance (anything inside the shield radius is
//! removed before it can touch the hull) and the beam's damage is a fixed
//! per-tick share of its total. Render: the shield is a pale blue flare +
//! ring, the beam a prismatic column (hyper-beam style 7).

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, h01, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KZER};
use super::{render_phase_t, render_pos, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::{spawn_ember, Ember, FxKit};
use crate::rollback::SimDespawnExt;
use crate::ship::Ship;

pub(super) const UTW_SHIELD_S: f32 = 1.2;
pub(super) const UTW_BEAM_S: f32 = 1.2;
const SHIELD_R: f32 = 110.0;
const BEAM_LEN: f32 = 1100.0;
const NOSE: f32 = 30.0;
/// Absorbed damage at which the beam is at full strength.
const FULL_CHARGE: i32 = 12;
/// How fast the Jugger swings onto the enemy (rad/s): shield up, then firing.
const SWING: f32 = 3.2;
const SWEEP: f32 = 0.7;
const BASE_DAMAGE: f32 = 10.0;
const MAX_DAMAGE: f32 = 30.0;
const HALF_W_MIN: f32 = 26.0;
const HALF_W_MAX: f32 = 92.0;
/// The beam deals its damage over this part of its life.
const BEAM_HOT_S: f32 = 1.0;
const HULL_R: f32 = 26.0;

pub(super) fn build(app: &mut App) {
    app.init_resource::<UtwFx>()
        .add_systems(
            FixedUpdate,
            tick_utwig.run_if(crate::netcode::role_is_authoritative).run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, draw_utwig.after(super::sync_ultimate_fx));
}

fn charge(state: &UltimateState) -> f32 {
    (state.utw_absorbed.max(0) as f32 / FULL_CHARGE as f32).min(1.0)
}

fn half_width(state: &UltimateState) -> f32 {
    HALF_W_MIN + (HALF_W_MAX - HALF_W_MIN) * charge(state)
}

/// Shield: swallow enemy shots inside it. Beam: burn what's in the column.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn tick_utwig(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    mut ships: Query<(Entity, &Ship, &Position, &mut Rotation)>,
    projectiles: Query<(Entity, &Position, &crate::ship::Projectile), Without<Ship>>,
    mut batteries: Query<&mut crate::ship::Battery>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Utwig {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, pos, rot)) = ships.get(p1) else { return };
    let (slot, at, mut fwd) = (me.player_slot, pos.0, Vec2::new(-rot.sin, rot.cos));
    let rate = match state.phase {
        UltimatePhase::UtwShield => SWING,
        UltimatePhase::UtwBeam => SWEEP,
        _ => return,
    };
    // This hull turns far too slowly to aim by hand: it swings by itself.
    if let Some(d) = super::stage::nearest_enemy(ships.iter().map(|(_, s, p, _)| (s, p, false)), slot, at) {
        let turn = fwd.angle_to(d).clamp(-rate * DT, rate * DT);
        fwd = Vec2::from_angle(turn).rotate(fwd).normalize_or(fwd);
        if let Ok((.., mut rot)) = ships.get_mut(p1) {
            *rot = Rotation::from_sin_cos(-fwd.x, fwd.y);
        }
    }
    match state.phase {
        UltimatePhase::UtwShield => {
            if state.phase_ticks == 0 {
                state.utw_absorbed = 0;
            }
            let mut soaked = 0;
            for (e, p, proj) in &projectiles {
                let friendly = proj.owner == p1 || ships.get(proj.owner).is_ok_and(|o| !crate::ship::hostile(o.1.player_slot, slot));
                if friendly || crate::physics::min_image(p.0 - at).length() > SHIELD_R {
                    continue;
                }
                soaked += proj.damage.max(1);
                if let Ok(mut ec) = commands.get_entity(e) {
                    ec.sim_despawn();
                }
            }
            if soaked > 0 {
                state.utw_absorbed += soaked;
                if let Ok(mut b) = batteries.get_mut(p1) {
                    b.current = (b.current + soaked).min(b.max);
                }
            }
        }
        UltimatePhase::UtwBeam => {
            let hot = (BEAM_HOT_S / DT) as u32;
            let k = state.phase_ticks;
            if k >= hot {
                return;
            }
            let total = BASE_DAMAGE + (MAX_DAMAGE - BASE_DAMAGE) * charge(&state);
            let dmg = ((total * (k + 1) as f32 / hot as f32).floor() - (total * k as f32 / hot as f32).floor()) as i32;
            if dmg <= 0 {
                return;
            }
            let origin = at + fwd * NOSE;
            let hw = half_width(&state);
            for (e, s, p, _) in &ships {
                if e == p1 || !crate::ship::hostile(s.player_slot, slot) {
                    continue;
                }
                let d = crate::physics::min_image(p.0 - origin);
                let along = d.dot(fwd);
                if along < -HULL_R || along > BEAM_LEN + HULL_R || d.perp_dot(fwd).abs() > hw + HULL_R {
                    continue;
                }
                let factor = shields.get(e).map(|s| s.damage_factor).unwrap_or(1.0);
                let d = ((dmg as f32 * factor).round() as i32).max(0);
                if let Ok(mut crew) = crews.get_mut(e) {
                    crew.current = (crew.current - d).max(0);
                }
            }
        }
        _ => {}
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct UtwFx {
    key: Option<(Entity, u64)>,
    bubble: Option<(Entity, Handle<HyperBeamMaterial>)>,
    ring: Option<(Entity, Handle<HyperBeamMaterial>)>,
    beam: Option<(Entity, Handle<HyperBeamMaterial>)>,
    absorbed_seen: i32,
    fired: bool,
    n: u32,
}

const PRISM: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 1.0, 1.0),
    mid: Vec3::new(0.6, 0.85, 1.0),
    edge: Vec3::new(0.35, 0.55, 1.0),
    body_r: 0.38,
    ..KZER
};

#[allow(clippy::too_many_arguments)]
fn draw_utwig(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<UtwFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<HyperBeamQuad>)>,
    mut quads: Query<(&mut Transform, &mut Visibility), With<HyperBeamQuad>>,
    kit: Option<Res<FxKit>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
) {
    let on = state.variant == UltimateVariant::Utwig && matches!(state.phase, UltimatePhase::UtwShield | UltimatePhase::UtwBeam);
    let key = state.key();
    if !on || fx.key != key {
        let f = &mut *fx;
        for (e, _) in f.bubble.take().into_iter().chain(f.ring.take()).chain(f.beam.take()) {
            commands.entity(e).try_despawn();
        }
        *fx = UtwFx::default();
        if !on {
            return;
        }
        fx.key = key;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((pos, rot)) = ships.get(p1) else { return };
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let at = render_pos(pos.0, focus);
    let fwd = Vec2::new(-rot.sin, rot.cos);
    let t = render_phase_t(&state, &clock);
    let now = time.elapsed_secs();
    let c = charge(&state);
    let mut quad = |z: f32, mats: &mut Assets<HyperBeamMaterial>| {
        let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
        let e = commands
            .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_xyz(0.0, 0.0, z), Visibility::Hidden))
            .id();
        (e, mat)
    };
    if fx.bubble.is_none() {
        fx.bubble = Some(quad(0.55, &mut mats));
        fx.ring = Some(quad(0.56, &mut mats));
        fx.beam = Some(quad(0.62, &mut mats));
    }
    let (be, bm) = fx.bubble.clone().unwrap();
    let (re, rm) = fx.ring.clone().unwrap();
    let (we, wm) = fx.beam.clone().unwrap();

    let shield = state.phase == UltimatePhase::UtwShield;
    // Shield: swells in, brightens with every hit; fades as the beam goes.
    let up = if shield { (t / 0.25).min(1.0) } else { (1.0 - t / 0.3).max(0.0) };
    let flash = (fx.absorbed_seen < state.utw_absorbed) as u8 as f32;
    for (e, m, style, size, inten) in [
        (be, &bm, 2.0, SHIELD_R * 2.6, (0.35 + 0.9 * c + 0.8 * flash) * up),
        (re, &rm, 5.0, SHIELD_R * 2.5, (0.7 + 1.2 * c + 1.0 * flash) * up),
    ] {
        if let Ok((mut xf, mut vis)) = quads.get_mut(e) {
            *vis = if up > 0.01 { Visibility::Visible } else { Visibility::Hidden };
            let s = size * (0.9 + 0.1 * up) * (1.0 + 0.03 * (now * 17.0).sin());
            xf.translation = at.extend(if style > 4.0 { 0.56 } else { 0.55 });
            xf.rotation = Quat::from_rotation_z(now * 0.8);
            xf.scale = Vec3::new(s, s, 1.0);
        }
        if let Some(mat) = mats.get_mut(m) {
            mat.u = beam_uniform(&PRISM, style, now, inten, 1.0, 4.0, now * 0.6);
        }
    }
    // Crackle on each absorbed hit.
    if state.utw_absorbed > fx.absorbed_seen {
        fx.absorbed_seen = state.utw_absorbed;
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/utwju/sounds/wave_b01.wav")), PlaybackSettings::DESPAWN));
        if let Some(kit) = kit.as_ref() {
            for i in 0..14u32 {
                fx.n = fx.n.wrapping_add(1);
                let a = h01(fx.n, i) * std::f32::consts::TAU;
                let p = at + Vec2::from_angle(a) * SHIELD_R;
                spawn_ember(&mut commands, kit, p, Vec2::from_angle(a).perp() * (200.0 + 300.0 * h01(fx.n, i + 9)), Ember {
                    life: 0.25,
                    size0: 5.0,
                    size1: 1.0,
                    col0: LinearRgba::new(1.5, 2.0, 3.0, 1.0),
                    col1: LinearRgba::new(0.3, 0.5, 1.0, 0.0),
                    damp: 2.0,
                    stretch: 0.02,
                    z: 0.57,
                    ..default()
                });
            }
        }
    }
    // The discharge.
    if let Ok((mut xf, mut vis)) = quads.get_mut(we) {
        if shield {
            *vis = Visibility::Hidden;
        } else {
            if !fx.fired {
                fx.fired = true;
                if let Some(s) = shake.as_mut() {
                    s.add(0.4 + 0.5 * c);
                }
                commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/utwju/sounds/wave_a01.wav")), PlaybackSettings::DESPAWN));
            }
            let p = (t / 0.08).min(1.0) * ((UTW_BEAM_S - t) / 0.25).clamp(0.0, 1.0);
            let w = half_width(&state) * 2.0 / PRISM.body_r * (0.8 + 0.2 * p) * (1.0 + 0.04 * (now * 41.0).sin());
            let origin = at + fwd * NOSE;
            *vis = if p > 0.01 { Visibility::Visible } else { Visibility::Hidden };
            xf.translation = (origin + fwd * (BEAM_LEN * 0.5 - 20.0)).extend(0.62);
            xf.rotation = Quat::from_rotation_z(fwd.y.atan2(fwd.x) - std::f32::consts::FRAC_PI_2);
            xf.scale = Vec3::new(w, BEAM_LEN + 40.0, 1.0);
            if let Some(mat) = mats.get_mut(&wm) {
                mat.u = beam_uniform(&PRISM, 7.0, now, p * (1.2 + 0.6 * c), (BEAM_LEN + 40.0) / w, 2.0, (-t * 9.0).exp());
            }
            if p > 0.1 {
                crate::fxlab::spawn_light_decay(&mut commands, origin + fwd * 200.0, PRISM.mid, 300.0, 1.5 * p, 0.05);
            }
        }
    }
}
