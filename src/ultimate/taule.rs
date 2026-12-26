//! The Deep. Fix a bubble ring around the nearest opponent when play
//! resumes. Pilots get 160 ticks to leave. On the first bite tick each
//! enemy hull still inside takes one shield-aware hit for ten crew.
//! The only extra sim state is the centre in the snapshotted UltimateState.
use super::{
    UltimatePhase::{DeepBite, DeepDive},
    *,
};
use crate::physics::min_image;
use crate::ship::{hostile, ShieldActive};

pub(super) const DIVE: f32 = 160.0 * DT;
pub(super) const BITE: f32 = 48.0 * DT;
const RADIUS: f32 = 145.0;
const DAMAGE: f32 = 10.0;

// The monster's flipbook (`assets/ultimate/taule/`, made by
// `artgen/scripts/leviathan_sheets.py`; numbers from its manifest.json):
// when each frame shows, in seconds from the start of the dive.
const BACK_T: [f32; 32] = [
    0.0, 0.3846, 0.5917, 0.71, 0.8283, 0.9171, 1.0058, 1.065,
    1.1242, 1.1537, 1.2129, 1.2425, 1.3017, 1.3312, 1.3904, 1.42,
    1.4792, 1.5088, 1.5679, 1.6271, 1.6862, 1.775, 1.9229, 2.13,
    2.17, 2.23, 2.28, 2.33, 2.37, 2.41, 2.44, 2.47,
];
const FRONT_T: [f32; 32] = [
    2.17, 2.23, 2.28, 2.33, 2.37, 2.41, 2.44, 2.47,
    2.5, 2.5326, 2.5652, 2.5978, 2.6304, 2.663, 2.6957, 2.7283,
    2.7609, 2.7935, 2.8261, 2.8587, 2.8913, 2.9239, 2.9565, 2.9891,
    3.0217, 3.0543, 3.087, 3.1196, 3.1522, 3.1848, 3.2174, 3.25,
];
/// World size of a cell, and how far its centre sits above the ring's centre
/// (the sheet's anchor is at v = 0.58).
const CELL: f32 = 640.0;
const LIFT: f32 = 0.08 * CELL;
/// Behind ships and shots but over the water and the planet; and over the
/// ships. The ring layer (80) is on top of both.
const BACK_Z: f32 = 0.08;
const FRONT_Z: f32 = 60.0;

impl UltimateState {
    /// Keep the whole head in view, not just the ships.
    pub(crate) fn deep_frame(&self) -> Option<(Vec2, f32)> {
        self.deep_center
            .filter(|_| matches!(self.phase, DeepDive | DeepBite))
            .map(|c| (c + Vec2::Y * LIFT, 140.0))
    }
}

/// The two frames round `t` and the blend between them; None outside the
/// sheet's time span.
fn frames_at(times: &[f32], t: f32) -> Option<(usize, usize, f32)> {
    let last = times.len() - 1;
    if t < times[0] || t > times[last] {
        return None;
    }
    let next = times.iter().position(|x| *x > t).unwrap_or(last);
    let first = next.saturating_sub(1);
    let span = (times[next] - times[first]).max(1e-4);
    Some((first, next, ((t - times[first]) / span).clamp(0.0, 1.0)))
}

pub(super) fn build(app: &mut App) {
    app.add_plugins((Material2dPlugin::<Ocean>::default(), Material2dPlugin::<Beast>::default()))
        .init_resource::<BeastArt>()
        .init_resource::<DeepFx>()
        .add_systems(
            FixedUpdate,
            tick.after(crate::ship::apply_player_input)
                .run_if(crate::netcode::role_is_authoritative)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, (load_art, draw, draw_beast).chain().after(sync_ultimate_fx));
}

fn bite_damage(offset: Vec2, multiplier: f32) -> i32 {
    if offset.length_squared() <= RADIUS * RADIUS {
        (DAMAGE * multiplier.max(0.0)).round() as i32
    } else {
        0
    }
}

fn tick(
    mut state: ResMut<UltimateState>,
    ships: Query<(Entity, &Ship, &Position, Option<&ShieldActive>)>,
    mut crews: Query<&mut Crew>,
) {
    if state.phase_ticks != 0 || !matches!(state.phase, DeepDive | DeepBite) {
        return;
    }
    let Some((_, me, pos, _)) = state.player_entity.and_then(|e| ships.get(e).ok()) else {
        return;
    };
    let enemies = ships
        .iter()
        .filter(|(_, s, ..)| hostile(me.player_slot, s.player_slot));
    if state.phase == DeepDive {
        // Lock a position, never a moving entity. Slot plus position
        // breaks ties even when several clones share the controls.
        state.deep_center = enemies
            .min_by_key(|(_, s, p, _)| {
                (
                    min_image(p.0 - pos.0).length_squared().to_bits(),
                    s.player_slot,
                    crate::rng::pos_key(p.0),
                )
            })
            .map(|(_, _, p, _)| p.0);
    } else if let Some(center) = state.deep_center {
        // Independent writes, one per ship. Crossing an arena seam does
        // not move a ship out of the circle.
        for (e, _, p, shield) in enemies {
            let dmg = bite_damage(
                min_image(p.0 - center),
                shield.map_or(1.0, |s| s.damage_factor),
            );
            if dmg > 0 {
                if let Ok(mut c) = crews.get_mut(e) {
                    c.current = (c.current - dmg).max(0);
                }
            }
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Ocean {
    #[uniform(0)]
    ring: Vec4,
    #[uniform(1)]
    timing: Vec4,
}

impl Material2d for Ocean {
    fn fragment_shader() -> ShaderRef {
        "shaders/the_deep.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

/// One layer of the monster.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
struct Beast {
    #[uniform(0)]
    frames: Vec4,
    #[texture(1)]
    #[sampler(2)]
    sheet: Handle<Image>,
}

impl Material2d for Beast {
    fn fragment_shader() -> ShaderRef {
        "shaders/leviathan.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

/// The sheets (32 MB each once decoded), held only while a Leviathan is in
/// the match.
#[derive(Resource, Default)]
struct BeastArt(Option<[Handle<Image>; 2]>);

fn load_art(mut art: ResMut<BeastArt>, assets: Res<AssetServer>, ships: Query<&crate::ship::ShipClass, With<Ship>>) {
    let wanted = ships.iter().any(|c| *c == crate::ship::ShipClass::Taule);
    if wanted && art.0.is_none() {
        art.0 = Some(["back", "front"].map(|n| {
            assets.load_with_settings(
                format!("ultimate/taule/{n}.png"),
                |s: &mut bevy::image::ImageLoaderSettings| s.sampler = bevy::image::ImageSampler::linear(),
            )
        }));
    } else if !wanted && art.0.is_some() {
        art.0 = None;
    }
}

/// The monster rising under the ring, and its jaws closing over the victim.
#[allow(clippy::too_many_arguments)]
fn draw_beast(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    art: Res<BeastArt>,
    mut commands: Commands,
    mut layers: Local<[Option<(Entity, Handle<Beast>)>; 2]>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Beast>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    let center = state.deep_center.filter(|_| matches!(state.phase, DeepDive | DeepBite));
    let t = render_phase_t(&state, &clock);
    let t = if state.phase == DeepBite { DIVE + t } else { t.min(DIVE - 1e-3) };
    for (i, (times, z)) in [(&BACK_T, BACK_Z), (&FRONT_T, FRONT_Z)].into_iter().enumerate() {
        // The back sheet's last frame holds until the front one is shut.
        let shown = if i == 0 && t < DIVE { t.min(times[31]) } else { t };
        let frame = frames_at(times, shown).filter(|_| i == 1 || t < DIVE);
        let (Some(center), Some((a, b, k)), Some(art)) = (center, frame, art.0.as_ref()) else {
            if let Some((e, _)) = layers[i].take() {
                commands.entity(e).try_despawn();
            }
            continue;
        };
        let at = render_pos(center, camera.single().ok().map(|t| t.translation.truncate()));
        let xf = Transform::from_translation((at + Vec2::Y * LIFT).extend(z)).with_scale(Vec3::new(CELL, CELL, 1.0));
        let frames = Vec4::new(a as f32, b as f32, k, 1.0);
        if let Some((e, h)) = &layers[i] {
            commands.entity(*e).try_insert(xf);
            if let Some(m) = mats.get_mut(h) {
                m.frames = frames;
            }
        } else {
            let h = mats.add(Beast { frames, sheet: art[i].clone() });
            let e = commands.spawn((Mesh2d(meshes.quad.clone()), MeshMaterial2d(h.clone()), xf)).id();
            layers[i] = Some((e, h));
        }
    }
}

#[derive(Resource, Default)]
struct DeepFx {
    /// The sea behind everything, and the ring and froth in front.
    water: Option<[(Entity, Handle<Ocean>); 2]>,
    prompt: Option<Entity>,
    lit: std::collections::VecDeque<(Entity, u64)>,
}

#[allow(clippy::too_many_arguments)]
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: ResMut<DeepFx>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Ocean>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    mut warp: ResMut<warp::Warp>,
    mut shake: Option<ResMut<crate::fxlab::Shake>>,
) {
    let Some(center) = state
        .deep_center
        .filter(|_| matches!(state.phase, DeepDive | DeepBite))
    else {
        for (e, _) in fx.water.take().into_iter().flatten() {
            commands.entity(e).try_despawn();
        }
        if let Some(e) = fx.prompt.take() {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let at = render_pos(
        center,
        camera.single().ok().map(|t| t.translation.truncate()),
    );
    let t = render_phase_t(&state, &clock);
    let diving = state.phase == DeepDive;
    let until = if diving { DIVE - t } else { -t };
    let layers = fx.water.get_or_insert_with(|| {
        let (sea, front) = (mats.add(Ocean::default()), mats.add(Ocean::default()));
        [
            (screen::behind_ships(&mut commands, &meshes, sea.clone()), sea),
            (screen::spawn(&mut commands, &meshes, front.clone()), front),
        ]
    });
    for (i, (_, h)) in layers.iter().enumerate() {
        if let Some(m) = mats.get_mut(h) {
            m.ring = Vec4::new(at.x, at.y, RADIUS, until);
            m.timing = Vec4::new(DIVE - until, DIVE, BITE, i as f32);
        }
    }
    // The water wells up as it rises.
    let swell = ((DIVE - until) / DIVE).clamp(0.0, 1.0);
    if diving {
        warp.lens(warp::Kind::Haze, at, RADIUS * 2.4, 8.0 * swell, 0.0);
        warp.lens(warp::Kind::Lens, at, RADIUS * 2.2, 16.0 * swell * swell, 0.0);
    }
    if diving {
        let label = *fx.prompt.get_or_insert_with(|| {
            commands
                .spawn((
                    Text::new(""),
                    Visibility::Hidden, // on-screen instruction text disabled (owner request)
                    TextFont {
                        font_size: 21.,
                        ..default()
                    },
                    TextLayout::new_with_justify(Justify::Center),
                    TextShadow::default(),
                    Node {
                        position_type: PositionType::Absolute,
                        bottom: percent(7),
                        width: percent(100),
                        ..default()
                    },
                    GlobalZIndex(2),
                ))
                .id()
        });
        commands.entity(label).insert(Text::new(format!(
            "ESCAPE THE RING   /   {:.1}",
            (until * 10.).ceil() * 0.1
        )));
    } else {
        if let Some(e) = fx.prompt.take() {
            commands.entity(e).try_despawn();
        }
        if let Some(key) = state.key() {
            if !fx.lit.contains(&key) {
                fx.lit.push_back(key);
                if fx.lit.len() > 16 {
                    fx.lit.pop_front();
                }
                warp.shock(at, 900.0, 0.8, 28.0);
                if let Some(s) = shake.as_mut() {
                    s.pin(0.8);
                }
                crate::fxlab::spawn_light_decay(
                    &mut commands,
                    at,
                    Vec3::new(0.15, 0.96, 1.),
                    RADIUS * 1.6,
                    2.0,
                    0.28,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flipbook_shuts_on_the_bite() {
        assert_eq!(frames_at(&FRONT_T, 2.0), None);
        let (a, _, k) = frames_at(&FRONT_T, DIVE).unwrap();
        assert!(a == 8 && k < 0.01, "jaws must be shut when the bite lands");
        assert!(frames_at(&FRONT_T, DIVE + BITE).is_some());
        assert_eq!(frames_at(&BACK_T, 0.0).unwrap().0, 0);
    }
    #[test]
    fn bubble_boundary_and_shields() {
        assert_eq!(bite_damage(Vec2::X * RADIUS, 1.), 10);
        assert_eq!(bite_damage(Vec2::Y * (RADIUS + 0.01), 1.), 0);
        assert_eq!(bite_damage(Vec2::ZERO, 0.), 0);
        assert_eq!(bite_damage(Vec2::ZERO, 0.5), 5);
    }
}
