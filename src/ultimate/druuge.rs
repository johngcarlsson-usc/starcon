//! Druuge hyper combo: Furnace Shot.
//!
//!   stoke  0.9 s  time stopped: two of the Mauler's own crew go into the
//!                 furnace, the cannon glows white-hot and the ship swings
//!                 its nose toward where the nearest enemy will be.
//!   shot   1.7 s  one gigantic shell, 1050 wu/s, straight on through
//!                 everything: shots and asteroids in its way are gone, a
//!                 ship takes 20 (once) and is flung aside. The recoil hurls
//!                 the Mauler backwards across the arena.
//!
//! Counterplay: it flies dead straight at where you were heading, so change
//! course. A near miss still shoves you away from its path, unharmed.
//!
//! Sim: `stoke` (runs while time is stopped) and `fly`; the shell is plain
//! state (`UltimateState::drg_*`). Everything else is drawing.
use super::stage::*;
use super::warp::Kind;
use super::*;
use crate::fxlab::Ember;
use crate::ship::{hostile, Asteroid, Projectile};

pub(super) const DRUUGE_CHARGE_S: f32 = 0.9;
pub(super) const DRUUGE_SPIN_S: f32 = 1.7;
pub(super) const DRUUGE_COLLAPSE_S: f32 = 0.15;
const CREW_BURNT: i32 = 2;
const SWING: f32 = 2.2;
const SPEED: f32 = 1050.0;
const SHELL_R: f32 = 44.0;
const HULL_R: f32 = 26.0;
const DAMAGE: i32 = 20;
/// A near miss within this distance shoves.
const WAKE_R: f32 = 170.0;
const WAKE: f32 = 1500.0;
const MUZZLE: f32 = 34.0;
const RECOIL: f32 = 950.0;

pub(super) fn build(app: &mut App) {
    app.add_systems(
        UltimateSim,
        stoke
            .after(super::advance_ultimate)
            .run_if(in_state(crate::AppState::InMatch))
            .run_if(crate::netcode::role_is_authoritative),
    )
    .add_systems(
        FixedUpdate,
        fly.after(crate::ship::apply_player_input)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw.after(super::sync_ultimate_fx));
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

/// Burn the crew and bring the nose round.
fn stoke(
    state: Res<UltimateState>,
    mut ships: Query<(Entity, &Ship, &Position, &mut Rotation, &LinearVelocity)>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Druuge || state.phase != UltimatePhase::DruugeCharging {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    if state.phase_ticks == 0 {
        if let Ok(mut c) = crews.get_mut(p1) {
            c.current = (c.current - CREW_BURNT).max(1.min(c.current));
        }
    }
    let Ok((_, me, pos, rot, _)) = ships.get(p1) else { return };
    let (slot, at, fwd) = (me.player_slot, pos.0, Vec2::new(-rot.sin, rot.cos));
    let aim = ships
        .iter()
        .filter(|(e, s, ..)| *e != p1 && hostile(s.player_slot, slot))
        .map(|(_, s, p, _, v)| {
            let d = crate::physics::min_image(p.0 - at);
            (d.length_squared(), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), d + v.0 * (d.length() / SPEED))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    if let Some((.., d)) = aim {
        let turn = fwd.angle_to(d).clamp(-SWING * DT, SWING * DT);
        if let Ok((_, _, _, mut rot, _)) = ships.get_mut(p1) {
            *rot = Rotation::radians(fwd.to_angle() + turn - std::f32::consts::FRAC_PI_2);
        }
    }
}

#[allow(clippy::type_complexity)]
fn fly(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    mut ships: Query<(Entity, &Ship, &Position, &Rotation, &mut LinearVelocity)>,
    shots: Query<(Entity, &Position, &Projectile), Without<Ship>>,
    rocks: Query<(Entity, &Position, &Asteroid), Without<Ship>>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Druuge || state.phase != UltimatePhase::DruugeBarrage {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, pos, rot, mut vel)) = ships.get_mut(p1) else { return };
    let slot = me.player_slot;
    if state.phase_ticks == 0 {
        let fwd = Vec2::new(-rot.sin, rot.cos);
        state.drg_pos = wrap_pos(pos.0 + fwd * MUZZLE);
        state.drg_vel = fwd * SPEED;
        state.drg_hit = 0;
        state.drg_smashed = 0;
        vel.0 = -fwd * RECOIL;
    }
    state.drg_pos = wrap_pos(state.drg_pos + state.drg_vel * DT);
    let (at, dir) = (state.drg_pos, state.drg_vel.normalize_or(Vec2::Y));
    for (e, p, shot) in &shots {
        let own = shot.owner == p1 || ships.get(shot.owner).is_ok_and(|(_, o, ..)| !hostile(o.player_slot, slot));
        if !own && crate::physics::min_image(p.0 - at).length() < SHELL_R + 14.0 {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
        }
    }
    for (e, p, rock) in &rocks {
        if crate::physics::min_image(p.0 - at).length() < SHELL_R + rock.radius {
            state.drg_smashed += 1;
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
        }
    }
    for (e, s, p, _, mut v) in &mut ships {
        if e == p1 || !hostile(s.player_slot, slot) {
            continue;
        }
        let d = crate::physics::min_image(p.0 - at);
        let side = dir.perp() * if dir.perp_dot(d) >= 0.0 { 1.0 } else { -1.0 };
        let bit = 1u32 << (s.player_slot as u32 % 32);
        if d.length() < SHELL_R + HULL_R {
            if state.drg_hit & bit == 0 {
                state.drg_hit |= bit;
                state.drg_smashed += 1;
                v.0 = dir * 420.0 + side * 260.0;
                let dmg = (DAMAGE as f32 * shields.get(e).map_or(1.0, |s| s.damage_factor)).round() as i32;
                if let Ok(mut c) = crews.get_mut(e) {
                    c.current = (c.current - dmg.max(0)).max(0);
                }
            }
        } else if d.length() < WAKE_R {
            v.0 += side * WAKE * (1.0 - d.length() / WAKE_R) * DT;
        }
    }
}

const FURNACE: Look = Look {
    core: Vec3::new(1.0, 0.93, 0.72),
    mid: Vec3::new(1.0, 0.45, 0.08),
    edge: Vec3::new(0.85, 0.1, 0.03),
};

#[derive(Default)]
struct Fx {
    pool: Pool,
    cues: Cues,
    smashed: u32,
    emit: f32,
    n: u32,
}

fn draw(mut stage: Stage, mut fx: Local<Fx>, assets: Res<AssetServer>, ships: Query<(&Position, &Rotation), With<Ship>>) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let on = matches!(phase, UltimatePhase::DruugeCharging | UltimatePhase::DruugeBarrage | UltimatePhase::DruugeCollapse);
    let me = stage.state.player_entity.filter(|_| on).and_then(|e| ships.get(e).ok()).map(|(p, r)| (p.0, *r));
    let (Some(key), Some((pos, rot))) = (stage.state.key(), me) else {
        stage.sweep(&mut fx.pool);
        return;
    };
    let (t, now, dt) = (stage.t(), stage.now(), stage.dt());
    let fwd = Vec2::new(-rot.sin, rot.cos);
    let ship = stage.place(pos);
    let nose = ship + fwd * MUZZLE;
    let mut sound = |stage: &mut Stage, path: &'static str| {
        stage.commands.spawn((AudioPlayer::<AudioSource>(assets.load(path)), PlaybackSettings::DESPAWN));
    };
    if phase == UltimatePhase::DruugeCharging {
        if fx.cues.first(key, 1) {
            sound(&mut stage, "ultimate/hyper_surge.wav");
        }
        let k = (t / DRUUGE_CHARGE_S).clamp(0.0, 1.0);
        stage.quad(&mut fx.pool, 0, &FURNACE, Quad { rot: now * 2.0, ..Quad::round(nose, 0.55, 40.0 + 240.0 * k * k, FLARE, 0.4 + 1.6 * k) });
        // The furnace glows through the hull.
        stage.quad(&mut fx.pool, 1, &FURNACE, Quad::round(ship - fwd * 10.0, 0.53, 110.0, FLARE, (0.35 + 0.2 * (now * 29.0).sin()) * (0.4 + k)));
        stage.warp.lens(Kind::Lens, nose, 90.0 + 170.0 * k, -30.0 * k, 0.0);
        stage.warp.grade(Vec3::new(1.25, 0.62, 0.35), 0.45 * k, 0.6 * k);
        stage.shake(0.45 * k * k);
        // Everything that glows is sucked into the muzzle.
        fx.emit += dt * 170.0;
        while fx.emit >= 1.0 {
            fx.emit -= 1.0;
            fx.n = fx.n.wrapping_add(1);
            let r = |k: u32| hypers::h01(fx.n, k);
            let dir = Vec2::from_angle(r(1) * std::f32::consts::TAU);
            let (far, life) = (90.0 + 200.0 * r(2), 0.28 + 0.2 * r(3));
            stage.ember(nose + dir * far, (-dir * far + dir.perp() * far * 0.35) / life, Ember {
                life,
                size0: 4.0 + 6.0 * r(4),
                size1: 2.0,
                col0: rgba(FURNACE.edge, 0.2),
                col1: rgba(FURNACE.core * 1.6, 1.0),
                damp: 0.0,
                stretch: 0.02,
                z: 0.54,
                ..default()
            });
        }
        fx.smashed = 0;
        stage.sweep(&mut fx.pool);
        return;
    }
    let shot = stage.state.drg_vel.normalize_or(fwd);
    let ball = stage.place(stage.state.drg_pos + stage.state.drg_vel * stage.frac());
    if phase == UltimatePhase::DruugeBarrage {
        if fx.cues.first(key, 2) {
            sound(&mut stage, "ultimate/kzedr_cannon.wav");
            sound(&mut stage, "ships/druma/sounds/wave_a01.wav");
            stage.warp.shock(nose, 560.0, 0.7, 44.0);
            stage.warp.flash(0.5);
            stage.burst(nose, 130, 820.0, &FURNACE, 21);
            stage.light(nose, FURNACE.core, 900.0, 3.6, 0.35);
            stage.shake(1.0);
        }
        let end = ((DRUUGE_SPIN_S - t) / 0.3).clamp(0.0, 1.0);
        let muzzle = (1.0 - t / 0.45).max(0.0);
        if muzzle > 0.0 {
            stage.quad(&mut fx.pool, 0, &FURNACE, Quad::round(nose, 0.55, 300.0 * muzzle + 60.0, FLARE, 2.0 * muzzle));
        }
        // The shell: a white-hot heart in a halo, a long flaming tail, and
        // space itself bent round it.
        let throb = 1.0 + 0.08 * (now * 43.0).sin();
        let tail = (560.0_f32).min(60.0 + SPEED * t);
        stage.quad(&mut fx.pool, 2, &FURNACE, Quad {
            ..Quad::between(ball + shot * SHELL_R * 1.4, ball - shot * tail, 0.58, SHELL_R * 3.4, COMET, 1.25 * end)
        });
        stage.quad(&mut fx.pool, 3, &FURNACE, Quad { rot: now * 5.0, ..Quad::round(ball, 0.6, SHELL_R * 5.4 * throb, FLARE, 1.7 * end) });
        stage.warp.lens(Kind::Lens, ball, 260.0, 28.0 * end, 0.0);
        stage.warp.lens(Kind::Swirl, ball, 230.0, 0.9 * end, 0.0);
        for i in 1..4 {
            stage.warp.lens(Kind::Haze, ball - shot * 130.0 * i as f32, 110.0, 3.4 * end, 0.0);
        }
        stage.light(ball, FURNACE.mid, 420.0, 1.1 * end, 0.05);
        stage.warp.grade(Vec3::new(1.2, 0.75, 0.5), 0.25 * end, 0.35 * end);
        stage.shake(0.35 * end);
        if stage.state.drg_smashed > fx.smashed {
            stage.warp.shock(ball, 480.0, 0.6, 40.0);
            stage.burst(ball, 120, 760.0, &FURNACE, 40 + fx.smashed);
            stage.light(ball, FURNACE.core, 700.0, 3.2, 0.3);
            stage.shake(0.95);
            sound(&mut stage, "ultimate/shosc_shatter.wav");
        }
        fx.smashed = stage.state.drg_smashed;
        fx.emit += dt * 150.0 * end;
        while fx.emit >= 1.0 {
            fx.emit -= 1.0;
            fx.n = fx.n.wrapping_add(1);
            let r = |k: u32| hypers::h01(fx.n, k);
            let side = shot.perp() * (r(1) - 0.5) * 2.0;
            let big = r(2) < 0.4;
            let c = FURNACE.mid.lerp(FURNACE.core, 0.5 * r(3));
            stage.ember(ball + side * SHELL_R * 0.8 - shot * 90.0 * r(4), shot * SPEED * 0.12 * r(5) + side * (50.0 + 190.0 * r(6)), Ember {
                life: 0.4 + 0.8 * r(7),
                size0: if big { 34.0 + 22.0 * r(8) } else { 6.0 + 7.0 * r(8) },
                size1: 2.0,
                col0: rgba(c * if big { 0.5 } else { 1.4 }, if big { 0.5 } else { 1.0 }),
                col1: rgba(FURNACE.edge * 0.6, 0.0),
                damp: 1.5,
                stretch: if big { 0.0 } else { 0.014 },
                z: 0.45,
                ..default()
            });
        }
    }
    stage.sweep(&mut fx.pool);
}
