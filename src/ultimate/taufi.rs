//! Hellmouth. One fixed gate, one victim, two linked palms.
//! All gameplay state lives in the rollback snapshot of UltimateState.
use super::{
    UltimatePhase::{HellGrip, HellSnap},
    *,
};
use crate::physics::min_image;
use crate::ship::{hostile, Projectile, ShieldActive};

pub(super) const GRIP: f32 = 160. * DT;
pub(super) const SNAP: f32 = 40. * DT;
const BITE: f32 = 120.;
const REACH: f32 = 345.;
const PALM: f32 = 36.;

#[derive(Clone, Debug, Default)]
pub(super) struct Hell {
    victim: Option<Entity>,
    center: Vec2,
    axis: Vec2,
    released: bool,
    bitten: bool,
}

impl UltimateState {
    pub(crate) fn hell_frame(&self) -> Option<(Vec2, f32)> {
        (matches!(self.phase, HellGrip | HellSnap) && self.hell.victim.is_some())
            .then_some((self.hell.center, 235.))
    }
    pub(crate) fn hell_released(&self) -> bool {
        self.hell.released
    }
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick.after(crate::ship::apply_player_input)
            .after(crate::twl::TwlSimSet)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_plugins(Material2dPlugin::<Inferno>::default())
    .init_resource::<HellFx>()
    .add_systems(Update, draw.after(sync_ultimate_fx));
}

// Keep a clear lane from the victim to the glowing palms even when
// the ship is directly above the pit. Both hands share the same grip.
fn palms(offset: Vec2, axis: Vec2) -> [Vec2; 2] {
    let front = offset - axis * 62.;
    let side = axis.perp() * 31.;
    [front - side, front + side]
}

fn pull(offset: Vec2, v: Vec2) -> Vec2 {
    // Limit the acceleration, never the pilot's own speed. The spring
    // settles near the throat instead of flinging a stationary ship through.
    (-offset * 2.8 - v * 1.75).clamp_length_max(114.) * DT
}

fn tick(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    ships: Query<(
        Entity,
        &Ship,
        &Position,
        Option<&ShieldActive>,
        Has<ColliderDisabled>,
    )>,
    shots: Query<(Entity, &Position, &Projectile)>,
    mut crews: Query<&mut Crew>,
    mut velocities: Query<&mut LinearVelocity>,
) {
    let snap = state.phase == HellSnap;
    let n = state.phase_ticks;
    if state.phase != HellGrip && !(snap && n == 0) {
        return;
    }
    let Some((_, me, pos, ..)) = state.player_entity.and_then(|e| ships.get(e).ok()) else {
        return;
    };
    let hell = &mut state.hell;
    if !snap && n == 0 {
        *hell = Hell::default();
        let Some((e, _, p, ..)) = ships
            .iter()
            .filter(|(_, s, ..)| hostile(me.player_slot, s.player_slot))
            .min_by_key(|(_, s, p, ..)| {
                (
                    min_image(p.0 - pos.0).length_squared().to_bits(),
                    s.player_slot,
                    crate::rng::pos_key(p.0),
                )
            })
        else {
            return;
        };
        let axis = min_image(p.0 - pos.0).normalize_or(Vec2::Y);
        hell.victim = Some(e);
        hell.center = p.0 - axis * 156.;
        hell.axis = axis;
    }
    let Some((e, _, p, shield, phased)) = hell.victim.and_then(|e| ships.get(e).ok()) else {
        return;
    };
    let offset = min_image(p.0 - hell.center);
    if phased || offset.length_squared() > REACH * REACH {
        hell.released = true;
        if !snap {
            state.set_phase(HellSnap);
        }
        return;
    }
    if snap {
        if !hell.released && offset.length_squared() <= BITE * BITE {
            if let Ok(mut crew) = crews.get_mut(e) {
                let dmg = (12. * shield.map_or(1., |s| s.damage_factor.max(0.))).round() as i32;
                crew.current = (crew.current - dmg).max(0);
                hell.bitten = true;
            }
        }
        return;
    }
    let hands = palms(offset, hell.axis);
    // Process every simultaneous hit identically, independent of query order.
    for (shot, at, projectile) in &shots {
        if projectile.damage <= 0 {
            continue;
        }
        let Ok((_, firing, ..)) = ships.get(projectile.owner) else {
            continue;
        };
        if hostile(me.player_slot, firing.player_slot)
            && hands
                .iter()
                .any(|hand| min_image(at.0 - hell.center - *hand).length_squared() <= PALM * PALM)
        {
            commands.entity(shot).sim_despawn();
            hell.released = true;
        }
    }
    if hell.released {
        state.set_phase(HellSnap);
        return;
    }
    if n >= 24 {
        if let Ok(mut v) = velocities.get_mut(e) {
            let dv = pull(offset, v.0);
            v.0 += dv;
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Inferno {
    #[uniform(0)]
    gate: Vec4,
    #[uniform(1)]
    hands: Vec4,
    #[uniform(2)]
    timing: Vec4,
}
impl Material2d for Inferno {
    fn fragment_shader() -> ShaderRef {
        "shaders/hellmouth.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}
#[derive(Resource, Default)]
struct HellFx {
    layer: Option<(Entity, Handle<Inferno>)>,
    prompt: Option<Entity>,
}

#[allow(clippy::too_many_arguments)]
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: ResMut<HellFx>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Inferno>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    positions: Query<&Position>,
) {
    let hell = &state.hell;
    let Some((center, p)) = state
        .hell_frame()
        .and_then(|(c, _)| Some((c, positions.get(hell.victim?).ok()?.0)))
    else {
        if let Some((e, _)) = fx.layer.take() {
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
    let snap = state.phase == HellSnap;
    let [a, b] = palms(min_image(p - center), hell.axis);
    let (_, h) = fx.layer.get_or_insert_with(|| {
        let h = mats.add(Inferno::default());
        (screen::behind_ships(&mut commands, &meshes, h.clone()), h)
    });
    if let Some(m) = mats.get_mut(&*h) {
        m.gate = Vec4::new(at.x, at.y, hell.axis.x, hell.axis.y);
        m.hands = Vec4::new(a.x, a.y, b.x, b.y);
        m.timing = Vec4::new(
            t,
            if snap { 1. } else { 0. },
            hell.released as u8 as f32,
            hell.bitten as u8 as f32,
        );
    }
    if snap {
        if let Some(e) = fx.prompt.take() {
            commands.entity(e).try_despawn();
        }
    } else if fx.prompt.is_none() {
        fx.prompt = Some(
            commands
                .spawn((
                    Text::new("SHOOT THE HANDS   /   FLY AWAY"),
                    Visibility::Hidden, // on-screen instruction text disabled (owner request)
                    TextFont {
                        font_size: 18.,
                        ..default()
                    },
                    TextLayout::new_with_justify(Justify::Center),
                    TextShadow::default(),
                    Node {
                        position_type: PositionType::Absolute,
                        bottom: px(6.),
                        width: percent(100),
                        ..default()
                    },
                    GlobalZIndex(2),
                ))
                .id(),
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pull_brings_a_stationary_ship_inside() {
        let mut p = Vec2::Y * 156.;
        let mut v = Vec2::ZERO;
        for _ in 24..160 {
            v += pull(p, v);
            p += v * DT;
        }
        assert!(p.length() < BITE);
    }
    #[test]
    fn both_palms_can_be_hit_head_on() {
        for axis in [Vec2::Y, Vec2::X, Vec2::new(0.6, 0.8)] {
            let p = axis * 156.;
            for palm in palms(p, axis) {
                assert!(palm.distance(p - axis * 62.) < PALM);
            }
        }
    }
}
