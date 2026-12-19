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

pub(super) fn build(app: &mut App) {
    app.add_plugins(Material2dPlugin::<Ocean>::default())
        .init_resource::<DeepFx>()
        .add_systems(
            FixedUpdate,
            tick.after(crate::ship::apply_player_input)
                .run_if(crate::netcode::role_is_authoritative)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(Update, draw.after(sync_ultimate_fx));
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

#[derive(Resource, Default)]
struct DeepFx {
    water: Option<(Entity, Handle<Ocean>)>,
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
) {
    let Some(center) = state
        .deep_center
        .filter(|_| matches!(state.phase, DeepDive | DeepBite))
    else {
        if let Some((e, _)) = fx.water.take() {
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
    let (_, h) = fx.water.get_or_insert_with(|| {
        let h = mats.add(Ocean::default());
        (screen::spawn(&mut commands, &meshes, h.clone()), h)
    });
    if let Some(m) = mats.get_mut(&*h) {
        m.ring = Vec4::new(at.x, at.y, RADIUS, until);
        m.timing = Vec4::new(DIVE - until, DIVE, BITE, 0.);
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
    fn bubble_boundary_and_shields() {
        assert_eq!(bite_damage(Vec2::X * RADIUS, 1.), 10);
        assert_eq!(bite_damage(Vec2::Y * (RADIUS + 0.01), 1.), 0);
        assert_eq!(bite_damage(Vec2::ZERO, 0.), 0);
        assert_eq!(bite_damage(Vec2::ZERO, 0.5), 5);
    }
}
