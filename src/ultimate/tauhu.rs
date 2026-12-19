//! Hall of Mirrors. One real Hunter and seven optical copies. Three
//! volleys lock their endpoint 48 ticks before firing. The same eight
//! segments drive damage and the material. Overlaps count once per ship.
//! The hall lives entirely in UltimateState, including the crew baseline.
use super::{
    UltimatePhase::{MirrorHall, MirrorShatter},
    *,
};
use crate::physics::min_image;
use crate::ship::{hostile, Asteroid, Invisible, Planet, Projectile, ShieldActive};
use std::f32::consts::FRAC_PI_4;

const PERIOD: u32 = 64;
const FIRE: u32 = 48;
pub(super) const HALL: f32 = (3 * PERIOD) as f32 * DT;
pub(super) const SHATTER: f32 = 0.4375;
const DAMAGE: f32 = 4.0;
const HIT_RADIUS: f32 = 23.0;

#[derive(Clone, Debug, Default)]
pub(super) struct Hall {
    center: Vec2,
    spoke: Vec2,
    aim: Vec2,
    crew: i32,
    interrupted: bool,
    fired: u32,
}

impl UltimateState {
    pub(crate) fn mirror_frame(&self) -> Option<(Vec2, f32)> {
        (matches!(self.phase, MirrorHall | MirrorShatter) && self.hall.spoke != Vec2::ZERO)
            .then_some((self.hall.center, self.hall.spoke.length()))
    }
    pub(crate) fn mirror_stats(&self) -> (u32, bool) {
        (self.hall.fired, self.hall.interrupted)
    }
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedPreUpdate,
        enter
            .before(PhysicsSystems::First)
            .run_if(in_state(crate::AppState::InMatch))
            .run_if(crate::netcode::role_is_authoritative),
    )
    .add_systems(
        FixedUpdate,
        tick.after(crate::ship::apply_player_input)
            .after(crate::ship::handle_projectile_hits)
            .after(crate::twl::TwlSimSet)
            .run_if(in_state(crate::AppState::InMatch))
            .run_if(crate::netcode::role_is_authoritative),
    )
    .add_plugins(Material2dPlugin::<Prism>::default())
    .init_resource::<Mirrors>()
    .add_systems(Update, draw.after(sync_ultimate_fx));
}

// Take the baseline before the first unfrozen projectile contact.
fn enter(mut state: ResMut<UltimateState>, crews: Query<&Crew>) {
    if state.phase == MirrorHall && state.phase_ticks == 0 {
        if let Some(c) = state.player_entity.and_then(|e| crews.get(e).ok()) {
            state.hall.crew = c.current;
        }
    }
}

fn in_volley(spoke: Vec2, aim: Vec2, point: Vec2) -> bool {
    (0..8).any(|i| {
        let a = Vec2::from_angle(i as f32 * FRAC_PI_4).rotate(spoke);
        let segment = aim - a;
        let t = ((point - a).dot(segment) / segment.length_squared().max(0.0001)).clamp(0., 1.);
        point.distance_squared(a + t * segment) <= HIT_RADIUS * HIT_RADIUS
    })
}

fn tick(
    mut state: ResMut<UltimateState>,
    ships: Query<(
        Entity,
        &Ship,
        &Position,
        Option<&ShieldActive>,
        Has<ColliderDisabled>,
    )>,
    mut crews: Query<&mut Crew>,
    mut velocities: Query<&mut LinearVelocity>,
) {
    if state.phase != MirrorHall {
        return;
    }
    let Some(owner) = state.player_entity else {
        return;
    };
    let Ok((_, me, pos, ..)) = ships.get(owner) else {
        return;
    };
    let Ok(c) = crews.get(owner) else { return };
    if c.current < state.hall.crew {
        state.hall.interrupted = true;
        state.set_phase(MirrorShatter);
        return;
    }
    state.hall.crew = c.current;
    let n = state.phase_ticks;
    let hall = &mut state.hall;
    if let Ok(mut v) = velocities.get_mut(owner) {
        v.0 = Vec2::ZERO;
    }
    let enemies = ships
        .iter()
        .filter(|(_, s, ..)| hostile(me.player_slot, s.player_slot));
    if n % PERIOD == 0 {
        let Some((_, _, p, ..)) = enemies.clone().min_by_key(|(_, s, p, ..)| {
            (
                min_image(p.0 - pos.0).length_squared().to_bits(),
                s.player_slot,
                crate::rng::pos_key(p.0),
            )
        }) else {
            state.set_phase(MirrorShatter);
            return;
        };
        if n == 0 {
            // Avoid overlapping copies at point blank range. Keep the
            // real ship at its actual position, even at an arena seam.
            let d = min_image(p.0 - pos.0);
            hall.center = pos.0 + d.normalize_or(Vec2::Y) * d.length().clamp(144., 640.);
        }
        hall.aim = min_image(p.0 - hall.center);
    }
    hall.spoke = min_image(pos.0 - hall.center);
    if n % PERIOD != FIRE {
        return;
    }
    hall.fired += 1;
    // Independent writes. No damage to a phased ship or a friendly.
    for (e, _, p, shield, phased) in enemies {
        if phased || !in_volley(hall.spoke, hall.aim, min_image(p.0 - hall.center)) {
            continue;
        }
        let damage = (DAMAGE * shield.map_or(1., |s| s.damage_factor)).round() as i32;
        if let Ok(mut crew) = crews.get_mut(e) {
            crew.current = (crew.current - damage.max(0)).max(0);
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Prism {
    #[uniform(0)]
    circle: Vec4,
    #[uniform(1)]
    target_time: Vec4,
    #[uniform(2)]
    phase: Vec4,
}
impl Material2d for Prism {
    fn fragment_shader() -> ShaderRef {
        "shaders/hall_of_mirrors.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Resource, Default)]
struct Mirrors {
    layer: Option<(Entity, Handle<Prism>)>,
    prompt: Option<Entity>,
    copies: Vec<Entity>,
    sounds: std::collections::VecDeque<(Entity, u64, u32)>,
}

type Reflectors = Or<(With<Ship>, With<Asteroid>, With<Planet>, With<Projectile>)>;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: ResMut<Mirrors>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Prism>>,
    assets: Res<AssetServer>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    sprites: Query<
        (Entity, &Position, &Sprite, &Transform, &Visibility),
        (Reflectors, Without<Invisible>),
    >,
) {
    let Some((origin, radius)) = state.mirror_frame() else {
        if let Some((e, _)) = fx.layer.take() {
            commands.entity(e).try_despawn();
        }
        if let Some(e) = fx.prompt.take() {
            commands.entity(e).try_despawn();
        }
        for e in fx.copies.drain(..) {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let Some((owner, start)) = state.key() else {
        return;
    };
    let h = &state.hall;
    let center = render_pos(
        origin,
        camera.single().ok().map(|t| t.translation.truncate()),
    );
    let time = render_phase_t(&state, &clock);
    let breaking = state.phase == MirrorShatter;
    let scatter = if breaking { time / SHATTER } else { 0. };
    let cycle = if breaking {
        0.
    } else {
        time - (state.phase_ticks / PERIOD) as f32 * PERIOD as f32 * DT
    };
    let (_, mat) = fx.layer.get_or_insert_with(|| {
        let mat = mats.add(Prism::default());
        (screen::spawn(&mut commands, &meshes, mat.clone()), mat)
    });
    if let Some(m) = mats.get_mut(&*mat) {
        m.circle = Vec4::new(center.x, center.y, h.spoke.x, h.spoke.y);
        m.target_time = Vec4::new(h.aim.x, h.aim.y, time, cycle);
        m.phase = Vec4::new(
            FIRE as f32 * DT,
            scatter,
            breaking as u8 as f32,
            h.interrupted as u8 as f32,
        );
    }
    if !breaking && h.fired > 0 {
        let key = (owner, start, h.fired);
        if !fx.sounds.contains(&key) {
            fx.sounds.push_back(key);
            if fx.sounds.len() > 24 {
                fx.sounds.pop_front();
            }
            commands.spawn((
                AudioPlayer::<AudioSource>(assets.load("ultimate/ilwav_snap.wav")),
                PlaybackSettings::DESPAWN,
            ));
        }
    }
    let prompt = *fx.prompt.get_or_insert_with(|| {
        commands
            .spawn((
                Text::new(""),
                Visibility::Hidden, // on-screen instruction text disabled (owner request)
                TextFont {
                    font_size: 18.,
                    ..default()
                },
                TextShadow::default(),
                TextLayout::new_with_justify(Justify::Center),
                Node {
                    position_type: PositionType::Absolute,
                    bottom: px(6.0),
                    width: percent(100),
                    ..default()
                },
                GlobalZIndex(2),
            ))
            .id()
    });
    commands.entity(prompt).insert(Text::new(if !breaking {
        "SHOOT THE GOLDEN GLINT"
    } else if h.interrupted {
        "ILLUSION BROKEN"
    } else {
        ""
    }));

    // Alternate rotations and true reflections about the bisectors
    // between Hunters. The faint copies of scenery and moving shots
    // have no physics or gameplay components. Never reflect cloaks.
    let mut used = 0;
    let axis = h.spoke.to_angle();
    for (entity, pos, sprite, tf, vis) in &sprites {
        if *vis == Visibility::Hidden || sprite.color.alpha() < 0.5 {
            continue;
        }
        let real = entity == owner;
        let offset = min_image(pos.0 - origin);
        if !real && (offset.length() < 65. || offset.length() > radius * 2.2 || used >= 224) {
            continue;
        }
        for i in 1..8 {
            let flip = i % 2 == 1;
            let angle = i as f32 * FRAC_PI_4;
            let (v, turn) = if flip {
                let rot = angle + 2. * axis;
                (
                    Vec2::from_angle(rot).rotate(Vec2::new(offset.x, -offset.y)),
                    Quat::from_rotation_z(rot) * tf.rotation.inverse(),
                )
            } else {
                (
                    Vec2::from_angle(angle).rotate(offset),
                    Quat::from_rotation_z(angle) * tf.rotation,
                )
            };
            let mut image = sprite.clone();
            image.flip_y ^= flip;
            image.color = if real {
                sprite.color.with_alpha(1. - scatter)
            } else {
                Color::srgba(0.40, 0.77, 1., 0.19 * (1. - scatter))
            };
            let at = center + v * (1. + scatter * scatter * 0.72);
            let transform = Transform {
                translation: at.extend(if real { 0.51 } else { 0.09 }),
                rotation: turn,
                scale: tf.scale * (1. - scatter * 0.8),
            };
            if used == fx.copies.len() {
                fx.copies.push(commands.spawn_empty().id());
            }
            commands.entity(fx.copies[used]).insert((image, transform));
            used += 1;
        }
    }
    for e in fx.copies.drain(used..) {
        commands.entity(e).try_despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converging_beams_hit_once_and_leave_gaps() {
        let v = Vec2::X * 320.;
        assert!(in_volley(v, Vec2::ZERO, Vec2::ZERO));
        assert!(in_volley(v, Vec2::ZERO, Vec2::Y * 220.));
        assert!(!in_volley(
            v,
            Vec2::ZERO,
            Vec2::from_angle(FRAC_PI_4 * 0.5) * 200.
        ));
        assert!(!in_volley(v, Vec2::ZERO, v * 1.2));
    }
}
