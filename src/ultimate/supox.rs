//! Supox hyper combo: Strangler Bloom.
//!
//!   bloom    0.5 s  a huge flower of light opens round the Blade.
//!   strangle 4.0 s  six thorned vines whip out of its petals and hunt the
//!                   nearest enemy, up to 640 away. One that reaches it holds
//!                   on: it drags the ship toward the flower and drinks a
//!                   crew every 0.625 s (22 at most in all). The pilot flies on.
//!   wither   0.5 s  the vines whip back and the flower blows away.
//!
//! Counterplay: outrun them (they are slower than a fast ship in a straight
//! line and snap beyond their reach), or shoot them: any enemy shot that
//! meets a vine cuts it for good.
//!
//! Sim: `tick`; the vines are plain state (`UltimateState::sup_vines`).
//! Everything else is drawing.
use super::stage::*;
use super::warp::Kind;
use super::*;
use crate::fxlab::Ember;
use crate::ship::{hostile, Projectile};

pub(super) const SUP_BLOOM_S: f32 = 0.5;
pub(super) const SUP_VOLLEY_S: f32 = 4.0;
pub(super) const SUP_COLLAPSE_S: f32 = 0.5;
pub const VINES: usize = 6;
const REACH: f32 = 640.0;
const SPEED: f32 = 480.0;
const TURN: f32 = 4.5;
const GRAB_R: f32 = 34.0;
const CUT_R: f32 = 24.0;
/// A held vine drinks a crew this often; all together at most this many.
const DRINK_TICKS: u32 = 40;
const DRINK_MAX: i32 = 22;
/// Per vine: how much of its speed the enemy loses a second, and the pull.
const DRAG: f32 = 0.28;
const PULL: f32 = 45.0;
/// Vines sprout one after another.
const SPROUT_TICKS: u32 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Grip {
    #[default]
    Seeking,
    Holding(Entity),
    Cut,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Vine {
    /// Where the tip is from the Blade, and which way it grows.
    pub tip: Vec2,
    pub dir: f32,
    pub grip: Grip,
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

/// How far `p` is from the straight line 0..`tip`.
fn off_line(p: Vec2, tip: Vec2) -> f32 {
    let k = (p.dot(tip) / tip.length_squared().max(1.0)).clamp(0.0, 1.0);
    p.distance(tip * k)
}

fn tick(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    mut ships: Query<(Entity, &Ship, &Position, &Rotation, &mut LinearVelocity)>,
    shots: Query<(Entity, &Position, &Projectile), Without<Ship>>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Supox || state.phase != UltimatePhase::SupVolley {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, pos, rot, _)) = ships.get(p1) else { return };
    let (slot, at) = (me.player_slot, pos.0);
    let now = state.phase_ticks;
    if now == 0 {
        let h = rot.sin.atan2(rot.cos);
        state.sup_drunk = 0;
        for (k, v) in state.sup_vines.iter_mut().enumerate() {
            let dir = h + (k as f32 + 0.5) * std::f32::consts::TAU / VINES as f32;
            *v = Vine { tip: Vec2::from_angle(dir) * 40.0, dir, grip: Grip::Seeking };
        }
    }
    let prey = nearest_enemy(ships.iter().map(|(_, s, p, ..)| (s, p, false)), slot, at);
    for k in 0..VINES {
        let mut v = state.sup_vines[k];
        if now < k as u32 * SPROUT_TICKS {
            continue;
        }
        if let Grip::Holding(e) = v.grip {
            match ships.get(e) {
                Ok((_, _, p, ..)) if crate::physics::min_image(p.0 - at).length() < REACH + 110.0 => {
                    v.tip = crate::physics::min_image(p.0 - at);
                    v.dir = v.tip.to_angle();
                }
                Ok(_) => v.grip = Grip::Cut,
                Err(_) => v.grip = Grip::Seeking,
            }
        }
        if v.grip == Grip::Seeking {
            if let Some(d) = prey {
                let way = d - v.tip;
                v.dir += Vec2::from_angle(v.dir).angle_to(way).clamp(-TURN * DT, TURN * DT);
            }
            v.tip = (v.tip + Vec2::from_angle(v.dir) * SPEED * DT).clamp_length_max(REACH);
            // The enemy whose hull it touches (ties by slot).
            let caught = ships
                .iter()
                .filter(|(e, s, p, ..)| {
                    *e != p1 && hostile(s.player_slot, slot) && crate::physics::min_image(p.0 - at).distance(v.tip) < GRAB_R
                })
                .min_by_key(|(_, s, p, ..)| (s.player_slot, crate::rng::ship_key(s.player_slot, p.0)));
            if let Some((e, ..)) = caught {
                v.grip = Grip::Holding(e);
            }
        }
        state.sup_vines[k] = v;
    }
    // Enemy shots cut what they meet, one vine a shot.
    let mut blades: Vec<(u64, Entity, Vec2)> = shots
        .iter()
        .filter(|(_, _, shot)| shot.owner != p1 && ships.get(shot.owner).is_ok_and(|(_, o, ..)| hostile(o.player_slot, slot)))
        .map(|(e, p, _)| (crate::rng::pos_key(p.0), e, crate::physics::min_image(p.0 - at)))
        .filter(|(_, _, d)| d.length() > 60.0 && d.length() < REACH + 60.0)
        .collect();
    blades.sort_by_key(|b| b.0);
    for (_, e, d) in blades {
        // Not at the muzzle: a held ship has to aim at the vines.
        let hit = state.sup_vines.iter().position(|v| {
            v.grip != Grip::Cut && v.tip.length() > 60.0 && d.distance(v.tip) > 45.0 && off_line(d, v.tip) < CUT_R
        });
        if let Some(k) = hit {
            state.sup_vines[k].grip = Grip::Cut;
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
        }
    }
    for k in 0..VINES {
        let Grip::Holding(e) = state.sup_vines[k].grip else { continue };
        if let Ok((.., mut vel)) = ships.get_mut(e) {
            let home = -state.sup_vines[k].tip.normalize_or_zero();
            vel.0 = vel.0 * (1.0 - DRAG * DT) + home * PULL * DT;
        }
        if (now + k as u32 * 7) % DRINK_TICKS == 0 && state.sup_drunk < DRINK_MAX {
            state.sup_drunk += 1;
            let dmg = shields.get(e).map_or(1.0, |s| s.damage_factor).round() as i32;
            if let Ok(mut c) = crews.get_mut(e) {
                c.current = (c.current - dmg.max(0)).max(0);
            }
        }
    }
}

const FLOWER: Look = Look {
    core: Vec3::new(1.0, 0.9, 0.5),
    mid: Vec3::new(1.0, 0.26, 0.62),
    edge: Vec3::new(0.55, 0.16, 0.95),
};
const LEAF: Look = Look {
    core: Vec3::new(0.85, 1.0, 0.6),
    mid: Vec3::new(1.0, 0.4, 0.65),
    edge: Vec3::new(0.12, 0.8, 0.28),
};

#[derive(Default)]
struct Fx {
    pool: Pool,
    cues: Cues,
    /// How each vine was last seen, for its snap and its grab.
    was: [Grip; VINES],
    emit: f32,
    n: u32,
}

fn draw(mut stage: Stage, mut fx: Local<Fx>, assets: Res<AssetServer>, ships: Query<&Position, With<Ship>>) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let on = matches!(phase, UltimatePhase::SupBloom | UltimatePhase::SupVolley | UltimatePhase::SupCollapse);
    let pos = stage.state.player_entity.filter(|_| on).and_then(|e| ships.get(e).ok()).map(|p| p.0);
    let (Some(key), Some(pos)) = (stage.state.key(), pos) else {
        fx.was = Default::default();
        stage.sweep(&mut fx.pool);
        return;
    };
    let at = stage.place(pos);
    let (t, now, dt) = (stage.t(), stage.now(), stage.dt());
    let (open, there) = match phase {
        UltimatePhase::SupBloom => {
            let k = (t / SUP_BLOOM_S).clamp(0.0, 1.0);
            (1.0 - (1.0 - k).powi(3), 1.0)
        }
        UltimatePhase::SupVolley => (1.0, 1.0),
        _ => {
            let k = (t / SUP_COLLAPSE_S).clamp(0.0, 1.0);
            (1.0 + 0.5 * k, 1.0 - k)
        }
    };
    if fx.cues.first(key, 1) {
        stage.warp.shock(at, 380.0, 0.7, 24.0);
        stage.burst(at, 60, 380.0, &FLOWER, 11);
        stage.light(at, FLOWER.mid, 460.0, 2.0, 0.3);
    }
    if phase == UltimatePhase::SupCollapse && fx.cues.first(key, 2) {
        stage.warp.shock(at, 420.0, 0.6, 22.0);
        stage.burst(at, 120, 520.0, &FLOWER, 12);
    }
    let size = 400.0 * open * (1.0 + 0.025 * (now * 5.0).sin());
    stage.quad(&mut fx.pool, 0, &FLOWER, Quad {
        rot: now * 0.22,
        p: Vec2::new(open.min(1.0), there),
        ..Quad::round(at, 0.12, size, BLOOM, 0.85 * there)
    });
    stage.warp.grade(Vec3::new(1.0, 0.72, 1.05), 0.22 * there * open.min(1.0), 0.3 * there);
    if phase != UltimatePhase::SupBloom {
        let vines = stage.state.sup_vines;
        let ticks = stage.state.phase_ticks;
        let mut held: Vec<(Entity, u32)> = Vec::new();
        // A wet gulp for every third crew it drinks.
        let gulps = stage.state.sup_drunk.max(0) as u32 / 3;
        if gulps > 0 && fx.cues.first(key, 40 + gulps) {
            stage.commands.spawn((AudioPlayer::<AudioSource>(assets.load("ultimate/supbl_drink.wav")), PlaybackSettings::DESPAWN));
        }
        for (k, v) in vines.iter().enumerate() {
            let tip = v.tip * there;
            let sprouted = phase == UltimatePhase::SupCollapse || ticks >= k as u32 * SPROUT_TICKS;
            if v.grip != fx.was[k] {
                match v.grip {
                    Grip::Cut => {
                        for i in 0..7 {
                            stage.burst(at + v.tip * (0.2 + 0.12 * i as f32), 7, 260.0, &LEAF, (k * 9 + i) as u32);
                        }
                    }
                    Grip::Holding(_) => {
                        stage.warp.shock(at + v.tip, 150.0, 0.35, 16.0);
                        stage.burst(at + v.tip, 18, 260.0, &FLOWER, k as u32 + 60);
                        stage.shake(0.3);
                        if fx.cues.first(key, 10 + k as u32) {
                            stage.commands.spawn((AudioPlayer::<AudioSource>(assets.load("ultimate/supbl_stab.wav")), PlaybackSettings::DESPAWN));
                        }
                    }
                    Grip::Seeking => {}
                }
                fx.was[k] = v.grip;
            }
            if v.grip == Grip::Cut || !sprouted || tip.length() < 20.0 {
                continue;
            }
            let holding = matches!(v.grip, Grip::Holding(_));
            if let Grip::Holding(e) = v.grip {
                match held.iter_mut().find(|h| h.0 == e) {
                    Some(h) => h.1 += 1,
                    None => held.push((e, 1)),
                }
            }
            stage.quad(&mut fx.pool, 1 + k as u32, &LEAF, Quad {
                seed: k as f32 * 2.7 + 1.0,
                p: Vec2::new(holding as u8 as f32, 0.0),
                ..Quad::between(at, at + tip, 0.47 + k as f32 * 0.002, 130.0, VINE, 1.0)
            });
        }
        // Flowers open on whoever they hold.
        for (e, n) in held {
            let Ok(p) = ships.get(e) else { continue };
            let k = n as f32 / VINES as f32;
            let on = stage.place(p.0);
            stage.quad(&mut fx.pool, 50 + e.index_u32(), &FLOWER, Quad {
                rot: -now * 0.7,
                seed: 4.0,
                p: Vec2::new(1.0, there),
                ..Quad::round(on, 0.56, 60.0 + 90.0 * k, BLOOM, (0.45 + 0.35 * k) * there)
            });
            stage.warp.lens(Kind::Haze, on, 90.0, 1.6 * k, 0.0);
        }
    }
    // Petals and pollen drifting off.
    fx.emit += dt * 46.0 * there;
    while fx.emit >= 1.0 {
        fx.emit -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let r = |k: u32| hypers::h01(fx.n, k);
        let dir = Vec2::from_angle(r(1) * std::f32::consts::TAU);
        let c = if r(2) < 0.4 { FLOWER.core } else { FLOWER.mid } * (0.7 + 0.6 * r(3));
        stage.ember(at + dir * size * 0.42 * r(4), dir * (30.0 + 70.0 * r(5)) + dir.perp() * 40.0, Ember {
            life: 0.7 + 0.9 * r(6),
            size0: 5.0 + 8.0 * r(7),
            size1: 2.0,
            col0: rgba(c, 0.9),
            col1: rgba(FLOWER.edge, 0.0),
            damp: 0.7,
            stretch: 0.01,
            z: 0.13,
            ..default()
        });
    }
    stage.sweep(&mut fx.pool);
}
