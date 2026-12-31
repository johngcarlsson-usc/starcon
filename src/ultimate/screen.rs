//! A camera-sized material layer in the world pass, below Bevy UI.
//! Combo renderers supply their own material and own the layer's lifetime.
//! Never spawn one from a simulation system.
use bevy::prelude::*;
use bevy::sprite_render::Material2d;

#[derive(Component)]
struct ScreenLayer(f32);

pub(super) fn build(app: &mut App) {
    app.add_systems(
        PostUpdate,
        fit.before(bevy::transform::TransformSystems::Propagate),
    );
}

pub(super) fn spawn<M: Material2d>(
    commands: &mut Commands,
    meshes: &super::UltimateMeshes,
    material: Handle<M>,
) -> Entity {
    spawn_at(commands, meshes, material, 80.0)
}

/// Draw the arena effect above the starfield but behind ships and shots.
pub(super) fn behind_ships<M: Material2d>(
    commands: &mut Commands,
    meshes: &super::UltimateMeshes,
    material: Handle<M>,
) -> Entity {
    spawn_at(commands, meshes, material, -0.5)
}

fn spawn_at<M: Material2d>(
    commands: &mut Commands,
    meshes: &super::UltimateMeshes,
    material: Handle<M>,
    depth: f32,
) -> Entity {
    commands
        .spawn((
            ScreenLayer(depth),
            Mesh2d(meshes.quad.clone()),
            MeshMaterial2d(material),
            Transform::from_scale(Vec3::ZERO),
        ))
        .id()
}

fn fit(
    camera: Query<
        (&Transform, &Projection),
        (With<crate::starfield::PrimaryCamera>, Without<ScreenLayer>),
    >,
    mut layers: Query<(&mut Transform, &ScreenLayer)>,
) {
    if layers.is_empty() {
        return;
    }
    let Ok((cam, Projection::Orthographic(view))) = camera.single() else {
        return;
    };
    for (mut layer, depth) in &mut layers {
        layer.translation = (cam.translation.truncate() + view.area.center()).extend(depth.0);
        layer.scale = view.area.size().extend(1.0);
    }
}
