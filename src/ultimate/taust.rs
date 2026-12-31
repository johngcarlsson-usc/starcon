//! Thunderhead. The pilot keeps both launchers. Every attached missile
//! conducts once. The storm lives in UltimateState and each rod's timer
//! in StormMissile, both already snapshotted.
use super::*;
use crate::physics::min_image;
use crate::ship::{Projectile, ShieldActive, StormMissile, hostile};

pub(super) const DURATION: f32 = 5.0;
const HP: i32 = 3;
const CHARGE: u32 = 14;
const FLASH: u32 = 22;
const DAMAGE: f32 = 3.0;

#[derive(Clone, Debug, Default)]
pub(super) struct Storm {
    core: Vec2,
    hp: i32,
    broken: Option<u32>,
    strikes: u32,
    intercepted: u32,
    flashes: Vec<(u32, Vec2)>,
}

impl UltimateState {
    pub(crate) fn storm_stats(&self) -> (u32, bool, u32) {
        (
            self.storm.strikes,
            self.storm.broken.is_some(),
            self.storm.intercepted,
        )
    }
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick.after(crate::ship::handle_storm_latch)
            .before(crate::ship::tick_storm_missiles)
            .before(crate::ship::handle_projectile_hits)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_plugins(Material2dPlugin::<StormLight>::default())
    .init_resource::<StormFx>()
    .add_systems(Update, draw.after(sync_ultimate_fx));
}

// An almost empty missile can still deliver its bolt before it pops.
fn conducts(timer: &mut Option<(u64, u32)>, start: u64, fuel: f32) -> bool {
    if timer.is_none_or(|(k, _)| k != start) {
        *timer = Some((start, 0));
    }
    let (_, age) = timer.as_mut().unwrap();
    if *age >= CHARGE {
        return false;
    }
    *age = if fuel <= DT { CHARGE } else { *age + 1 };
    *age == CHARGE
}

fn tick(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    ships: Query<(&Ship, &Position, &Rotation, Option<&ShieldActive>)>,
    mut rods: Query<(Entity, &Position, &mut StormMissile, &LinearVelocity)>,
    shots: Query<(Entity, &Position, &Projectile)>,
    mut crews: Query<&mut Crew>,
) {
    if state.phase != UltimatePhase::Thunderhead {
        return;
    }
    let Some((owner, start)) = state.key() else {
        return;
    };
    let Ok((me, pos, rot, _)) = ships.get(owner) else {
        return;
    };
    let slot = me.player_slot;
    let n = state.phase_ticks;
    let storm = &mut state.storm;
    if n == 0 {
        storm.core = pos.0 + Vec2::new(-rot.sin, rot.cos) * 106.0;
        storm.hp = HP;
    }
    storm.flashes.retain(|(t, _)| n - *t < FLASH);
    if storm.broken.is_some() {
        return;
    }

    // Process one shot at a time. Core takes priority, then the nearest
    // surviving missile. Commands are deferred until this system ends.
    let mut missiles: Vec<_> = rods
        .iter()
        .filter(|(_, _, m, _)| m.owner_slot == slot)
        .map(|(e, p, m, v)| (e, p.0, m.fuel_s.to_bits(), v.0, m.latched.is_some()))
        .collect();
    missiles.sort_by_key(|(_, p, f, v, l)| {
        (
            p.x.to_bits(),
            p.y.to_bits(),
            *f,
            v.x.to_bits(),
            v.y.to_bits(),
            *l,
        )
    });
    let mut incoming: Vec<_> = shots
        .iter()
        .filter_map(|(e, p, shot)| {
            let (other, ..) = ships.get(shot.owner).ok()?;
            (hostile(slot, other.player_slot) && shot.damage > 0).then_some((
                e,
                p.0,
                shot.damage,
                other.player_slot,
            ))
        })
        .collect();
    incoming.sort_by_key(|(_, p, d, s)| (*s, p.x.to_bits(), p.y.to_bits(), *d));
    for (shot, at, damage, _) in incoming {
        if min_image(at - storm.core).length_squared() <= 32.0 * 32.0 {
            storm.hp = storm.hp.saturating_sub(damage);
            commands.entity(shot).sim_despawn();
            if storm.hp <= 0 {
                storm.broken = Some(n);
                return;
            }
        } else if let Some((i, _)) = missiles
            .iter()
            .enumerate()
            .map(|(i, (_, p, ..))| (i, min_image(at - *p).length_squared()))
            .filter(|(_, d)| *d <= 14.0 * 14.0)
            .min_by_key(|(_, d)| d.to_bits())
        {
            commands.entity(missiles.remove(i).0).sim_despawn();
            commands.entity(shot).sim_despawn();
            storm.intercepted += 1;
        }
    }
    for (e, _, ..) in missiles {
        let Ok((_, _, mut m, _)) = rods.get_mut(e) else {
            continue;
        };
        let Some(target) = m.latched else { continue };
        let Ok((victim, p, _, shield)) = ships.get(target) else {
            continue;
        };
        let fuel = m.fuel_s;
        if !hostile(slot, victim.player_slot) || !conducts(&mut m.conduction, start, fuel) {
            continue;
        }
        let damage = (DAMAGE * shield.map_or(1.0, |s| s.damage_factor)).round() as i32;
        if let Ok(mut crew) = crews.get_mut(target) {
            crew.current = (crew.current - damage.max(0)).max(0);
        }
        storm.strikes += 1;
        storm.flashes.push((n, p.0));
    }
}

// One screen layer for the storm, plus tightly bounded local quads
// for the luminous missile tips and branching discharge paths.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct StormLight {
    #[uniform(0)]
    ends: Vec4,
    #[uniform(1)]
    params: Vec4,
}
impl Material2d for StormLight {
    fn fragment_shader() -> ShaderRef {
        "shaders/thunderhead.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Resource, Default)]
struct StormFx {
    sky: Option<(Entity, Handle<StormLight>)>,
    lights: Vec<(Entity, Handle<StormLight>)>,
    played: std::collections::VecDeque<(Entity, u64, u32)>,
}

#[allow(clippy::too_many_arguments)]
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: ResMut<StormFx>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<StormLight>>,
    assets: Res<AssetServer>,
    ships: Query<&Ship>,
    rods: Query<(&StormMissile, &Position)>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    let storm = &state.storm;
    let n = state.phase_ticks;
    let owner = state.key().filter(|_| {
        state.phase == UltimatePhase::Thunderhead && storm.broken.is_none_or(|b| n < b + 32)
    });
    let Some((owner, start)) = owner else {
        if let Some((e, _)) = fx.sky.take() {
            commands.entity(e).try_despawn();
        }
        for (e, _) in fx.lights.drain(..) {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let focus = camera.single().ok().map(|t| t.translation.truncate());
    let core = render_pos(storm.core, focus);
    let t = render_phase_t(&state, &clock);
    let collapse = storm.broken.map_or(0.0, |b| (n - b + 1) as f32 / 32.0);
    let (_, h) = fx.sky.get_or_insert_with(|| {
        let h = mats.add(StormLight::default());
        (screen::spawn(&mut commands, &meshes, h.clone()), h)
    });
    if let Some(m) = mats.get_mut(&*h) {
        m.ends = Vec4::new(core.x, core.y, storm.hp.max(0) as f32, collapse);
        m.params = Vec4::new(
            0.,
            t,
            (DURATION - t).min(0.35) / 0.35,
            storm.flashes.len() as f32,
        );
    }
    let mut lights = Vec::new();
    if let Ok(me) = ships.get(owner) {
        for (m, p) in &rods {
            if m.owner_slot != me.player_slot || storm.broken.is_some() {
                continue;
            }
            let at = render_pos(p.0, focus);
            let age = m
                .conduction
                .filter(|(k, _)| *k == start)
                .map_or(0, |(_, a)| a);
            if age == CHARGE {
                continue;
            }
            lights.push((at, at, 1., age as f32 / CHARGE as f32));
        }
    }
    for &(tick, at) in &storm.flashes {
        let key = (owner, start, tick);
        if !fx.played.contains(&key) {
            fx.played.push_back(key);
            if fx.played.len() > 32 {
                fx.played.pop_front();
            }
            commands.spawn((
                AudioPlayer::<AudioSource>(assets.load("ultimate/ilwav_snap.wav")),
                PlaybackSettings::DESPAWN,
            ));
        }
        lights.push((
            core,
            render_pos(at, focus),
            2.,
            (n - tick) as f32 / FLASH as f32,
        ));
    }
    let keep = lights.len().min(fx.lights.len());
    for (e, _) in fx.lights.drain(keep..) {
        commands.entity(e).try_despawn();
    }
    for (i, (a, b, mode, age)) in lights.into_iter().enumerate() {
        if i == fx.lights.len() {
            let h = mats.add(StormLight::default());
            let e = commands
                .spawn((Mesh2d(meshes.quad.clone()), MeshMaterial2d(h.clone())))
                .id();
            fx.lights.push((e, h));
        }
        let (e, h) = &fx.lights[i];
        let size = (b - a).abs() + Vec2::splat(if mode == 1. { 120. } else { 340. });
        commands.entity(*e).insert(
            Transform::from_translation(((a + b) * 0.5).extend(81.)).with_scale(size.extend(1.)),
        );
        if let Some(m) = mats.get_mut(h) {
            m.ends = Vec4::new(a.x, a.y, b.x, b.y);
            m.params = Vec4::new(mode, t, age, i as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_bolt_per_latch() {
        let mut rod = None;
        for n in 1..=160 {
            assert_eq!(conducts(&mut rod, 7, 1.0), n == CHARGE);
        }
        assert!(conducts(&mut rod, 8, DT));
        assert!(!conducts(&mut rod, 8, DT));
    }
}
