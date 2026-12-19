//! Ice Age: lock a bearing, sweep a finite arc, then shatter one captive.
//! All of Ice lives in the rollback snapshot of UltimateState.
use super::{UltimatePhase::*, *};
use crate::input::{SlotInputs, INPUT_FIRE};
use crate::physics::min_image;
use crate::ship::{hostile, ShieldActive};

const RANGE: f32 = 980.0;
const ARC: f32 = 0.78;
const BREAK: u32 = 40;
const DAMAGE: i32 = 8;

#[derive(Debug, Clone, Default)]
pub(super) struct Ice {
    bearing: f32,
    victim: Option<Entity>,
    cracks: u32,
    burst_at: Option<Vec2>,
    burst_tick: u32,
}

pub(super) fn build(app: &mut App) {
    app.add_plugins(Material2dPlugin::<Frost>::default())
        .init_resource::<IceFx>()
        .add_systems(Update, draw.after(sync_ultimate_fx));
    app.add_systems(
        FixedUpdate,
        tick.after(crate::ship::apply_player_input)
            .after(crate::detcheck::scripted_inputs)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    );
}

fn direction(bearing: f32, fraction: f32) -> Vec2 {
    Vec2::from_angle(bearing + ARC * (2.0 * fraction - 1.0))
}

fn touches(offset: Vec2, dir: Vec2) -> bool {
    (0.0..=RANGE).contains(&offset.dot(dir)) && offset.perp_dot(dir).abs() <= 44.0
}

fn tick(
    mut state: ResMut<UltimateState>,
    inputs: Res<SlotInputs>,
    ships: Query<(Entity, &Ship, &Position, &Rotation, Option<&ShieldActive>)>,
    mut velocities: Query<&mut LinearVelocity>,
    mut crew: Query<&mut Crew>,
) {
    if state.variant != UltimateVariant::Archon {
        return;
    }
    let Some(owner) = state.player_entity else {
        return;
    };
    let Ok((_, me, pos, rot, _)) = ships.get(owner) else {
        return;
    };
    let phase = state.phase;
    let n = state.phase_ticks;
    let ice = &mut state.ice;
    if (phase == IceAim && n == 0) || (phase == IceSweep && ice.victim.is_none()) {
        let dir = direction(ice.bearing, n as f32 / phase_total_ticks(IceSweep) as f32);
        // Only a single target, with the same stable ordering as Ring of Fire.
        let nearest = ships
            .iter()
            .filter(|(_, s, ..)| hostile(s.player_slot, me.player_slot))
            .map(|(e, s, p, _, shield)| (e, s.player_slot, min_image(p.0 - pos.0), shield))
            .filter(|(_, _, d, shield)| {
                phase == IceAim
                    || (touches(*d, dir) && shield.is_none_or(|s| s.damage_factor > 0.0))
            })
            .min_by_key(|(_, slot, d, _)| {
                (
                    d.length_squared().to_bits(),
                    *slot,
                    crate::rng::ship_key(*slot, *d),
                )
            });
        if phase == IceAim {
            let aim = nearest.map(|v| v.2).unwrap_or(Vec2::new(-rot.sin, rot.cos));
            ice.bearing = aim.y.atan2(aim.x);
        } else {
            ice.victim = nearest.map(|v| v.0);
        }
    }
    let Some(victim) = ice.victim else { return };
    if ice.cracks >= BREAK {
        return;
    }
    let Ok((_, target, p, _, shield)) = ships.get(victim) else {
        return;
    };
    if matches!(phase, IceSweep | IceBind) {
        // Read the button, not successful shots: even an empty battery can escape.
        if inputs.pressed(target.player_slot, INPUT_FIRE) {
            ice.cracks += 1;
            if ice.cracks == BREAK {
                ice.burst_at = Some(p.0);
                ice.burst_tick = elapsed(phase, n);
                return;
            }
        }
        if let Ok(mut v) = velocities.get_mut(victim) {
            v.0 *= 0.82;
        }
    } else if phase == IceBurst && n == 0 {
        ice.burst_at = Some(p.0);
        ice.burst_tick = elapsed(phase, n);
        let damage = (DAMAGE as f32 * shield.map_or(1.0, |s| s.damage_factor)).round() as i32;
        if let Ok(mut c) = crew.get_mut(victim) {
            c.current = (c.current - damage.max(0)).max(0);
        }
    }
}

fn elapsed(phase: UltimatePhase, n: u32) -> u32 {
    let mut total = n;
    for p in [IceAim, IceSweep, IceBind, IceBurst] {
        if p == phase {
            break;
        }
        total += phase_total_ticks(p);
    }
    total
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Frost {
    #[uniform(0)]
    beam: Vec4, // origin and unit direction
    #[uniform(1)]
    ice: Vec4, // centre, crack fraction, seconds since burst (-1 while bound)
    #[uniform(2)]
    params: Vec4, // clock, frost opacity, ray length, phase
}

impl Material2d for Frost {
    fn fragment_shader() -> ShaderRef {
        "shaders/ice_age.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Resource, Default)]
struct IceFx {
    layer: Option<(Entity, Handle<Frost>)>,
    hint: Option<Entity>,
    played: std::collections::VecDeque<(Entity, u64)>,
}

#[allow(clippy::too_many_arguments)]
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut fx: ResMut<IceFx>,
    mut commands: Commands,
    meshes: Res<UltimateMeshes>,
    mut materials: ResMut<Assets<Frost>>,
    assets: Res<AssetServer>,
    ships: Query<&Position, With<Ship>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    let stage = match state.phase {
        IceAim => 1.0,
        IceSweep => 2.0,
        IceBind => 3.0,
        IceBurst => 4.0,
        _ => 0.0,
    };
    let owner = state
        .key()
        .filter(|_| stage > 0.0)
        .and_then(|key| ships.get(key.0).ok().map(|p| (key, p.0)));
    let Some((key, pos)) = owner else {
        if let Some((e, _)) = fx.layer.take() {
            commands.entity(e).try_despawn();
        }
        if let Some(e) = fx.hint.take() {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let origin = render_pos(pos, focus);
    let ice = &state.ice;
    let t = render_phase_t(&state, &clock);
    let now = elapsed(state.phase, 0) as f32 * DT + t;
    let dir = direction(
        ice.bearing,
        if state.phase == IceSweep {
            t / phase_total_s(IceSweep)
        } else {
            0.0
        },
    );
    let mut opacity = match state.phase {
        IceAim => 0.55 * t / phase_total_s(IceAim),
        IceSweep => 0.55 + 0.45 * t,
        IceBind => 1.0,
        _ => 1.0 - t / phase_total_s(IceBurst),
    };
    let mut shell = Vec4::new(0.0, 0.0, 0.0, -2.0);
    if let Some(p) = ice.burst_at {
        let age = (now - ice.burst_tick as f32 * DT).max(0.0);
        shell = render_pos(p, focus).extend(1.0).extend(age);
        if ice.cracks == BREAK {
            opacity *= (1.0 - age * 2.0).max(0.0);
        }
        if !fx.played.contains(&key) {
            fx.played.push_back(key);
            if fx.played.len() > 16 {
                fx.played.pop_front();
            }
            commands.spawn((
                AudioPlayer::<AudioSource>(assets.load("ultimate/shosc_shatter.wav")),
                PlaybackSettings::DESPAWN,
            ));
        }
    } else if let Some(p) = ice.victim.and_then(|e| ships.get(e).ok()) {
        let at = render_pos(p.0, focus);
        shell = at.extend(ice.cracks as f32 / BREAK as f32).extend(-1.0);
        let hint = *fx.hint.get_or_insert_with(|| {
            commands
                .spawn((
                    Text2d::new("HOLD FIRE TO BREAK FREE"),
                    Visibility::Hidden, // on-screen instruction text disabled (owner request)
                    TextFont {
                        font_size: 17.0,
                        ..default()
                    },
                    TextColor(Color::srgb(0.8, 1.0, 1.0)),
                    bevy::sprite::Text2dShadow::default(),
                ))
                .id()
        });
        commands.entity(hint).insert(Transform::from_translation(
            (at - Vec2::Y * 98.0).extend(82.0),
        ));
    }
    if shell.w != -1.0 {
        if let Some(e) = fx.hint.take() {
            commands.entity(e).try_despawn();
        }
    }
    let (_, handle) = fx.layer.get_or_insert_with(|| {
        let h = materials.add(Frost::default());
        (screen::spawn(&mut commands, &meshes, h.clone()), h)
    });
    if let Some(m) = materials.get_mut(&*handle) {
        m.beam = Vec4::new(origin.x, origin.y, dir.x, dir.y);
        m.ice = shell;
        m.params = Vec4::new(now, opacity, RANGE, stage);
    }
}
