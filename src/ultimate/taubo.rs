//! Tau Bomber hyper combo: Requiem.
//!
//! The stars dim and the music hushes (a 0.8 s frozen beat after the
//! cinematic zoom). Then, time running, snow falls for 3 s: 78 real
//! proximity bombs (and a few hundred cosmetic flakes) drift slowly down
//! across a ~1400-wide field round the enemy, about half of them
//! clustered on it. Each bomb glows faintly at first and brightens
//! steadily as its detonation nears: that is the tell. Then the field
//! blooms: the bombs go off in rings spreading outward from the Bomber,
//! a chain of white chrysanthemums. Each blast deals 2 (3 point-blank)
//! and a modest kick to enemies within 110; a ship that sits still takes
//! about 10–16 in all. Counterplay: the enemy keeps full control, the
//! bombs fall slowly and telegraph, and any enemy shot or laser touching
//! a bomb pops it early in a harmless dull puff (its neighbours keep
//! their own schedule). Bombs never hurt the Bomber or its side.
//!
//! Sim (rolled back): bombs are `RequiemBomb` entities carrying their own
//! drift and countdowns (counted in gameplay ticks, so a freeze holds
//! them too), made shootable by `twl::TwlHittable`. The field centre is
//! `UltimateState::tau_center`. Render: a dark sky overlay, falling
//! flakes, a halo per bomb that warms and brightens, petal bursts
//! (`hyper_beam.wgsl` style 8), radial streak embers and blast lights.

use std::collections::{HashMap, HashSet};

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::{beam_uniform, h01, BeamSpec, HyperBeamMaterial, HyperBeamQuad, HyperBeamUniform, KZER};
use super::{render_phase_t, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::{spawn_ember, spawn_light_decay, Ember, FxKit};
use crate::rollback::SimDespawnExt;
use crate::ship::{Crew, Ship};

pub(super) const TAU_HUSH_S: f32 = 0.8;
pub(super) const TAU_SNOW_S: f32 = 3.0;
pub(super) const TAU_BLOOM_S: f32 = 3.2;
const BOMBS: u32 = 78;
/// Fraction of bombs clustered on the enemy rather than spread
/// over the whole field.
const CLUSTER_PCT: f32 = 0.48;
const FIELD: f32 = 1400.0;
const CLUSTER_R: f32 = 300.0;
const FALL_MIN: f32 = 38.0;
const FALL_MAX: f32 = 62.0;
const BLAST_R: f32 = 110.0;
const CORE_R: f32 = 45.0;
const KICK: f32 = 100.0;
/// Chain: one ring per this much distance from the Bomber ...
const RING_W: f32 = 130.0;
/// ... lit this many ticks apart.
const RING_TICKS: u32 = 11;
const MAX_RINGS: u32 = 15;
/// Guess at the chain delay used for the brightening before it is lit.
const FUSE_GUESS: u32 = 70;

/// One bomb of the requiem snowfall.
#[derive(Component, Debug, Clone)]
pub struct RequiemBomb {
    pub owner: Option<Entity>,
    pub slot: usize,
    pub vel: Vec2,
    pub sway: f32,
    pub age: u32,
    /// Gameplay ticks until the chain is lit.
    pub until_bloom: u32,
    /// Once lit: ticks until it blooms.
    pub fuse: Option<u32>,
    /// Ticks until detonation (estimated before the chain is lit): the
    /// render's brightening tell.
    pub left: u32,
}

/// Blasts and pops for the render (not rolled back; deduped there).
#[derive(Resource, Default)]
pub struct RequiemEvents(Vec<(Vec2, bool)>);

pub(super) fn build(app: &mut App) {
    app.init_resource::<RequiemEvents>()
        .init_resource::<RqFx>()
        .add_systems(
            FixedUpdate,
            tick_requiem
                .after(crate::twl::TwlSimSet)
                .run_if(crate::netcode::role_is_authoritative)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(
            PostUpdate,
            (draw_sky, draw_bombs, draw_blooms)
                .after(crate::starfield::apply_toroidal_render_offset)
                .before(bevy::transform::TransformSystems::Propagate)
                .run_if(in_state(crate::AppState::InMatch)),
        );
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<RequiemBomb>();
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

fn snow_ticks() -> u32 {
    super::secs_to_ticks(TAU_SNOW_S)
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn tick_requiem(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    rand: crate::rng::SimRand,
    mut events: ResMut<RequiemEvents>,
    mut ships: Query<(Entity, &Ship, &Position, &mut LinearVelocity)>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut Crew>,
    mut bombs: Query<(Entity, &mut RequiemBomb, &mut Position, Has<crate::twl::TwlDestroyed>), Without<Ship>>,
) {
    // ---- Snowfall: spawn the bombs. ----
    if state.variant == UltimateVariant::TauBomber && state.phase == UltimatePhase::TauSnow {
        if let Some(p1) = state.player_entity {
            if let Ok((_, me, mpos, _)) = ships.get(p1) {
                let (slot, at) = (me.player_slot, mpos.0);
                let nearest = |from: Vec2| {
                    ships
                        .iter()
                        .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
                        .map(|(_, s, p, _)| (crate::physics::min_image(p.0 - from), s.player_slot, crate::rng::ship_key(s.player_slot, p.0)))
                        .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
                        .map(|t| from + t.0)
                };
                let i = state.phase_ticks;
                if i == 0 {
                    state.tau_center = nearest(at).unwrap_or(at + Vec2::Y * 400.0);
                }
                let total = snow_ticks();
                let due = (i + 1) * BOMBS / total - i * BOMBS / total;
                let centre = state.tau_center;
                let enemy = nearest(centre).unwrap_or(centre);
                for k in 0..due {
                    let mut rng = rand.keyed(crate::rng::salt("taubo_requiem"), crate::rng::pos_key(centre) ^ ((i as u64) << 8) ^ k as u64);
                    let until = total - i;
                    let fall = FALL_MIN + rng.f32() * (FALL_MAX - FALL_MIN);
                    // Where it should be when the chain is lit, then
                    // lifted by its fall so it drifts down onto it.
                    let lift = Vec2::Y * fall * (until as f32 * DT + 0.6);
                    let goal = if rng.f32() < CLUSTER_PCT {
                        let a = rng.f32() * std::f32::consts::TAU;
                        enemy + Vec2::from_angle(a) * CLUSTER_R * rng.f32().sqrt()
                    } else {
                        centre + Vec2::new(rng.signed_unit(), rng.signed_unit()) * (FIELD * 0.5)
                    };
                    let from = wrap_pos(goal + lift);
                    commands.spawn((
                        RequiemBomb {
                            owner: Some(p1),
                            slot,
                            vel: Vec2::new(rng.signed_unit() * 8.0, -fall),
                            sway: rng.f32() * std::f32::consts::TAU,
                            age: 0,
                            until_bloom: until,
                            fuse: None,
                            left: until + FUSE_GUESS,
                        },
                        crate::twl::TwlHittable {
                            despawn: false,
                            blocks: true,
                            ..crate::twl::TwlHittable::shot(slot, 12.0, 1, 0)
                        },
                        Sprite {
                            image: assets.load("ships/taubo/sprites/shot_a0_0000_bmp.png"),
                            color: Color::srgba(1.0, 1.0, 1.0, 0.0),
                            custom_size: Some(Vec2::splat(16.0)),
                            ..default()
                        },
                        Transform::from_translation(from.extend(0.45)),
                        Position(from),
                    ));
                }
            }
        }
    }
    if events.0.len() > 512 {
        events.0.drain(..256);
    }
    if bombs.is_empty() {
        return;
    }
    // ---- Every bomb: drift, count down, pop or bloom. ----
    let mut order: Vec<(Entity, u64)> = bombs.iter().map(|(e, _, p, _)| (e, crate::rng::pos_key(p.0))).collect();
    order.sort_by_key(|o| (o.1, o.0.to_bits()));
    let mut lit: Vec<(Entity, Vec2, Option<Entity>)> = Vec::new();
    let mut blasts: Vec<(Vec2, usize)> = Vec::new();
    for (be, _) in &order {
        let Ok((_, mut b, mut p, shot)) = bombs.get_mut(*be) else { continue };
        if shot {
            events.0.push((p.0, false));
            commands.entity(*be).sim_despawn();
            continue;
        }
        b.age += 1;
        let sway = (b.sway + b.age as f32 * DT * 1.3).sin() * 14.0;
        p.0 = wrap_pos(p.0 + (b.vel + Vec2::X * sway) * DT);
        match b.fuse {
            None => {
                b.until_bloom = b.until_bloom.saturating_sub(1);
                b.left = b.until_bloom + FUSE_GUESS;
                if b.until_bloom == 0 {
                    lit.push((*be, p.0, b.owner));
                }
            }
            Some(f) => {
                let f = f.saturating_sub(1);
                b.fuse = Some(f);
                b.left = f;
                if f == 0 {
                    blasts.push((p.0, b.slot));
                    events.0.push((p.0, true));
                    commands.entity(*be).sim_despawn();
                }
            }
        }
    }
    // Light the chain: rings outward from the Bomber (or the first bomb).
    if !lit.is_empty() {
        let from = lit
            .iter()
            .find_map(|l| l.2.and_then(|o| ships.get(o).ok()).map(|s| s.2.0))
            .unwrap_or(lit[0].1);
        let dist: Vec<f32> = lit.iter().map(|l| crate::physics::min_image(l.1 - from).length()).collect();
        let dmin = dist.iter().copied().fold(f32::MAX, f32::min);
        for ((e, ..), d) in lit.iter().zip(dist) {
            let ring = (((d - dmin) / RING_W) as u32).min(MAX_RINGS);
            if let Ok((_, mut b, ..)) = bombs.get_mut(*e) {
                b.fuse = Some(3 + ring * RING_TICKS);
                b.left = 3 + ring * RING_TICKS;
            }
        }
    }
    if blasts.is_empty() {
        return;
    }
    let mut targets: Vec<(Entity, usize, u64, Vec2)> = ships.iter().map(|(e, s, p, _)| (e, s.player_slot, crate::rng::ship_key(s.player_slot, p.0), p.0)).collect();
    targets.sort_by_key(|t| (t.1, t.2));
    for (bp, slot) in blasts {
        for &(e, ts, _, tp) in &targets {
            if !crate::ship::hostile(ts, slot) {
                continue;
            }
            let d = crate::physics::min_image(tp - bp);
            let dist = d.length();
            if dist > BLAST_R {
                continue;
            }
            let base = if dist < CORE_R { 3.0 } else { 2.0 };
            let factor = shields.get(e).map(|s| s.damage_factor).unwrap_or(1.0);
            let dmg = ((base * factor).round() as i32).max(0);
            if let Ok(mut c) = crews.get_mut(e) {
                c.current = (c.current - dmg).max(0);
            }
            if let Ok((.., mut v)) = ships.get_mut(e) {
                v.0 += d.normalize_or(Vec2::Y) * KICK * (1.0 - 0.5 * dist / BLAST_R);
            }
        }
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Resource, Default)]
struct RqFx {
    key: Option<(Entity, u64)>,
    sky: Option<Entity>,
    halos: HashMap<Entity, (Entity, Handle<HyperBeamMaterial>)>,
    spin: Vec<Handle<Image>>,
    seen: HashSet<u64>,
    flakes: f32,
    n: u32,
    /// Light from recent blasts, lifting the dark a little.
    flash: f32,
}

#[derive(Component)]
struct RqPetal {
    age: f32,
    life: f32,
    size: f32,
    seed: f32,
    mat: Handle<HyperBeamMaterial>,
}

const BOMB_GLOW: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 1.0, 1.0),
    mid: Vec3::new(0.75, 0.85, 1.0),
    edge: Vec3::new(0.35, 0.45, 0.8),
    ..KZER
};

const PETAL: BeamSpec = BeamSpec {
    core: Vec3::new(1.0, 1.0, 1.0),
    mid: Vec3::new(1.0, 0.97, 0.9),
    edge: Vec3::new(1.0, 0.82, 0.48),
    ..KZER
};

/// Darkness of the sky (0 = normal, 1 = black) at `t` into the phase.
fn darkness(state: &UltimateState, t: f32) -> f32 {
    if state.variant != UltimateVariant::TauBomber {
        return 0.0;
    }
    match state.phase {
        UltimatePhase::DramaticZoomIn => 0.45 * (t / super::PHASE_ZOOM_IN_S).clamp(0.0, 1.0),
        UltimatePhase::DramaticZoomOut => 0.45 + 0.25 * (t / super::PHASE_ZOOM_OUT_S).clamp(0.0, 1.0),
        UltimatePhase::TauHush => 0.7 + 0.22 * (t / TAU_HUSH_S).clamp(0.0, 1.0),
        UltimatePhase::TauSnow => 0.92,
        UltimatePhase::TauBloom => 0.92 * ((TAU_BLOOM_S - t) / 0.7).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_sky(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut fx: ResMut<RqFx>,
    mut commands: Commands,
    kit: Option<Res<FxKit>>,
    mut hush: Option<ResMut<crate::audio::MusicHush>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<RqSky>)>,
    mut sky: Query<(&mut Transform, &mut Sprite), With<RqSky>>,
) {
    let t = render_phase_t(&state, &clock);
    let dark = darkness(&state, t);
    let key = state.key().filter(|_| state.variant == UltimateVariant::TauBomber);
    if key.is_some() && fx.key != key {
        fx.key = key;
        fx.seen.clear();
    }
    if key.is_none() {
        fx.key = None;
    }
    if let Some(h) = hush.as_mut() {
        if h.0 != (dark > 0.3) {
            h.0 = dark > 0.3;
        }
    }
    let dt = time.delta_secs();
    fx.flash = (fx.flash - dt * 2.5).max(0.0);
    let Ok(cam) = camera.single() else { return };
    let focus = cam.translation.truncate();
    if dark <= 0.001 {
        if let Some(e) = fx.sky.take() {
            commands.entity(e).try_despawn();
        }
    } else {
        let e = *fx.sky.get_or_insert_with(|| {
            commands
                .spawn((RqSky, Sprite { color: Color::NONE, custom_size: Some(Vec2::splat(80_000.0)), ..default() }, Transform::from_xyz(0.0, 0.0, -2.0)))
                .id()
        });
        if let Ok((mut xf, mut s)) = sky.get_mut(e) {
            xf.translation = focus.extend(-2.0);
            let a = dark * (1.0 - 0.35 * fx.flash.min(1.0));
            s.color = Color::srgba(0.0, 0.0, 0.015, a);
        }
    }
    // Cosmetic snow: hundreds of tiny lights drifting down over the field.
    let snowing = state.variant == UltimateVariant::TauBomber
        && (matches!(state.phase, UltimatePhase::TauHush | UltimatePhase::TauSnow)
            || (state.phase == UltimatePhase::TauBloom && t < 0.6));
    let Some(kit) = kit else { return };
    if !snowing {
        return;
    }
    let centre = if state.phase == UltimatePhase::TauHush { focus } else { super::render_pos(state.tau_center, Some(focus)) };
    let rate = if state.phase == UltimatePhase::TauHush { 90.0 } else { 140.0 };
    fx.flakes += dt * rate;
    while fx.flakes >= 1.0 {
        fx.flakes -= 1.0;
        fx.n = fx.n.wrapping_add(1);
        let n = fx.n;
        let far = h01(n, 1) < 0.6;
        let p = centre + Vec2::new(h01(n, 2) - 0.5, h01(n, 3) - 0.45) * (FIELD + 500.0);
        let fall = if far { 18.0 + 18.0 * h01(n, 4) } else { 35.0 + 30.0 * h01(n, 4) };
        let s = if far { 3.0 + 2.5 * h01(n, 5) } else { 5.0 + 4.0 * h01(n, 5) };
        let b = if far { 0.8 } else { 1.5 };
        let warm = h01(n, 6) * 0.15;
        spawn_ember(&mut commands, &kit, p, Vec2::new((h01(n, 7) - 0.5) * 16.0, -fall), Ember {
            life: 2.6 + 1.6 * h01(n, 8),
            size0: s,
            size1: s * 0.7,
            col0: LinearRgba::new(0.75 * b + warm, 0.85 * b, 1.0 * b, 0.9),
            col1: LinearRgba::new(0.5 * b, 0.6 * b, 0.9 * b, 0.0),
            fade_in: 0.35,
            damp: 0.0,
            z: if far { -1.5 } else { 0.3 },
            ..default()
        });
    }
}

#[derive(Component)]
struct RqSky;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_bombs(
    time: Res<Time<Real>>,
    mut fx: ResMut<RqFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    mut bombs: Query<(Entity, &RequiemBomb, &mut Sprite, &mut Transform), Without<HyperBeamQuad>>,
    mut quads: Query<(&mut Transform, &mut Visibility), (With<HyperBeamQuad>, Without<RequiemBomb>)>,
) {
    let now = time.elapsed_secs();
    let f = &mut *fx;
    // Drop halos of bombs that are gone.
    let live: HashSet<Entity> = bombs.iter().map(|b| b.0).collect();
    f.halos.retain(|b, (h, _)| {
        let keep = live.contains(b);
        if !keep {
            commands.entity(*h).try_despawn();
        }
        keep
    });
    if bombs.is_empty() {
        return;
    }
    if f.spin.is_empty() {
        f.spin = (0..16usize)
            .map(|s| {
                let tag = if s < 10 { s.to_string() } else { ((b'a' + (s - 10) as u8) as char).to_string() };
                assets.load(format!("ships/taubo/sprites/shot_a{tag}_0000_bmp.png"))
            })
            .collect();
    }
    for (e, b, mut s, mut xf) in &mut bombs {
        let g = b.age as f32 / (b.age + b.left).max(1) as f32;
        let seed = (e.to_bits() % 997) as f32;
        let fade_in = (b.age as f32 * DT / 0.5).min(1.0);
        let spin = ((now * (5.0 + seed % 4.0) + seed) as usize) % 16;
        s.image = f.spin[spin].clone();
        s.color = Color::srgba(0.6 + 0.4 * g, 0.65 + 0.35 * g, 0.8 + 0.2 * g, fade_in);
        xf.rotation = Quat::from_rotation_z(now * 0.7 + seed);
        let at = xf.translation.truncate();
        let (h, m) = f.halos.entry(e).or_insert_with(|| {
            let mat = mats.add(HyperBeamMaterial::new(HyperBeamUniform::default()));
            let he = commands
                .spawn((HyperBeamQuad, Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_translation(at.extend(0.46)), Visibility::Hidden))
                .id();
            (he, mat)
        });
        let near = b.left < 16;
        let flick = if near { 1.0 + 0.7 * (now * 55.0 + seed).sin().abs() } else { 1.0 + 0.12 * (now * 7.0 + seed).sin() };
        if let Ok((mut hx, mut vis)) = quads.get_mut(*h) {
            *vis = Visibility::Visible;
            let size = (24.0 + 58.0 * g * g) * if near { 1.25 } else { 1.0 };
            hx.translation = at.extend(0.46);
            hx.rotation = Quat::from_rotation_z(now * 1.3 + seed);
            hx.scale = Vec3::new(size, size, 1.0);
        }
        if let Some(mat) = mats.get_mut(&*m) {
            // Cold and faint at first, warm white-gold as it nears.
            let spec = BeamSpec {
                mid: BOMB_GLOW.mid.lerp(PETAL.edge, g),
                edge: BOMB_GLOW.edge.lerp(Vec3::new(0.9, 0.6, 0.25), g),
                ..BOMB_GLOW
            };
            mat.u = beam_uniform(&spec, 2.0, now + seed, (0.16 + 1.5 * g * g) * flick * fade_in, 1.0, seed, 0.0);
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_blooms(
    time: Res<Time<Real>>,
    mut fx: ResMut<RqFx>,
    mut events: ResMut<RequiemEvents>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<HyperBeamMaterial>>,
    kit: Option<Res<FxKit>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<RqPetal>)>,
    mut petals: Query<(Entity, &mut RqPetal, &mut Transform)>,
) {
    let dt = time.delta_secs();
    let now = time.elapsed_secs();
    for (e, mut p, mut xf) in &mut petals {
        p.age += dt;
        let k = (p.age / p.life).min(1.0);
        if k >= 1.0 {
            commands.entity(e).try_despawn();
            continue;
        }
        let s = p.size * (0.55 + 0.6 * (1.0 - (1.0 - k).powi(2)));
        xf.scale = Vec3::new(s, s, 1.0);
        xf.rotation = Quat::from_rotation_z(p.seed + k * 0.5);
        if let Some(m) = mats.get_mut(&p.mat) {
            m.u = beam_uniform(&PETAL, 8.0, now, 0.75, 1.0, p.seed, k);
        }
    }
    let list = std::mem::take(&mut events.0);
    if list.is_empty() {
        return;
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let mut booms = 0;
    for (pos, bloom) in list {
        // A rollback re-simulating a blast reports it again: once only.
        let key = crate::rng::pos_key(pos) ^ bloom as u64;
        if !fx.seen.insert(key) {
            continue;
        }
        let at = super::render_pos(pos, focus);
        fx.n = fx.n.wrapping_add(1);
        let n = fx.n;
        if bloom {
            booms += 1;
            fx.flash = (fx.flash + 0.35).min(1.5);
            let seed = h01(n, 0) * 100.0;
            let mat = mats.add(HyperBeamMaterial::new(beam_uniform(&PETAL, 8.0, now, 0.75, 1.0, seed, 0.0)));
            commands.spawn((
                HyperBeamQuad,
                RqPetal { age: 0.0, life: 0.75 + 0.2 * h01(n, 1), size: BLAST_R * 2.1, seed, mat: mat.clone() },
                Mesh2d(meshes.quad.clone()),
                MeshMaterial2d(mat),
                Transform::from_translation(at.extend(0.5)).with_scale(Vec3::splat(1.0)),
            ));
            spawn_light_decay(&mut commands, at, Vec3::new(1.0, 0.92, 0.75), 240.0, 1.1, 0.3);
            if let Some(kit) = kit.as_deref() {
                // Radial streaks: white and pale gold, curving slightly.
                let rays = 16;
                for i in 0..rays {
                    let a = (i as f32 + h01(n, 10 + i)) / rays as f32 * std::f32::consts::TAU;
                    let gold = i % 2 == 1;
                    let sp = 260.0 + 200.0 * h01(n, 40 + i);
                    spawn_ember(&mut commands, kit, at, Vec2::from_angle(a) * sp, Ember {
                        life: 0.45 + 0.25 * h01(n, 70 + i),
                        size0: if gold { 7.0 } else { 6.0 },
                        size1: 1.5,
                        col0: if gold { LinearRgba::new(2.6, 2.1, 1.2, 1.0) } else { LinearRgba::new(2.8, 2.8, 2.8, 1.0) },
                        col1: LinearRgba::new(1.0, 0.7, 0.3, 0.0),
                        damp: 3.2,
                        stretch: 0.05,
                        z: 0.51,
                        ..default()
                    });
                }
                // Drifting sparks that linger like falling petals.
                for i in 0..8 {
                    let a = h01(n, 100 + i) * std::f32::consts::TAU;
                    spawn_ember(&mut commands, kit, at + Vec2::from_angle(a) * 30.0, Vec2::from_angle(a) * 70.0 - Vec2::Y * 30.0, Ember {
                        life: 1.1 + 0.6 * h01(n, 120 + i),
                        size0: 4.0,
                        size1: 1.0,
                        col0: LinearRgba::new(1.8, 1.6, 1.1, 1.0),
                        col1: LinearRgba::new(0.9, 0.6, 0.3, 0.0),
                        damp: 1.2,
                        z: 0.5,
                        ..default()
                    });
                }
            }
        } else if let Some(kit) = kit.as_deref() {
            // Shot down: a small dull puff, no light.
            for i in 0..3 {
                spawn_ember(&mut commands, kit, at, Vec2::from_angle(h01(n, i) * std::f32::consts::TAU) * 25.0, Ember {
                    life: 0.6,
                    size0: 14.0,
                    size1: 30.0,
                    col0: LinearRgba::new(0.35, 0.35, 0.4, 0.55),
                    col1: LinearRgba::new(0.2, 0.2, 0.22, 0.0),
                    damp: 2.0,
                    smoke: Some((i % 4) as u8),
                    z: 0.5,
                    ..default()
                });
            }
            for i in 0..4 {
                spawn_ember(&mut commands, kit, at, Vec2::from_angle(h01(n, 10 + i) * std::f32::consts::TAU) * 90.0, Ember {
                    life: 0.25,
                    size0: 3.0,
                    size1: 1.0,
                    col0: LinearRgba::new(0.8, 0.7, 0.6, 1.0),
                    col1: LinearRgba::new(0.3, 0.25, 0.2, 0.0),
                    damp: 3.0,
                    z: 0.5,
                    ..default()
                });
            }
        }
    }
    if booms > 0 {
        if let Some(s) = shake.as_mut() {
            s.add(0.05 * booms.min(4) as f32);
        }
    }
    if fx.seen.len() > 4096 {
        fx.seen.clear();
    }
}
