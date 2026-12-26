//! Zoq-Fot-Pik hyper combo: the frog's tongue.
//!
//! The Stinger's tongue lashes out at the nearest enemy within reach,
//! grabs it, reels it in, and the Stinger swallows it whole and swells up
//! round and bulbous. While the enemy is inside it takes steady damage,
//! can't steer, fire, be seen or be hit, and the swollen Stinger only
//! wallows along slowly. Then it spits the enemy out at high speed toward
//! the planet (or straight ahead without one) with a splat of goo.
//!
//! Timeline (time running throughout):
//!   lash 0.25 s   tongue shoots out at 2400 wu/s, up to 600 long; it
//!                 sticks to the first enemy its tip reaches
//!   reel 0.4 s    the enemy is yanked back to the mouth
//!   gulp 0.35 s   the swell frames play; the enemy vanishes inside
//!   hold 1.75 s   1 crew every 0.25 s (7 in all); the belly squirms
//!   spit 0.2 s    the swell plays backwards at 2x; the enemy shoots out
//!                 at 1500 wu/s (it keeps that speed past its cap until
//!                 it brakes, like the Earthling's post-jump coast)
//! With nobody in reach the tongue whips out 450 ahead and comes back
//! empty; the Stinger still gulps, swells and deflates.
//!
//! Sim (rolled back): the victim, the tongue's length / direction and the
//! grab offset live in `UltimateState` (`zfp_*`); the victim carries
//! `Swallowed` + `HyperActive` while held. Its slot's inputs are cleared
//! each tick (no steering or firing), its collision layers are emptied
//! while it is `Swallowed` (and put back from that component every tick,
//! so a rollback heals them), and its position is pinned to the mouth /
//! the Stinger. If the Stinger dies with the enemy inside, the cinematic
//! ends and the enemy pops back out.
//!
//! Render: the tongue is a fleshy alpha-blended shader quad
//! (`zfp_tongue.wgsl`) with a sticky round tip. The swallowing uses the HD
//! hyper art in `assets/ships_hd/zfpst/hyper/` (168×168, 2 px/unit,
//! ship-local nose-up frames rotated to the heading): `swell/` for the
//! gulp (reversed at 2x for the spit) and the `wobble/` loop while full.
//! (`swollen/` would be the held pose by heading, but its 64 frames are
//! currently all the same unrotated image, so it is not used.) With classic
//! art the hull is scaled up as a stand-in.

use avian2d::prelude::*;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dPlugin};

use super::{render_phase_t, render_pos, HyperActive, PostUltimateCoasting, UltRenderClock, UltimateMeshes, UltimatePhase, UltimateState, UltimateVariant, DT};
use crate::ship::{Planet, Ship};

pub(super) const ZFP_LASH_S: f32 = 0.25;
pub(super) const ZFP_REEL_S: f32 = 0.4;
pub(super) const ZFP_GULP_S: f32 = 0.35;
pub(super) const ZFP_HOLD_S: f32 = 1.75;
pub(super) const ZFP_SPIT_S: f32 = 0.2;

const LASH_SPEED: f32 = 2400.0;
const LASH_RANGE: f32 = 600.0;
const LASH_MISS: f32 = 450.0;
/// The tip sticks once it is this close to the target's centre.
const GRAB_SLACK: f32 = 24.0;
const MOUTH: f32 = 22.0;
/// 1 crew every this many ticks while inside (0.25 s).
const BITE_TICKS: u32 = 16;
const SPIT_SPEED: f32 = 1500.0;
/// The Stinger wallows while the combo plays.
const STINGER_MAX_SPEED: f32 = 200.0;

/// On a ship the Stinger has swallowed (rolled back). The vanished Shofixti
/// Scout wears it too, with itself as `by`.
#[derive(Component, Debug, Clone)]
pub struct Swallowed {
    /// The Stinger it is inside.
    pub by: Entity,
}

fn in_combo(state: &UltimateState) -> bool {
    state.variant == UltimateVariant::ZoqFotPik
        && matches!(
            state.phase,
            UltimatePhase::ZfpLash | UltimatePhase::ZfpReel | UltimatePhase::ZfpGulp | UltimatePhase::ZfpHold | UltimatePhase::ZfpSpit
        )
}

/// Is the victim held right now (grabbed and not yet spat)?
fn holding(state: &UltimateState) -> bool {
    in_combo(state) && state.zfp_victim.is_some() && !state.zfp_released
}

pub(super) fn build(app: &mut App) {
    app.add_plugins(Material2dPlugin::<TongueMaterial>::default())
        .init_resource::<ZfpFx>()
        .add_systems(
            FixedUpdate,
            mute_swallowed
                .in_set(crate::input::SlotInputProducerSet)
                .after(crate::input::gather_slot_inputs)
                .after(crate::detcheck::scripted_inputs)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(
            FixedUpdate,
            (tick_zfp, heal_layers)
                .chain()
                .after(crate::ship::apply_player_input)
                .run_if(crate::netcode::role_is_authoritative)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, drive_tongue.after(super::sync_ultimate_fx))
        .add_systems(
            PostUpdate,
            draw_zfp_bodies
                .after(crate::starfield::apply_toroidal_render_offset)
                .before(bevy::transform::TransformSystems::Propagate),
        );
}

pub(super) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_component::<Swallowed>();
}

/// Called from `exit_cinematic`: whatever happened, let the victim go
/// (it pops out where it is — inside the Stinger — just ahead of it).
pub(super) fn release_on_exit(state: &UltimateState, commands: &mut Commands) {
    let (Some(victim), false) = (state.zfp_victim, state.zfp_released) else { return };
    let stinger = state.player_entity;
    if let Ok(mut e) = commands.get_entity(victim) {
        e.try_remove::<Swallowed>().try_remove::<HyperActive>();
    }
    commands.queue(move |w: &mut World| {
        // Without the Stinger it stays where it was held (its last spot).
        let Some(at) = stinger.and_then(|s| w.get::<Position>(s).map(|p| p.0)) else { return };
        if let Some(mut p) = w.get_mut::<Position>(victim) {
            p.0 = at + Vec2::new(0.0, 60.0);
        }
    });
}

/// No steering or firing from inside the Stinger: clear the victim's
/// inputs for this tick (runs with the input producers, so every reader
/// sees the cleared inputs).
fn mute_swallowed(state: Res<UltimateState>, ships: Query<&Ship>, mut inputs: ResMut<crate::input::SlotInputs>) {
    if !holding(&state) {
        return;
    }
    let Some(slot) = state.zfp_victim.and_then(|v| ships.get(v).ok()).map(|s| s.player_slot.min(3)) else { return };
    inputs.held[slot] = default();
    inputs.just_pressed[slot] = default();
}

fn forward(rot: &Rotation) -> Vec2 {
    Vec2::new(-rot.sin, rot.cos)
}

/// The combo's sim, every tick after the pilot's input.
#[allow(clippy::type_complexity)]
fn tick_zfp(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    mut ships: Query<(Entity, &Ship, &mut Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity, Has<crate::ship::Invisible>)>,
    mut crews: Query<&mut crate::ship::Crew>,
    planets: Query<&Position, (With<Planet>, Without<Ship>)>,
) {
    if !in_combo(&state) {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let (slot, pos, fwd) = {
        let Ok((_, me, mpos, mrot, mut mvel, mut mav, _)) = ships.get_mut(p1) else { return };
        // The Stinger wallows while it eats.
        if mvel.0.length() > STINGER_MAX_SPEED {
            mvel.0 = mvel.0.normalize() * STINGER_MAX_SPEED;
        }
        mav.0 *= 0.5;
        (me.player_slot, mpos.0, forward(mrot))
    };
    let mouth = pos + fwd * MOUTH;
    match state.phase {
        UltimatePhase::ZfpLash if state.zfp_victim.is_none() => {
            // Nearest enemy within reach (wrap-aware; ties by slot, key).
            let target = ships
                .iter()
                .filter(|(e, s, ..)| *e != p1 && crate::ship::hostile(s.player_slot, slot))
                .map(|(e, s, p, ..)| (crate::physics::min_image(p.0 - mouth), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), e))
                .filter(|t| t.0.length() <= LASH_RANGE + GRAB_SLACK)
                .min_by(|a, b| a.0.length_squared().total_cmp(&b.0.length_squared()).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            if state.phase_ticks == 0 {
                state.zfp_len = 0.0;
                state.zfp_released = false;
            }
            let (dir, reach) = match target {
                Some((d, ..)) => (d.normalize_or(fwd), d.length().min(LASH_RANGE)),
                None => (fwd, LASH_MISS),
            };
            state.zfp_dir = dir;
            state.zfp_len = (state.zfp_len + LASH_SPEED * DT).min(reach);
            if let Some((d, _, _, e)) = target {
                if state.zfp_len >= d.length() - GRAB_SLACK {
                    state.zfp_victim = Some(e);
                    state.zfp_grab = d;
                    commands.entity(e).try_insert((Swallowed { by: p1 }, HyperActive { forced_ang_vel: 0.0, beam_width_mult: 0.0 }));
                }
            }
        }
        UltimatePhase::ZfpReel if state.zfp_victim.is_none() => {
            // Empty-handed: the tongue snaps back.
            let k = ((state.phase_ticks + 1) as f32 * DT / ZFP_REEL_S).min(1.0);
            state.zfp_len = LASH_MISS.min(state.zfp_len.max(1.0)) * (1.0 - k);
        }
        _ => {}
    }

    let Some(victim) = state.zfp_victim else { return };
    if state.zfp_released {
        return;
    }
    if state.phase == UltimatePhase::ZfpSpit {
        // Spit it at the planet (nearest; ties by position), or ahead.
        let aim = planets
            .iter()
            .map(|p| crate::physics::min_image(p.0 - pos))
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()).then(a.x.total_cmp(&b.x)).then(a.y.total_cmp(&b.y)))
            .and_then(|d| d.try_normalize())
            .unwrap_or(fwd);
        if let Ok((_, _, mut vp, _, mut vv, mut va, _)) = ships.get_mut(victim) {
            vp.0 = pos + aim * (MOUTH + 40.0);
            vv.0 = aim * SPIT_SPEED;
            va.0 = 9.0;
        }
        commands.entity(victim).try_remove::<Swallowed>().try_remove::<HyperActive>().try_insert(PostUltimateCoasting);
        state.zfp_released = true;
        state.zfp_dir = aim;
        return;
    }
    // Held: on the tongue, being reeled in, or inside.
    let at = match state.phase {
        UltimatePhase::ZfpLash => mouth + state.zfp_grab,
        UltimatePhase::ZfpReel => {
            let k = ((state.phase_ticks + 1) as f32 * DT / ZFP_REEL_S).min(1.0);
            mouth + state.zfp_grab * (1.0 - k * k)
        }
        _ => pos,
    };
    if let Ok((_, _, mut vp, _, mut vv, mut va, _)) = ships.get_mut(victim) {
        vp.0 = at;
        vv.0 = Vec2::ZERO;
        va.0 = 0.0;
    }
    if state.phase == UltimatePhase::ZfpHold && state.phase_ticks % BITE_TICKS == BITE_TICKS - 1 {
        if let Ok(mut crew) = crews.get_mut(victim) {
            crew.current = (crew.current - 1).max(0);
        }
    }
}

/// A swallowed ship touches nothing: empty its collision layers while it
/// is `Swallowed`, and give them back afterwards (derived from the
/// rolled-back component every tick, so a rollback heals them).
fn heal_layers(mut commands: Commands, ships: Query<(Entity, &Ship, Has<Swallowed>, &CollisionLayers)>) {
    // `CollisionLayers` is an immutable component: replace it.
    for (e, ship, swallowed, layers) in &ships {
        if swallowed {
            if *layers != CollisionLayers::NONE {
                commands.entity(e).try_insert(CollisionLayers::NONE);
            }
        } else if *layers == CollisionLayers::NONE {
            commands.entity(e).try_insert(crate::ship::ship_layers(ship.player_slot));
        }
    }
}

// ----------------------------------------------------------------
// Render.
// ----------------------------------------------------------------

/// Fleshy tongue material (`zfp_tongue.wgsl`), alpha-blended.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct TongueMaterial {
    #[uniform(0)]
    params: Vec4,
}

impl Material2d for TongueMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/zfp_tongue.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Resource, Default)]
struct ZfpFx {
    key: Option<(Entity, u64)>,
    tongue: Option<(Entity, Handle<TongueMaterial>)>,
    /// One-shots done this cinematic: grab sound (0), spit splat (1).
    done: u8,
}

const TONGUE_W: f32 = 30.0;

/// The tongue (Update): from the mouth to the tip, or to the victim once
/// it has been grabbed; plus the grab and spit one-shots.
#[allow(clippy::too_many_arguments)]
fn drive_tongue(
    state: Res<UltimateState>,
    time: Res<Time<Real>>,
    mut fx: ResMut<ZfpFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    assets: Res<AssetServer>,
    mut mats: ResMut<Assets<TongueMaterial>>,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    mut quads: Query<(&mut Transform, &mut Visibility), (With<Mesh2d>, Without<crate::starfield::PrimaryCamera>)>,
) {
    let key = state.key();
    if !in_combo(&state) || fx.key != key {
        if let Some((e, _)) = fx.tongue.take() {
            commands.entity(e).try_despawn();
        }
        *fx = ZfpFx::default();
        if !in_combo(&state) {
            return;
        }
        fx.key = key;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((pos, rot)) = ships.get(p1) else { return };
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let mouth = render_pos(pos.0, focus) + forward(rot) * MOUTH;
    let now = time.elapsed_secs();

    if fx.tongue.is_none() {
        let mat = mats.add(TongueMaterial { params: Vec4::ZERO });
        let e = commands
            .spawn((Mesh2d(meshes.quad.clone()), MeshMaterial2d(mat.clone()), Transform::from_translation(mouth.extend(0.47)), Visibility::Hidden))
            .id();
        fx.tongue = Some((e, mat));
    }
    let (te, tm) = fx.tongue.clone().unwrap();
    let victim_at = state.zfp_victim.and_then(|v| ships.get(v).ok()).map(|(p, _)| render_pos(p.0, focus));
    // Where the tip is, and how hard the tongue wiggles.
    let tip = match state.phase {
        UltimatePhase::ZfpLash | UltimatePhase::ZfpReel if !state.zfp_released => match (state.zfp_victim, victim_at) {
            (Some(_), Some(v)) => Some(v),
            _ => Some(mouth + state.zfp_dir * state.zfp_len),
        },
        _ => None,
    };
    if let Ok((mut xf, mut vis)) = quads.get_mut(te) {
        match tip {
            Some(tip) if (tip - mouth).length() > 4.0 => {
                let d = tip - mouth;
                let len = d.length() + TONGUE_W * 0.5;
                let dir = d / d.length();
                *vis = Visibility::Visible;
                xf.translation = (mouth + dir * (len * 0.5)).extend(0.47);
                xf.rotation = Quat::from_rotation_z(dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2);
                xf.scale = Vec3::new(TONGUE_W, len, 1.0);
                if let Some(m) = mats.get_mut(&tm) {
                    let wiggle = if state.phase == UltimatePhase::ZfpLash { 1.0 } else { 0.4 };
                    m.params = Vec4::new(now, len / TONGUE_W, wiggle, 1.0);
                }
            }
            _ => *vis = Visibility::Hidden,
        }
    }

    // Sounds / splat, once each.
    if state.zfp_victim.is_some() && fx.done & 1 == 0 {
        fx.done |= 1;
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ships/zfpst/sounds/wave_b01.wav")), PlaybackSettings::DESPAWN));
    }
    if state.zfp_released && fx.done & 2 == 0 {
        fx.done |= 2;
        let at = mouth + state.zfp_dir * 30.0;
        crate::fxlab::spawn_show(&mut commands, crate::fxlab::SPLATTER, at, 0.35);
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ultimate/zfp_spit.wav")), PlaybackSettings::DESPAWN));
        commands.spawn((AudioPlayer::<AudioSource>(assets.load("ultimate/zfp_splat.wav")), PlaybackSettings::DESPAWN));
    }
}

/// The Stinger's body and the hidden victim (PostUpdate, after the
/// toroidal offset so the ships' `Transform`s hold where they're drawn).
/// The real hull is hidden (alpha 0, restored after) while our swelling
/// body is drawn; the victim is hidden while it is inside.
#[derive(Component)]
struct ZfpBody;

#[derive(Default)]
struct ZfpArt {
    swell: Vec<Handle<Image>>,
    wobble: Vec<Handle<Image>>,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_zfp_bodies(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    assets: Res<AssetServer>,
    mut art: Local<ZfpArt>,
    mut commands: Commands,
    mut body: Local<Option<Entity>>,
    mut hidden: Local<Vec<(Entity, Color)>>,
    mut ships: Query<(&Rotation, &crate::ship::ShipFrames, &mut Sprite, &Transform), (With<Ship>, Without<ZfpBody>)>,
    mut overlays: Query<(Entity, &crate::ship::OverlaySprite, &mut Sprite), (Without<Ship>, Without<ZfpBody>)>,
    mut drawn: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<ZfpBody>, Without<Ship>)>,
) {
    use UltimatePhase as P;
    let t = render_phase_t(&state, &clock);
    let combo = in_combo(&state);
    // How swollen (0 normal .. 1 full) and which frame source.
    let swelling = combo && matches!(state.phase, P::ZfpGulp | P::ZfpHold | P::ZfpSpit);
    let stinger = state.player_entity.filter(|_| swelling);
    let victim_inside = state.zfp_victim.filter(|_| combo && !state.zfp_released && matches!(state.phase, P::ZfpGulp | P::ZfpHold) && (state.phase != P::ZfpGulp || t > 0.08));
    // The Shofixti Scout, vanished with its planet, is hidden the same way.
    let scout = state.player_entity.filter(|_| super::shofixti::vanished(&state));
    let hide_now: Vec<Entity> = stinger.into_iter().chain(victim_inside).chain(scout).collect();
    // Put back whatever we hid that shouldn't be hidden any more.
    hidden.retain(|(e, col)| {
        let parent = overlays.get(*e).ok().map(|o| o.1.parent);
        if hide_now.contains(e) || parent.is_some_and(|p| hide_now.contains(&p)) {
            return true;
        }
        if let Ok((_, _, mut s, _)) = ships.get_mut(*e) {
            s.color = *col;
        } else if let Ok((_, _, mut s)) = overlays.get_mut(*e) {
            s.color = *col;
        }
        false
    });
    for &e in &hide_now {
        if let Ok((_, _, mut s, _)) = ships.get_mut(e) {
            if !hidden.iter().any(|(h, _)| *h == e) {
                hidden.push((e, s.color));
            }
            s.color = s.color.with_alpha(0.0);
        }
        for (oe, ov, mut os) in &mut overlays {
            if ov.parent == e {
                if !hidden.iter().any(|(h, _)| *h == oe) {
                    hidden.push((oe, os.color));
                }
                os.color = os.color.with_alpha(0.0);
            }
        }
    }
    let Some(p1) = stinger else {
        if let Some(e) = body.take() {
            commands.entity(e).try_despawn();
        }
        return;
    };
    if art.swell.is_empty() {
        let base = "ships_hd/zfpst/hyper";
        art.swell = (0..22).map(|i| assets.load(format!("{base}/swell/f{i:02}.png"))).collect();
        art.wobble = (0..24).map(|i| assets.load(format!("{base}/wobble/f{i:02}.png"))).collect();
    }
    let be = *body.get_or_insert_with(|| commands.spawn((ZfpBody, Sprite::default(), Transform::from_xyz(0.0, 0.0, 0.49), Visibility::Hidden)).id());
    let Ok((rot, frames, ship_sprite, ship_xf)) = ships.get(p1) else { return };
    let heading = rot.sin.atan2(rot.cos);
    let hd = frames.scale > 1.0;
    // Swell amount for the stand-in, and the HD frame to show.
    let (amount, image) = match state.phase {
        P::ZfpGulp => {
            let i = ((t / ZFP_GULP_S) * 21.0).round().clamp(0.0, 21.0) as usize;
            ((t / ZFP_GULP_S).min(1.0), art.swell[i].clone())
        }
        P::ZfpHold => {
            let i = ((t * 60.0) as usize) % 24;
            (1.0, art.wobble[i].clone())
        }
        _ => {
            let k = (t / (ZFP_SPIT_S * 0.875)).min(1.0);
            let i = (21.0 * (1.0 - k)).round() as usize;
            (1.0 - k, art.swell[i].clone())
        }
    };
    let Ok((mut s, mut xf, mut vis)) = drawn.get_mut(be) else { return };
    *vis = Visibility::Visible;
    xf.translation = ship_xf.translation.truncate().extend(0.49);
    xf.rotation = Quat::from_rotation_z(heading);
    if hd {
        s.image = image;
        s.custom_size = Some(Vec2::splat(168.0 / crate::hdart::HD_SCALE));
        s.color = Color::WHITE;
        xf.scale = ship_xf.scale;
    } else if let Some(f0) = frames.frames.first() {
        // Stand-in: the classic hull (north frame, turned to the heading)
        // blown up round, with a squirm while full.
        let squirm = if state.phase == P::ZfpHold { 0.06 * (t * 21.0).sin() } else { 0.0 };
        let k = 1.0 + 0.6 * amount;
        s.image = f0.clone();
        s.custom_size = ship_sprite.custom_size;
        s.color = Color::srgb(1.0, 0.92 - 0.1 * amount, 0.92 - 0.1 * amount);
        xf.scale = Vec3::new(ship_xf.scale.x * (k + squirm) * 1.1, ship_xf.scale.y * (k - squirm), 1.0);
    }
}
