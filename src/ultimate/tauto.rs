//! Eye of the Storm. The wind and single lightning pulse are fixed-tick
//! effects. Cloud texture, electrical arcs and airborne grit are cosmetic.
use super::{
    UltimatePhase::{StormGather, StormStrike},
    *,
};
use crate::physics::min_image;
use crate::ship::{hostile, Asteroid, Planet, ShieldActive};

pub(super) const GATHER: f32 = 160. * DT;
pub(super) const STRIKE: f32 = 36. * DT;
const WIND: f32 = 720.;
const EYE: f32 = 275.;

#[derive(Default, Debug, Clone)]
pub(super) struct Storm {
    center: Vec2,
    // Used for the bolt that persists briefly at the point of impact.
    bolt: Option<Vec2>,
    sheltered: bool,
}

fn shadow(ray: Vec2, offset: Vec2, radius: f32) -> bool {
    let along = offset.dot(ray);
    let len = ray.length_squared();
    along > 0. && along < len && offset.distance_squared(ray * (along / len)) <= radius * radius
}

// Relax toward a spiralling current. Outward thrust can overcome it,
// and velocity outside the storm is untouched.
fn wind(ray: Vec2, velocity: Vec2) -> Vec2 {
    let r = ray.length();
    if r >= WIND || r < 1. {
        return velocity;
    }
    let strength = ((WIND - r) / 140.).min(1.);
    let current = (ray.perp() * 133. - ray * 205.) / r.max(172.);
    velocity + (current - velocity) * (1.6 * DT * strength)
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick.after(crate::ship::apply_player_input)
            .after(crate::twl::TwlSimSet)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_plugins(Material2dPlugin::<Cyclone>::default())
    .add_systems(Update, draw.after(sync_ultimate_fx));
}

fn tick(
    mut state: ResMut<UltimateState>,
    ships: Query<(
        &Ship,
        &Position,
        Option<&ShieldActive>,
        Has<ColliderDisabled>,
    )>,
    rocks: Query<(&Position, &Asteroid)>,
    planets: Query<(&Position, &Planet)>,
    mut bodies: Query<(Entity, &mut LinearVelocity, &mut Crew), With<Ship>>,
) {
    if !matches!(state.phase, StormGather | StormStrike) {
        return;
    }
    let Some(owner) = state.player_entity else {
        return;
    };
    let Ok((me, pos, ..)) = ships.get(owner) else {
        return;
    };
    let impact = state.phase == StormStrike;
    let first = state.phase_ticks == 0;
    if first && !impact {
        state.cyclone = Storm::default();
    }
    let storm = &mut state.cyclone;
    if !impact || first {
        storm.center = pos.0;
    }
    let mut nearest = None;
    for (e, mut v, mut crew) in &mut bodies {
        if e == owner {
            v.0 = Vec2::ZERO;
            continue;
        }
        if impact && !first {
            continue;
        }
        let Ok((ship, p, shield, false)) = ships.get(e) else {
            continue;
        };
        if !hostile(me.player_slot, ship.player_slot) || crew.current <= 0 {
            continue;
        }
        let ray = min_image(p.0 - storm.center);
        let r2 = ray.length_squared();
        if r2 >= WIND * WIND {
            continue;
        }
        // Each obstruction casts a lee away from Torrent. A larger slipstream
        // than the rock itself makes even small pieces useful cover.
        let covered = rocks
            .iter()
            .any(|(p, a)| shadow(ray, min_image(p.0 - storm.center), a.radius + 20.))
            || planets
                .iter()
                .any(|(p, a)| shadow(ray, min_image(p.0 - storm.center), a.radius));
        if !impact {
            if !covered {
                v.0 = wind(ray, v.0);
            }
        } else if !covered && r2 <= EYE * EYE {
            let damage = (12. * shield.map_or(1., |s| s.damage_factor.max(0.))).round() as i32;
            crew.current = (crew.current - damage).max(0);
        } else {
            continue;
        }
        // Independently apply all hits. Only the closest victim supplies
        // the visual cue, selected without depending on ECS iteration order.
        let key = (
            r2.to_bits(),
            ship.player_slot,
            ray.x.to_bits(),
            ray.y.to_bits(),
        );
        if nearest.is_none_or(|k| key < k) {
            nearest = Some(key);
            storm.sheltered = covered;
            if impact {
                storm.bolt = Some(ray);
            }
        }
    }
    if nearest.is_none() {
        storm.sheltered = false;
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Cyclone {
    #[uniform(0)]
    eye: Vec4,
    #[uniform(1)]
    phase: Vec4,
    #[uniform(2)]
    bolt: Vec4,
}
impl Material2d for Cyclone {
    fn fragment_shader() -> ShaderRef {
        "shaders/torrent.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}
#[derive(Default)]
struct Visual {
    layer: Option<(Entity, Handle<Cyclone>, Entity)>,
    message: &'static str,
}
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: Local<Visual>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Cyclone>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    if !matches!(state.phase, StormGather | StormStrike) {
        if let Some((e, _, label)) = fx.layer.take() {
            commands.entity(e).try_despawn();
            commands.entity(label).try_despawn();
        }
        fx.message = "";
        return;
    }
    let storm = &state.cyclone;
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let center = render_pos(storm.center, focus);
    let t = render_phase_t(&state, &clock);
    let strike = state.phase == StormStrike;
    let msg = if strike {
        ""
    } else if storm.sheltered {
        "IN COVER"
    } else {
        "THRUST OUT OF THE RING   /   TAKE COVER"
    };
    let changed = msg != fx.message;
    fx.message = msg;
    let (_, h, label) = fx.layer.get_or_insert_with(|| {
        let h = mats.add(Cyclone::default());
        let prompt = commands
            .spawn((
                Text::new(msg),
                Visibility::Hidden, // on-screen instruction text disabled (owner request)
                TextFont {
                    font_size: 18.,
                    ..default()
                },
                TextShadow::default(),
                TextLayout::new_with_justify(Justify::Center),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    bottom: px(8.),
                    ..default()
                },
                GlobalZIndex(2),
            ))
            .id();
        (
            screen::behind_ships(&mut commands, &meshes, h.clone()),
            h,
            prompt,
        )
    });
    if changed {
        commands.entity(*label).insert(Text::new(msg));
    }
    if let Some(m) = mats.get_mut(&*h) {
        m.eye = Vec4::new(center.x, center.y, EYE, WIND);
        m.phase = if strike {
            Vec4::new(GATHER + t, 1., 1., t / STRIKE)
        } else {
            Vec4::new(t, t / GATHER, 0., 0.)
        };
        let ray = storm.bolt.unwrap_or_default();
        m.bolt = Vec4::new(
            ray.x,
            ray.y,
            storm.bolt.is_some() as u8 as f32,
            storm.sheltered as u8 as f32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_sweeps_a_drifter_inside_but_thrust_escapes() {
        for thrust in [0., 576.] {
            let mut p = Vec2::Y * 450.;
            let mut v = Vec2::ZERO;
            for _ in 0..160 {
                v = wind(p, v + Vec2::Y * thrust * DT).clamp_length_max(230.);
                p += v * DT;
            }
            if thrust == 0. {
                assert!(p.length() < EYE && p.x.abs() > 40.);
            } else {
                assert!(p.length() > WIND);
            }
        }
    }
    #[test]
    fn debris_must_be_between_eye_and_ship() {
        let ray = Vec2::new(0., 240.);
        assert!(shadow(ray, Vec2::new(9., 120.), 10.));
        assert!(!shadow(ray, Vec2::new(11., 120.), 10.));
        assert!(!shadow(ray, Vec2::new(0., 260.), 20.));
        assert!(!shadow(ray, Vec2::new(0., -40.), 20.));
    }
}
