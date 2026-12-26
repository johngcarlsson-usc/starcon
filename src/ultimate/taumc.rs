//! Armada. The station needs a clear sightline for each salvo. Once
//! launched, missiles follow committed curves. All flight data lives
//! inside UltimateState, so rewinding also restores intercepted missiles.
use super::{
    UltimatePhase::{ArmadaDeploy, ArmadaLaunch},
    *,
};
use crate::physics::min_image;
use crate::ship::{hostile, Asteroid, Planet, Projectile, ShieldActive};

pub(super) const DEPLOY: f32 = 64. * DT;
const GAP: u32 = 18;
const FLIGHT: u32 = 68;
pub(super) const LAUNCH: f32 = (2 * GAP + FLIGHT + 32) as f32 * DT;
const RANGE: f32 = 840.;
const LOCK: u32 = 20;
const WINGS: usize = 8;

#[derive(Clone, Debug)]
struct Flight {
    wave: u32,
    path: [Vec2; 4],
    end: Option<(u32, bool)>,
}
impl Flight {
    fn new(origin: Vec2, aim: Vec2, wing: usize, wave: u32) -> Self {
        // Match the eight radially folded panels and three ports in armada.wgsl.
        let angle = wing as f32 * std::f32::consts::FRAC_PI_4;
        let dir = Vec2::from_angle(angle);
        let port = dir * (86. + wave as f32 * 24.);
        let twist = if wave == 1 { -1. } else { 1. };
        let side = dir.perp() * twist;
        let delta = min_image(aim - origin);
        Self {
            wave,
            path: [
                origin + port,
                origin + dir * 303. + side * 138.,
                origin + delta * 0.65 + dir * 144. + side * 135.,
                origin + delta + dir * 15.,
            ],
            end: None,
        }
    }
    fn at(&self, n: f32) -> Vec2 {
        let t = ((n - self.wave as f32 * GAP as f32) / FLIGHT as f32).clamp(0., 1.);
        let [a, b, c, d] = self.path;
        let m = b.lerp(c, t);
        a.lerp(b, t).lerp(m, t).lerp(m.lerp(c.lerp(d, t), t), t)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Armada {
    origin: Vec2,
    target: Option<Entity>,
    aim: Vec2,
    clear: u32,
    obscured: bool,
    stopped: u32,
    flights: Vec<Flight>,
}

impl UltimateState {
    pub(crate) fn armada_frame(&self) -> Option<(Vec2, f32)> {
        matches!(self.phase, ArmadaDeploy | ArmadaLaunch).then_some((self.armada.origin, 155.))
    }
    pub(crate) fn armada_stats(&self) -> (usize, u32, bool) {
        (
            self.armada.flights.len(),
            self.armada.stopped,
            self.armada.obscured,
        )
    }
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick.after(crate::ship::apply_player_input)
            .after(crate::ship::handle_projectile_hits)
            .after(crate::twl::TwlSimSet)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_plugins((
        Material2dPlugin::<Station>::default(),
        Material2dPlugin::<Missile>::default(),
    ))
    .init_resource::<ArmadaFx>()
    .add_systems(Update, draw.after(sync_ultimate_fx));
}

fn crosses(ray: Vec2, p: Vec2, r: f32) -> bool {
    let t = (p.dot(ray) / ray.length_squared().max(0.0001)).clamp(0., 1.);
    p.distance_squared(ray * t) <= r * r
}

#[allow(clippy::too_many_arguments)]
fn tick(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    ships: Query<(
        Entity,
        &Ship,
        &Position,
        Option<&ShieldActive>,
        Has<ColliderDisabled>,
        Has<crate::ship::Invisible>,
    )>,
    rocks: Query<(&Position, &Asteroid)>,
    planets: Query<(&Position, &Planet)>,
    shots: Query<(Entity, &Position, &Projectile)>,
    mut crews: Query<&mut Crew>,
    mut velocities: Query<&mut LinearVelocity>,
) {
    if !matches!(state.phase, ArmadaDeploy | ArmadaLaunch) {
        return;
    }
    let firing = state.phase == ArmadaLaunch;
    let n = state.phase_ticks;
    let Some((owner, me, pos, ..)) = state.player_entity.and_then(|e| ships.get(e).ok()) else {
        return;
    };
    if let Ok(mut v) = velocities.get_mut(owner) {
        v.0 = Vec2::ZERO;
    }
    let arm = &mut state.armada;
    if !firing && n == 0 {
        let target = ships
            .iter()
            .filter(|(_, s, _, _, phase, hidden)| {
                hostile(me.player_slot, s.player_slot) && !*phase && !*hidden
            })
            .min_by_key(|(_, s, p, ..)| {
                (
                    min_image(p.0 - pos.0).length_squared().to_bits(),
                    s.player_slot,
                    crate::rng::pos_key(p.0),
                )
            })
            .map(|x| x.0);
        *arm = Armada {
            target,
            ..default()
        };
    }
    arm.origin = pos.0;
    let victim = arm.target.and_then(|e| ships.get(e).ok());
    let blocked = |from: Vec2, ray: Vec2| {
        rocks
            .iter()
            .any(|(p, r)| crosses(ray, min_image(p.0 - from), r.radius))
            || planets
                .iter()
                .any(|(p, r)| crosses(ray, min_image(p.0 - from), r.radius))
    };
    if let Some((_, _, p, _, false, false)) = victim {
        arm.aim = p.0;
        let delta = min_image(p.0 - pos.0);
        arm.obscured = delta.length_squared() > RANGE * RANGE || blocked(pos.0, delta);
    } else {
        arm.obscured = true;
    }
    arm.clear = if arm.obscured {
        0
    } else {
        (arm.clear + 1).min(LOCK)
    };
    if !firing {
        return;
    }
    if n <= 2 * GAP && n % GAP == 0 && arm.clear == LOCK {
        for wing in 0..WINGS {
            arm.flights.push(Flight::new(pos.0, arm.aim, wing, n / GAP));
        }
    }
    // Resolve cover before point defence. All shots hitting this tick see
    // the same missiles. Union their blast zones before changing any flight.
    for f in &mut arm.flights {
        if f.end.is_some() {
            continue;
        }
        let a = f.at(n as f32 - 1.);
        if blocked(a, f.at(n as f32) - a) {
            f.end = Some((n, true));
        }
    }
    let mut blasts = Vec::new();
    for (shot, p, proj) in &shots {
        if proj.damage <= 0 {
            continue;
        }
        let Ok((_, s, ..)) = ships.get(proj.owner) else {
            continue;
        };
        if !hostile(me.player_slot, s.player_slot) {
            continue;
        }
        if arm.flights.iter().any(|f| {
            f.end.is_none() && min_image(p.0 - f.at(n as f32)).length_squared() <= 42. * 42.
        }) {
            blasts.push(p.0);
            commands.entity(shot).sim_despawn();
        }
    }
    let mut impacts = 0;
    for f in &mut arm.flights {
        if f.end.is_some() {
            continue;
        }
        let at = f.at(n as f32);
        if blasts
            .iter()
            .any(|p| min_image(*p - at).length_squared() <= 100. * 100.)
        {
            f.end = Some((n, true));
            arm.stopped += 1;
        } else if n == f.wave * GAP + FLIGHT {
            f.end = Some((n, false));
            if let Some((_, _, p, _, false, _)) = victim {
                if min_image(at - p.0).length_squared() <= 35. * 35. {
                    impacts += 1;
                }
            }
        }
    }
    // Eight overlapping blasts share four damage per wave. A single
    // surviving missile still matters. Shields apply to the combined hit.
    if let Some((e, _, _, shield, ..)) = victim {
        if impacts > 0 {
            let damage = (((impacts + 1) / 2) as f32
                * shield.map_or(1., |s| s.damage_factor.max(0.)))
            .round() as i32;
            if let Ok(mut c) = crews.get_mut(e) {
                c.current = (c.current - damage).max(0);
            }
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Station {
    #[uniform(0)]
    hub: Vec4,
    #[uniform(1)]
    mark: Vec4,
    #[uniform(2)]
    ports: Vec4,
}
impl Material2d for Station {
    fn fragment_shader() -> ShaderRef {
        "shaders/armada.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Missile {
    #[uniform(0)]
    trail: Vec4,
    #[uniform(1)]
    plume: Vec4,
    #[uniform(2)]
    burst: Vec4,
}
impl Material2d for Missile {
    fn fragment_shader() -> ShaderRef {
        "shaders/armada_missile.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Resource, Default)]
struct ArmadaFx {
    station: Option<(Entity, Handle<Station>)>,
    missiles: Vec<(Entity, Handle<Missile>)>,
    prompt: Option<Entity>,
    played: std::collections::VecDeque<(Entity, u64, u32)>,
}

#[allow(clippy::too_many_arguments)]
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: ResMut<ArmadaFx>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Station>>,
    mut missiles: ResMut<Assets<Missile>>,
    assets: Res<AssetServer>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    let Some((origin, _)) = state.armada_frame() else {
        if let Some((e, _)) = fx.station.take() {
            commands.entity(e).try_despawn();
        }
        for (e, _) in fx.missiles.drain(..) {
            commands.entity(e).try_despawn();
        }
        if let Some(e) = fx.prompt.take() {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let focus = camera.single().ok().map(|t| t.translation.truncate());
    let center = render_pos(origin, focus);
    let t = render_phase_t(&state, &clock);
    let arm = &state.armada;
    let n = if state.phase == ArmadaLaunch {
        t / DT
    } else {
        (t - DEPLOY) / DT
    };
    let (_, h) = fx.station.get_or_insert_with(|| {
        let h = mats.add(Station::default());
        (screen::behind_ships(&mut commands, &meshes, h.clone()), h)
    });
    if let Some(m) = mats.get_mut(&*h) {
        m.hub = Vec4::new(center.x, center.y, n, LAUNCH / DT);
        let target = render_pos(arm.aim, focus);
        m.mark = Vec4::new(
            target.x,
            target.y,
            arm.clear as f32 / LOCK as f32,
            arm.obscured as u8 as f32,
        );
        m.ports = Vec4::splat(-1.);
        for f in &arm.flights {
            m.ports[f.wave as usize] = n - (f.wave * GAP) as f32;
        }
    }
    if n <= 2. * GAP as f32 {
        let label = *fx.prompt.get_or_insert_with(|| {
            commands
                .spawn((
                    Text::new(""),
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
                .id()
        });
        commands.entity(label).insert(Text::new(if arm.obscured {
            "LOCK LOST"
        } else {
            "TAKE COVER   /   SHOOT THE MISSILES"
        }));
    } else if let Some(e) = fx.prompt.take() {
        commands.entity(e).try_despawn();
    }
    if let Some((ship, start)) = state.key() {
        for f in arm.flights.iter().step_by(WINGS) {
            let key = (ship, start, f.wave);
            if !fx.played.contains(&key) {
                fx.played.push_back(key);
                if fx.played.len() > 32 {
                    fx.played.pop_front();
                }
                commands.spawn((
                    AudioPlayer::<AudioSource>(assets.load("ultimate/supbl_volley.wav")),
                    PlaybackSettings::DESPAWN,
                ));
            }
        }
    }
    let mut used = 0;
    for f in &arm.flights {
        let end = f.end.map_or(n, |(tick, _)| tick as f32);
        let elapsed = n - end;
        if elapsed > 19. {
            continue;
        }
        let tip = f.at(end);
        let at = render_pos(tip, focus);
        if fx.missiles.len() == used {
            let h = missiles.add(Missile::default());
            let e = commands
                .spawn((
                    Mesh2d(meshes.quad.clone()),
                    MeshMaterial2d(h.clone()),
                    Transform::default(),
                ))
                .id();
            fx.missiles.push((e, h));
        }
        let (e, h) = &fx.missiles[used];
        used += 1;
        let a = f.at(end - 4.) - tip;
        let b = f.at(end - 8.) - tip;
        let c = f.at(end - 12.) - tip;
        let size = c.length().max(78.) + 35.;
        commands.entity(*e).insert(
            Transform::from_translation(at.extend(1.2)).with_scale(Vec3::new(
                2. * size,
                2. * size,
                1.,
            )),
        );
        if let Some(m) = missiles.get_mut(h) {
            m.trail = Vec4::new(a.x, a.y, b.x, b.y);
            m.plume = Vec4::new(c.x, c.y, size, f.wave as f32);
            m.burst = Vec4::new(
                elapsed / 19.,
                f.end.is_some() as u8 as f32,
                f.end.is_some_and(|(_, hit)| hit) as u8 as f32,
                n - f.wave as f32 * GAP as f32,
            );
        }
    }
    for (e, _) in fx.missiles.drain(used..) {
        commands.entity(e).try_despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_must_be_on_the_sightline() {
        let ray = Vec2::Y * 500.;
        assert!(crosses(ray, Vec2::new(20., 200.), 22.));
        assert!(!crosses(ray, Vec2::new(24., 200.), 22.));
        assert!(!crosses(ray, Vec2::new(0., 550.), 22.));
    }
    #[test]
    fn every_port_has_a_distinct_path_and_fixed_endpoint() {
        for i in 0..WINGS {
            for wave in 0..3 {
                let aim = Vec2::Y * 450.;
                let f = Flight::new(Vec2::ZERO, aim, i, wave);
                assert!((f.at(0.).length() - (86. + 24. * wave as f32)).abs() < 0.01);
                assert!((f.at(150.).distance(aim) - 15.).abs() < 0.01);
            }
        }
    }
}
