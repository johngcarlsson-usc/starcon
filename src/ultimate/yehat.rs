//! Yehat hyper combo: Royal Star.
//!
//!   summon  0.8 s  paused: a burning point draws a five-pointed star round
//!                  the Terminator in one stroke, and a shield rim closes.
//!   shield  4.0 s  time runs and the pilot flies on. Enemy shots that touch
//!                  the star are swallowed and charge it.
//!   volley  0.6 s  the star lets go: 5 homing bolts, plus one for every point
//!                  of damage it swallowed (up to 18 in all), 2 damage each.
//!
//! Counterplay: hold fire while the star is up, then out-turn the bolts
//! (they turn slowly and burn out after 3 s) or shoot them down.
//!
//! Sim: `tick`. Everything else is drawing.
use super::stage::*;
use super::warp::Kind;
use super::*;
use crate::ship::{hostile, Projectile, SC2_VEL_SCALE};

pub(super) const SUMMON_S: f32 = 0.8;
pub(super) const SHIELD_S: f32 = 4.0;
pub(super) const VOLLEY_S: f32 = 0.6;
/// Shots within this distance of the ship are swallowed.
const RADIUS: f32 = 205.0;
const BASE_BOLTS: i32 = 5;
const MAX_BOLTS: i32 = 18;
const BOLT_DAMAGE: i32 = 2;
/// The shield rim sits at 0.80 of the drawn star's half-size.
const QUAD: f32 = RADIUS * 2.0 / 0.80;

fn bolts(absorbed: i32) -> i32 {
    (BASE_BOLTS + absorbed.max(0)).min(MAX_BOLTS)
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick.after(crate::ship::apply_player_input)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw.after(super::sync_ultimate_fx));
}

fn tick(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(&Ship, &Position)>,
    shots: Query<(Entity, &Position, &Projectile), Without<Ship>>,
) {
    if state.variant != UltimateVariant::Yehat {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((me, pos)) = ships.get(p1) else { return };
    let (slot, at) = (me.player_slot, pos.0);
    match state.phase {
        UltimatePhase::YehatBattle => {
            if state.phase_ticks == 0 {
                state.yeh_absorbed = 0;
            }
            for (e, p, shot) in &shots {
                let friendly = shot.owner == p1 || ships.get(shot.owner).is_ok_and(|(o, _)| !hostile(o.player_slot, slot));
                if friendly || crate::physics::min_image(p.0 - at).length() > RADIUS {
                    continue;
                }
                state.yeh_absorbed += shot.damage.max(1);
                if let Ok(mut ec) = commands.get_entity(e) {
                    ec.sim_despawn();
                }
            }
        }
        UltimatePhase::YehatVolley if state.phase_ticks == 0 => {
            let n = bolts(state.yeh_absorbed);
            let speed = 72.0 * SC2_VEL_SCALE;
            for i in 0..n {
                // From the star's points, fanning out before they home in.
                let a = std::f32::consts::FRAC_PI_2 + (i % 5) as f32 * std::f32::consts::TAU / 5.0;
                let layer = (i / 5) as f32;
                let fan = if layer == 0.0 { 0.0 } else { (layer * 0.5).ceil() * 0.42 * if i / 5 % 2 == 0 { 1.0 } else { -1.0 } };
                let dir = Vec2::from_angle(a + fan);
                let from = at + Vec2::from_angle(a) * RADIUS * 0.9;
                commands.spawn((
                    Projectile { owner: p1, damage: BOLT_DAMAGE, lifetime: 3.0 },
                    crate::ship::Homing { target: None, turn_rate: crate::ship::sc2_turning(2.8) },
                    HyperTail { look: 0, len: 120.0, width: 17.0 },
                    Sprite {
                        image: assets.load("ships/yehte/sprites/shot_a01.png"),
                        color: Color::srgb(1.0, 0.9, 0.6),
                        custom_size: Some(Vec2::splat(10.0)),
                        ..default()
                    },
                    Transform::from_translation(from.extend(0.5)),
                    RigidBody::Dynamic,
                    Collider::circle(7.0),
                    Sensor,
                    Mass(0.5),
                    Position(from),
                    Rotation::radians(dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2),
                    LinearVelocity(dir * speed),
                    AngularVelocity::ZERO,
                    CollisionEventsEnabled,
                ));
            }
        }
        _ => {}
    }
}

#[derive(Default)]
struct Fx {
    pool: Pool,
    cues: Cues,
    seen: i32,
    bump: f32,
}

fn draw(mut stage: Stage, mut fx: Local<Fx>, ships: Query<&Position, With<Ship>>) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let on = matches!(phase, UltimatePhase::YehatSummoning | UltimatePhase::YehatBattle | UltimatePhase::YehatVolley);
    let at = stage.state.player_entity.and_then(|e| ships.get(e).ok()).map(|p| p.0);
    if let (true, Some(key), Some(at)) = (on, stage.state.key(), at) {
        let at = stage.place(at);
        let t = stage.t();
        let absorbed = stage.state.yeh_absorbed;
        fx.bump = (fx.bump - stage.dt() * 3.0).max(0.0);
        let charge = (absorbed as f32 / (MAX_BOLTS - BASE_BOLTS) as f32).clamp(0.0, 1.0);
        match phase {
            UltimatePhase::YehatSummoning => {
                fx.seen = 0;
                let k = (t / SUMMON_S).clamp(0.0, 1.0);
                stage.quad(&mut fx.pool, 0, &ROYAL, Quad { p: Vec2::new(k, 0.0), ..Quad::round(at, 0.2, QUAD, STAR, 1.3) });
                stage.warp.lens(Kind::Swirl, at, 330.0, 0.5 * k * (1.0 - k) * 4.0, 0.0);
                stage.warp.grade(Vec3::new(0.5, 0.65, 1.35), 0.5 * k, 0.5 * k);
                stage.light(at, ROYAL.mid, 380.0, 1.0 + k, 0.05);
            }
            UltimatePhase::YehatBattle => {
                if fx.cues.first(key, 1) {
                    stage.warp.shock(at, 620.0, 0.7, 34.0);
                    stage.burst(at, 90, 620.0, &ROYAL, 1);
                    stage.shake(0.35);
                }
                if absorbed > fx.seen {
                    fx.bump = 1.0;
                    stage.warp.shock(at, 300.0, 0.35, 12.0);
                    stage.burst(at, 14, 420.0, &ROYAL, absorbed as u32);
                    stage.light(at, ROYAL.core, 420.0, 1.8, 0.12);
                }
                fx.seen = absorbed;
                let swell = 1.0 + 0.05 * fx.bump;
                let glow = 1.0 + 0.5 * charge + 0.8 * fx.bump;
                stage.quad(&mut fx.pool, 0, &ROYAL, Quad { p: Vec2::new(1.0, charge), ..Quad::round(at, 0.2, QUAD * swell, STAR, glow) });
                // The dome bends the stars behind it.
                stage.warp.lens(Kind::Lens, at, RADIUS * 1.06, 13.0 + 10.0 * fx.bump, 0.0);
                stage.warp.lens(Kind::Shock, at, RADIUS, 4.0 + 5.0 * charge, 16.0);
                let calm = 1.0 - (t / 0.8).min(1.0);
                stage.warp.grade(Vec3::new(0.6, 0.75, 1.3), 0.14 + 0.36 * calm, 0.3);
            }
            _ => {
                if fx.cues.first(key, 2) {
                    stage.warp.shock(at, 1300.0, 0.9, 60.0);
                    stage.warp.shock(at, 700.0, 0.6, 30.0);
                    stage.burst(at, 160, 1200.0, &ROYAL, 2);
                    stage.light(at, ROYAL.core, 1000.0, 3.0, 0.3);
                    stage.shake(0.75);
                }
                let k = (t / VOLLEY_S).clamp(0.0, 1.0);
                let fade = (1.0 - k).powi(2);
                stage.quad(&mut fx.pool, 0, &ROYAL, Quad { p: Vec2::new(1.0, 1.0), ..Quad::round(at, 0.2, QUAD * (1.0 + 1.1 * k.sqrt()), STAR, 2.4 * fade) });
                stage.quad(&mut fx.pool, 1, &ROYAL, Quad::round(at, 0.6, 260.0 + 500.0 * k, FLARE, 1.8 * fade * fade));
                stage.warp.grade(Vec3::new(1.2, 0.95, 0.6), 0.4 * fade, 0.3 * fade);
                stage.warp.flash(0.22 * fade * fade);
                stage.warp.split(9.0 * fade);
            }
        }
    }
    stage.sweep(&mut fx.pool);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn holding_fire_keeps_the_volley_small() {
        assert_eq!(bolts(0), BASE_BOLTS);
        assert_eq!(bolts(4), BASE_BOLTS + 4);
        assert_eq!(bolts(500), MAX_BOLTS);
    }
}
