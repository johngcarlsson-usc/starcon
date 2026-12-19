//! Androsynth hyper combo: Chain Reaction.
//!
//! The Guardian looses an enormous cloud of 14 acid bubbles over a disc
//! 900 across centred on the enemy (0.6 s), then flips into its blazing
//! comet form and becomes a crazed pinball for 3.5 s: it streaks at 1100
//! wu/s to the nearest bubble, which explodes (3 damage to enemies within
//! 170) and flings it on to the next nearest, zigzagging
//! through the chain. Ramming an enemy on the way deals 2 more (at most
//! every 0.3 s). The pilot is along for the ride.
//!
//! Sim (rolled back): the bubbles are positions + an alive mask in
//! `UltimateState` (`and_*`), scattered with keyed sim randomness; the
//! Guardian's position is driven along the chain each tick. Render: the
//! bubble sprite pulsing, the Guardian's own blazer frames for the comet
//! with a fiery trail, and a burst at each pop.

use avian2d::prelude::*;
use bevy::prelude::*;

use super::hypers::h01;
use super::{render_phase_t, render_pos, UltRenderClock, UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::fxlab::{spawn_ember, Ember, FxKit};
use crate::ship::Ship;

pub(super) const AND_CLOUD_S: f32 = 0.6;
pub(super) const AND_PINBALL_S: f32 = 3.5;
const BUBBLES: usize = 14;
const CLOUD_R: f32 = 450.0;
const COMET_SPEED: f32 = 1100.0;
const POP_REACH: f32 = 30.0;
const BLAST_R: f32 = 170.0;
const BLAST_DAMAGE: i32 = 3;
const RAM_R: f32 = 40.0;
const RAM_DAMAGE: i32 = 2;
const RAM_CD_TICKS: u32 = 19;

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick_chain.run_if(crate::netcode::role_is_authoritative).run_if(in_state(crate::AppState::InMatch)),
    )
    .add_systems(Update, draw_chain.after(super::sync_ultimate_fx))
    .add_systems(
        PostUpdate,
        hide_guardian
            .after(crate::starfield::apply_toroidal_render_offset)
            .before(bevy::transform::TransformSystems::Propagate),
    );
}

fn wrap_pos(p: Vec2) -> Vec2 {
    let h = crate::physics::arena_half();
    let wrap = |v: f32| (v + h).rem_euclid(2.0 * h) - h;
    Vec2::new(wrap(p.x), wrap(p.y))
}

/// Nearest live bubble to `p` (ties by index).
fn nearest(state: &UltimateState, p: Vec2) -> Option<usize> {
    (0..state.and_bubbles.len())
        .filter(|i| state.and_alive & (1 << i) != 0)
        .min_by(|a, b| {
            let da = crate::physics::min_image(state.and_bubbles[*a] - p).length_squared();
            let db = crate::physics::min_image(state.and_bubbles[*b] - p).length_squared();
            da.total_cmp(&db).then(a.cmp(b))
        })
}

#[allow(clippy::type_complexity)]
fn tick_chain(
    mut state: ResMut<UltimateState>,
    rand: crate::rng::SimRand,
    mut ships: Query<(Entity, &Ship, &mut Position, &mut Rotation, &mut LinearVelocity)>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
) {
    if state.variant != UltimateVariant::Androsynth {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, me, mpos, ..)) = ships.get(p1) else { return };
    let (slot, at) = (me.player_slot, mpos.0);
    let enemies: Vec<(Entity, Vec2)> = ships
        .iter()
        .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
        .map(|(e, _, p, ..)| (e, p.0))
        .collect();
    match state.phase {
        UltimatePhase::AndCloud if state.phase_ticks == 0 => {
            // The cloud's centre: on the nearest enemy (ties by position),
            // or ahead of the Guardian.
            let to = enemies
                .iter()
                .map(|(_, p)| crate::physics::min_image(*p - at))
                .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()).then(a.x.total_cmp(&b.x)))
                .unwrap_or(Vec2::Y * 500.0);
            let centre = at + to;
            let mut rng = rand.keyed(crate::rng::salt("and_bubbles"), crate::rng::ship_key(slot, at));
            state.and_bubbles = (0..BUBBLES)
                .map(|i| {
                    // Even-ish spread: golden-angle spiral, jittered.
                    let a = i as f32 * 2.399_963 + rng.signed_unit() * 0.3;
                    let r = CLOUD_R * ((i as f32 + 0.5) / BUBBLES as f32).sqrt() * (0.85 + 0.3 * rng.f32());
                    wrap_pos(centre + Vec2::from_angle(a) * r)
                })
                .collect();
            state.and_alive = (1u32 << BUBBLES) - 1;
            state.and_cd = 0;
            state.and_pops = 0;
        }
        UltimatePhase::AndPinball => {
            state.and_cd = state.and_cd.saturating_sub(1);
            let Some(target) = nearest(&state, at) else {
                // Chain spent: coast to a stop where it is.
                if let Ok((.., mut v)) = ships.get_mut(p1) {
                    v.0 *= 0.9;
                }
                return;
            };
            let d = crate::physics::min_image(state.and_bubbles[target] - at);
            let step = COMET_SPEED * DT;
            let dir = d.normalize_or(Vec2::Y);
            let new_at = if d.length() <= step { at + d } else { at + dir * step };
            if let Ok((_, _, mut p, mut r, mut v)) = ships.get_mut(p1) {
                p.0 = wrap_pos(new_at);
                *r = Rotation::radians((-dir.x).atan2(dir.y));
                v.0 = Vec2::ZERO;
            }
            let hurt = |e: Entity, dmg: i32, crews: &mut Query<&mut crate::ship::Crew>| {
                let factor = shields.get(e).map(|s| s.damage_factor).unwrap_or(1.0);
                let d = ((dmg as f32 * factor).round() as i32).max(0);
                if let Ok(mut c) = crews.get_mut(e) {
                    c.current = (c.current - d).max(0);
                }
            };
            // Ram anything in the way.
            if state.and_cd == 0 {
                if let Some((e, _)) = enemies.iter().find(|(_, p)| crate::physics::min_image(*p - new_at).length() < RAM_R) {
                    hurt(*e, RAM_DAMAGE, &mut crews);
                    state.and_cd = RAM_CD_TICKS;
                }
            }
            // Pop.
            if crate::physics::min_image(state.and_bubbles[target] - new_at).length() <= POP_REACH {
                state.and_alive &= !(1 << target);
                state.and_pops += 1;
                let b = state.and_bubbles[target];
                for (e, p) in &enemies {
                    if crate::physics::min_image(*p - b).length() < BLAST_R {
                        hurt(*e, BLAST_DAMAGE, &mut crews);
                    }
                }
            }
        }
        _ => {}
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

#[derive(Component)]
struct AndSprite;

#[derive(Default)]
struct AndArt {
    bubble: Vec<Handle<Image>>,
    blazer: Vec<Handle<Image>>,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_chain(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    time: Res<Time<Real>>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut art: Local<AndArt>,
    mut sprites: Local<Vec<Entity>>,
    mut seen: Local<(Option<(Entity, u64)>, u32, u32)>,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<AndSprite>)>,
    mut drawn: Query<(&mut Sprite, &mut Transform, &mut Visibility), With<AndSprite>>,
    kit: Option<Res<FxKit>>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
) {
    let on = state.variant == UltimateVariant::Androsynth && matches!(state.phase, UltimatePhase::AndCloud | UltimatePhase::AndPinball);
    let Some(p1) = state.player_entity.filter(|_| on) else {
        for e in sprites.drain(..) {
            commands.entity(e).try_despawn();
        }
        return;
    };
    if art.bubble.is_empty() {
        art.bubble = (1..=11).map(|i| assets.load(format!("ships/andgu/sprites/shot_a{i:02}.png"))).collect();
        art.blazer = (1..=64).map(|i| assets.load(format!("ships/andgu/sprites/shot_c{i:02}.png"))).collect();
    }
    if seen.0 != state.key() {
        *seen = (state.key(), 0, 0);
    }
    let Ok((pos, rot)) = ships.get(p1) else { return };
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let at = render_pos(pos.0, focus);
    let t = render_phase_t(&state, &clock);
    let now = time.elapsed_secs();
    // 14 bubbles + the comet.
    while sprites.len() < BUBBLES + 1 {
        sprites.push(commands.spawn((AndSprite, Sprite::default(), Transform::default(), Visibility::Hidden)).id());
    }
    let cloud = state.phase == UltimatePhase::AndCloud;
    let spread = if cloud { (t / AND_CLOUD_S).clamp(0.0, 1.0) } else { 1.0 };
    for i in 0..BUBBLES {
        let Ok((mut s, mut xf, mut vis)) = drawn.get_mut(sprites[i]) else { continue };
        let alive = state.and_alive & (1 << i) != 0;
        let Some(b) = state.and_bubbles.get(i).copied().filter(|_| alive) else {
            *vis = Visibility::Hidden;
            continue;
        };
        *vis = Visibility::Visible;
        let target = at + crate::physics::min_image(b - pos.0);
        let e = 1.0 - (1.0 - spread).powi(2);
        let p = at.lerp(target, e);
        let pulse = 1.0 + 0.12 * (now * 6.0 + i as f32).sin();
        s.image = art.bubble[((now * 12.0) as usize + i) % art.bubble.len()].clone();
        s.custom_size = Some(Vec2::splat(44.0 * pulse * (0.4 + 0.6 * e)));
        s.color = Color::srgba(0.8, 1.0, 0.75, 0.85);
        xf.translation = p.extend(0.47);
        xf.rotation = Quat::from_rotation_z(now + i as f32);
    }
    // The comet: the Guardian's blazer frames by heading.
    if let Ok((mut s, mut xf, mut vis)) = drawn.get_mut(sprites[BUBBLES]) {
        if cloud {
            *vis = Visibility::Hidden;
        } else {
            *vis = Visibility::Visible;
            use std::f32::consts::TAU;
            let h = rot.sin.atan2(rot.cos);
            let idx = (((-h) / TAU * 64.0).rem_euclid(64.0).round() as usize) % 64;
            s.image = art.blazer[idx].clone();
            s.color = Color::WHITE;
            s.custom_size = None;
            xf.translation = at.extend(0.5);
            xf.rotation = Quat::from_rotation_z(h + idx as f32 * TAU / 64.0);
            if let Some(kit) = kit.as_ref() {
                for k in 0..4u32 {
                    seen.2 = seen.2.wrapping_add(1);
                    let j = Vec2::from_angle(h01(seen.2, k) * TAU) * 8.0;
                    spawn_ember(&mut commands, kit, at + j, Vec2::ZERO, Ember {
                        life: 0.4,
                        size0: 16.0,
                        size1: 3.0,
                        col0: LinearRgba::new(2.2, 1.2, 0.5, 1.0),
                        col1: LinearRgba::new(1.0, 0.2, 0.4, 0.0),
                        z: 0.49,
                        ..default()
                    });
                }
            }
        }
    }
    // A blast at every pop.
    if state.and_pops > seen.1 {
        seen.1 = state.and_pops;
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/andgu/sounds/wave_a01.wav")), PlaybackSettings::DESPAWN));
        if let Some(s) = shake.as_mut() {
            s.add(0.15);
        }
        crate::fxlab::spawn_show(&mut commands, crate::fxlab::SPLATTER, at, 0.3);
        crate::fxlab::spawn_light_decay(&mut commands, at, Vec3::new(0.6, 1.0, 0.4), 300.0, 2.0, 0.1);
    }
}

/// The Guardian itself is drawn as the comet while it pinballs.
fn hide_guardian(state: Res<UltimateState>, mut hidden: Local<Option<(Entity, Color)>>, mut sprites: Query<&mut Sprite, With<Ship>>) {
    let want = state.player_entity.filter(|_| state.variant == UltimateVariant::Androsynth && state.phase == UltimatePhase::AndPinball);
    if let Some((e, col)) = *hidden {
        if Some(e) != want {
            if let Ok(mut s) = sprites.get_mut(e) {
                s.color = col;
            }
            *hidden = None;
        }
    }
    let Some(e) = want else { return };
    let Ok(mut s) = sprites.get_mut(e) else { return };
    if hidden.is_none() {
        *hidden = Some((e, s.color));
    }
    s.color = s.color.with_alpha(0.0);
}
