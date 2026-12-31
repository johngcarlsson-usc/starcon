//! Liquid Metal. The rollback snapshot only needs the frame, cut mask
//! and impact tick. Both the shader and the sim use the same capsules.
use super::{
    UltimatePhase::{MercuryFlow, MercurySplash},
    *,
};
use crate::physics::min_image;
use crate::ship::{Projectile, ShieldActive, hostile};

pub(super) const FLOW: f32 = 176. * DT;
pub(super) const SPLASH: f32 = 32. * DT;
const WIDTH: f32 = 24.;
const N: usize = 32;

#[derive(Clone, Debug, Default)]
pub(super) struct River {
    center: Option<Vec2>,
    axis: Vec2,
    cut: u32,
    stop: Option<u32>,
}

impl UltimateState {
    pub(crate) fn metal_frame(&self) -> Option<(Vec2, f32)> {
        if !matches!(self.phase, MercuryFlow | MercurySplash) {
            return None;
        }
        Some((self.metal.center?, 245.))
    }
    pub(crate) fn metal_cuts(&self) -> u32 {
        self.metal.cut.count_ones()
    }
}
pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick.before(crate::ship::handle_projectile_hits)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_plugins(Material2dPlugin::<Chrome>::default())
    .init_resource::<MetalFx>()
    .add_systems(Update, draw.after(sync_ultimate_fx));
}

impl River {
    fn path(&self, n: f32) -> [Vec2; N + 1] {
        // Spread outwards from the near side, then wind inwards. The
        // opening stays opposite the caster, even across an arena seam.
        let span = (n / 44.).min(1.);
        let pull = ((n - 44.) / 130.).clamp(0., 1.);
        std::array::from_fn(|i| {
            let u = (i as f32 / N as f32 - 0.5) * span;
            let a = u * 5.05;
            let r = (221. - 104. * u + 7. * (a * 3. - n * 0.09).sin()) * (1. - pull * pull);
            self.axis.rotate(Vec2::from_angle(a)) * r
        })
    }
    fn contact(&self, path: &[Vec2; N + 1], p: Vec2) -> Option<usize> {
        path.windows(2)
            .enumerate()
            .filter(|(i, _)| self.cut & (1 << i) == 0)
            .filter_map(|(i, s)| {
                let v = s[1] - s[0];
                let d = p - s[0];
                let t = (v.dot(d) / v.length_squared().max(0.0001)).clamp(0., 1.);
                let dist = (d - t * v).length_squared();
                (dist <= WIDTH * WIDTH).then_some((i, dist))
            })
            .min_by_key(|(i, d)| (d.to_bits(), *i))
            .map(|(i, _)| i)
    }
    fn pierce(&mut self, i: usize) {
        for k in i.saturating_sub(4)..=(i + 4).min(N - 1) {
            self.cut |= 1 << k;
        }
    }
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
) {
    if state.phase != MercuryFlow {
        return;
    }
    let Some((_, me, pos, ..)) = state.player_entity.and_then(|e| ships.get(e).ok()) else {
        return;
    };
    let enemies = ships
        .iter()
        .filter(|(_, s, ..)| hostile(me.player_slot, s.player_slot));
    let n = state.phase_ticks;
    let river = &mut state.metal;
    if n == 0 {
        let Some((_, _, p, ..)) = enemies.clone().min_by_key(|(_, s, p, ..)| {
            (
                min_image(p.0 - pos.0).length_squared().to_bits(),
                s.player_slot,
                crate::rng::pos_key(p.0),
            )
        }) else {
            return;
        };
        *river = River {
            center: Some(p.0),
            axis: min_image(pos.0 - p.0).normalize_or(Vec2::NEG_Y),
            ..default()
        };
    }
    let Some(center) = river.center else { return };
    let path = river.path(n as f32);
    // Decide simultaneous impacts against the same surface. Union the cuts
    // before testing ships, so a last-tick shot can save its pilot.
    let mut cuts = Vec::new();
    for (e, p, shot) in &shots {
        if shot.damage <= 0 {
            continue;
        }
        let Ok((_, s, ..)) = ships.get(shot.owner) else {
            continue;
        };
        if hostile(me.player_slot, s.player_slot) {
            if let Some(i) = river.contact(&path, min_image(p.0 - center)) {
                cuts.push((i, e));
            }
        }
    }
    cuts.sort_by_key(|(i, _)| *i);
    for (i, e) in cuts {
        river.pierce(i);
        commands.entity(e).sim_despawn();
    }
    let mut hit = false;
    for (e, _, p, shield, phased) in enemies {
        if phased || river.contact(&path, min_image(p.0 - center)).is_none() {
            continue;
        }
        if let Ok(mut c) = crews.get_mut(e) {
            let dmg = (10. * shield.map_or(1., |s| s.damage_factor.max(0.))).round() as i32;
            c.current = (c.current - dmg).max(0);
            hit = true;
        }
    }
    if hit {
        river.stop = Some(n);
        state.set_phase(MercurySplash);
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Chrome {
    #[uniform(0)]
    frame: Vec4,
    #[uniform(1)]
    source: Vec4,
    #[uniform(2)]
    lines: [Vec4; N],
}
impl Material2d for Chrome {
    fn fragment_shader() -> ShaderRef {
        "shaders/liquid_metal.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}
#[derive(Resource, Default)]
struct MetalFx {
    layer: Option<(Entity, Handle<Chrome>)>,
    prompt: Option<Entity>,
}

#[allow(clippy::too_many_arguments)]
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: ResMut<MetalFx>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Chrome>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    positions: Query<&Position>,
) {
    let Some((center, _)) = state.metal_frame() else {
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
    let source = state
        .player_entity
        .and_then(|e| positions.get(e).ok())
        .map_or(Vec2::ZERO, |p| min_image(p.0 - center));
    let t = render_phase_t(&state, &clock);
    let river = &state.metal;
    let splash = state.phase == MercurySplash;
    let (n, burst) = if splash {
        (river.stop.unwrap_or(175) as f32, t / SPLASH)
    } else {
        (t / DT, 0.)
    };
    let path = river.path(n);
    let (_, h) = fx.layer.get_or_insert_with(|| {
        let h = mats.add(Chrome::default());
        (screen::spawn(&mut commands, &meshes, h.clone()), h)
    });
    if let Some(m) = mats.get_mut(&*h) {
        m.frame = Vec4::new(at.x, at.y, n * DT, burst);
        m.source = Vec4::new(source.x, source.y, WIDTH, river.stop.is_some() as u8 as f32);
        m.lines = std::array::from_fn(|i| {
            if river.cut & (1 << i) != 0 {
                Vec4::splat(100000.)
            } else {
                Vec4::new(path[i].x, path[i].y, path[i + 1].x, path[i + 1].y)
            }
        });
    }
    if splash {
        if let Some(e) = fx.prompt.take() {
            commands.entity(e).try_despawn();
        }
    } else if fx.prompt.is_none() {
        fx.prompt = Some(
            commands
                .spawn((
                    Text::new("FLY THROUGH THE GAP   /   SHOOT THROUGH THE METAL"),
                    Visibility::Hidden, // on-screen instruction text disabled (owner request)
                    TextFont {
                        font_size: 17.,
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
    fn shoot_a_passage() {
        let mut r = River {
            axis: Vec2::NEG_Y,
            ..default()
        };
        let path = r.path(60.);
        assert!(r.contact(&path, Vec2::Y * 215.).is_none());
        let i = r.contact(&path, path[16]).unwrap();
        r.pierce(i);
        assert!(r.contact(&path, path[16]).is_none());
        assert!(r.contact(&path, path[4]).is_some());
    }
}
