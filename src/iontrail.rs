//! Ion trail: the little dots a ship leaves behind while it thrusts, as in
//! the original Star Control. They stay where they were dropped and cool
//! from yellow through orange to a dull red in about half a second.
//!
//! Render-only: reads the thrust state after each simulation tick, keeps its
//! own list of dots and never touches the simulation.

use avian2d::prelude::{LinearVelocity, Position, Rotation};
use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::rollback::SimTick;
use crate::ship::{InertialessDrive, Invisible, Ship, ShipClass, ThrustForce};
use crate::AppState;

/// Ticks between dots (about one per original 50 ms frame).
const EVERY: u64 = 3;
/// Ticks a dot lives.
const LIFE: f32 = 34.0;
/// World size of a fresh dot's soft disc.
const SIZE: f32 = 13.0;
/// Over the planet, under ships and shots.
const Z: f32 = 0.09;

pub struct IonTrailPlugin;

impl Plugin for IonTrailPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Trail>()
            .add_systems(Startup, make_dot)
            .add_systems(OnExit(AppState::InMatch), clear)
            .add_systems(
                PostUpdate,
                draw.after(crate::starfield::apply_toroidal_render_offset)
                    .before(bevy::transform::TransformSystems::Propagate)
                    .run_if(in_state(AppState::InMatch)),
            );
    }
}

struct Dot {
    at: Vec2,
    born: u64,
    sprite: Entity,
}

#[derive(Resource, Default)]
struct Trail {
    image: Handle<Image>,
    dots: Vec<Dot>,
    /// Newest tick already covered: replayed ticks add nothing.
    seen: u64,
}

fn make_dot(mut trail: ResMut<Trail>, mut images: ResMut<Assets<Image>>) {
    const N: u32 = 32;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let a = (1.0 - p.length()).max(0.0);
            data.extend([255, 255, 255, ((a * 1.7).min(1.0).powf(1.4) * 255.0) as u8]);
        }
    }
    let mut image = Image::new(
        Extent3d { width: N, height: N, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    trail.image = images.add(image);
}

fn clear(mut commands: Commands, mut trail: ResMut<Trail>) {
    for d in trail.dots.drain(..) {
        commands.entity(d.sprite).try_despawn();
    }
    trail.seen = 0;
}

/// Yellow-hot, then orange, then a dull red that fades away.
fn colour(age: f32) -> Color {
    let hot = Vec3::new(1.0, 0.86, 0.45);
    let mid = Vec3::new(1.0, 0.42, 0.08);
    let cool = Vec3::new(0.62, 0.07, 0.03);
    let c = if age < 0.3 { hot.lerp(mid, age / 0.3) } else { mid.lerp(cool, (age - 0.3) / 0.7) };
    Color::srgba(c.x, c.y, c.z, 0.9 * (1.0 - age * age))
}

#[allow(clippy::type_complexity)]
fn draw(
    mut commands: Commands,
    mut trail: ResMut<Trail>,
    tick: Res<SimTick>,
    colliders: Res<crate::collider::ShipColliders>,
    ships: Query<
        (&ShipClass, &Position, &Rotation, &ThrustForce, &LinearVelocity, Has<InertialessDrive>, Option<&Visibility>),
        (With<Ship>, Without<Invisible>),
    >,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<Sprite>)>,
    mut sprites: Query<(&mut Transform, &mut Sprite), Without<crate::starfield::PrimaryCamera>>,
) {
    let trail = &mut *trail;
    let now = tick.0;
    if now > trail.seen {
        let due = now / EVERY > trail.seen / EVERY;
        trail.seen = now;
        if due {
            for (class, pos, rot, thrust, vel, inertialess, vis) in &ships {
                // The way the engine pushes, in the ship's own frame.
                let push = if inertialess {
                    if vel.0.length_squared() > 1.0 { Vec2::Y } else { Vec2::ZERO }
                } else {
                    thrust.0.normalize_or_zero()
                };
                if push == Vec2::ZERO || vis == Some(&Visibility::Hidden) {
                    continue;
                }
                let hull = colliders
                    .polys
                    .get(class)
                    .map_or(20.0, |p| p.iter().map(|v| -v.dot(push)).fold(0.0, f32::max));
                let back = -push * (hull + 3.0) + push.perp() * (fastrand::f32() - 0.5) * 5.0;
                let sprite = commands
                    .spawn((
                        Sprite { image: trail.image.clone(), custom_size: Some(Vec2::splat(SIZE)), color: Color::NONE, ..default() },
                        Transform::from_xyz(0.0, 0.0, Z),
                    ))
                    .id();
                trail.dots.push(Dot { at: pos.0 + *rot * back, born: now, sprite });
            }
        }
    }
    let focus = camera.single().map_or(Vec2::ZERO, |c| c.translation.truncate());
    trail.dots.retain(|d| {
        let age = now.saturating_sub(d.born) as f32 / LIFE;
        // `born > now`: a rollback went back past it for a moment.
        if age >= 1.0 {
            commands.entity(d.sprite).try_despawn();
            return false;
        }
        if let Ok((mut xf, mut s)) = sprites.get_mut(d.sprite) {
            xf.translation = crate::physics::nearest_image(d.at, focus).extend(Z);
            xf.scale = Vec3::splat(1.0 - 0.45 * age);
            s.color = colour(age);
        }
        true
    });
}
