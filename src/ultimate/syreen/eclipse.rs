//! Mass Hysteria's render-only dark sun, corona and pod trails. The
//! existing ring, crew sprites and audio remain on their original layers.
use super::{SyrPod, MAX_LURED, SYR_VORTEX_S, SYR_WAVE_S};
use crate::ultimate::{
    render_phase_t, render_pos, screen, sync_ultimate_fx, UltRenderClock, UltimateMeshes,
    UltimatePhase::{SyrHurl, SyrVortex, SyrWave},
    UltimateState,
};
use avian2d::prelude::{LinearVelocity, Position};
use bevy::{
    prelude::*,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
    sprite_render::{AlphaMode2d, Material2d, Material2dPlugin},
};

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Eclipse {
    #[uniform(0)]
    sun: Vec4,
    #[uniform(1)]
    pulse: Vec4,
    #[uniform(2)]
    stars: [Vec4; MAX_LURED as usize],
}
impl Material2d for Eclipse {
    fn fragment_shader() -> ShaderRef {
        "shaders/hysteria.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

pub(super) fn build(app: &mut App) {
    app.add_plugins(Material2dPlugin::<Eclipse>::default())
        .add_systems(Update, draw.after(sync_ultimate_fx));
}

#[allow(clippy::too_many_arguments)]
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Eclipse>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    positions: Query<&Position>,
    pods: Query<(&SyrPod, &Position, &LinearVelocity)>,
    mut layer: Local<Option<(Entity, Handle<Eclipse>)>>,
) {
    let Some(origin) = state
        .player_entity
        .filter(|_| matches!(state.phase, SyrWave | SyrVortex | SyrHurl))
        .and_then(|e| positions.get(e).ok())
        .map(|p| p.0)
    else {
        if let Some((e, _)) = layer.take() {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let at = render_pos(
        origin,
        camera.single().ok().map(|t| t.translation.truncate()),
    );
    let (_, h) = layer.get_or_insert_with(|| {
        let h = mats.add(Eclipse::default());
        (screen::behind_ships(&mut commands, &meshes, h.clone()), h)
    });
    let Some(m) = mats.get_mut(&*h) else { return };
    let t = render_phase_t(&state, &clock);
    let age = match state.phase {
        SyrWave => t,
        SyrVortex => SYR_WAVE_S + t,
        _ => SYR_WAVE_S + SYR_VORTEX_S + t,
    };
    m.sun = Vec4::new(at.x, at.y, age, age - SYR_WAVE_S - SYR_VORTEX_S);
    // Index by the original crew slot. Despawned pods leave no false stars
    // and no render history can survive a rollback to an earlier trajectory.
    m.stars.fill(Vec4::ZERO);
    let mut mask = 0u32;
    for (pod, pos, v) in &pods {
        if Some(pod.victim) != state.syr_target {
            continue;
        }
        let p = crate::physics::min_image(pos.0 - origin);
        let dir = if state.phase == SyrHurl {
            v.0.normalize_or_zero()
        } else {
            p.perp().normalize_or_zero()
        };
        if let Some(star) = m.stars.get_mut(pod.idx as usize) {
            *star = Vec4::new(p.x, p.y, dir.x, dir.y);
            mask |= 1 << pod.idx;
        }
    }
    m.pulse = Vec4::new(
        mask as f32,
        super::wave_radius(age),
        SYR_WAVE_S,
        SYR_VORTEX_S,
    );
}
