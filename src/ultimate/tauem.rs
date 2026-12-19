//! Signal Lost. After a 72-tick warning the EMP fires one arena-wide
//! pulse. Neutral pilots coast through. Held controls jam for 144 ticks;
//! each fresh button press or stick deflection buys back 16 ticks.
//! The attacker can fly and shoot. No direct damage or forced movement.
//! Receivers are part of UltimateState, reset with the cinematic. The
//! CRT, colour separation and prompts only sample the current state.
use super::{
    render_phase_t, render_pos, screen, sync_ultimate_fx, UltRenderClock, UltimateMeshes,
    UltimatePhase::{SignalPulse, SignalWarn},
    UltimateState, DT,
};
use crate::input::{PlayerInput, SlotInputs, INPUT_ABSOLUTE};
use crate::ship::{hostile, Ship};
use avian2d::prelude::Position;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dPlugin};

pub(super) const WARN_S: f32 = 72.0 * DT;
const JAM: u32 = 144;
pub(super) const PULSE_S: f32 = (JAM + 16) as f32 * DT;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SignalFilter;

pub(super) fn build(app: &mut App) {
    app.add_plugins(Material2dPlugin::<Crt>::default())
        .init_resource::<SignalFx>()
        .add_systems(
            FixedUpdate,
            pulse
                .in_set(SignalFilter)
                .after(crate::input::SlotInputProducerSet)
                .after(crate::ai_policy::tick_trained_pilots)
                .before(crate::ship::apply_player_input)
                .before(crate::twl::TwlSimSet)
                .run_if(in_state(crate::AppState::InMatch))
                .run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(Update, draw.after(sync_ultimate_fx));
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Receiver {
    remaining: u32,
    last: u8,
}

// Absolute aim is a mode, not a button. Reuse its bit for a deflected
// stick. Detect edges from raw samples, not the suppressed output.
fn controls(p: PlayerInput) -> u8 {
    let stick = p.turn != 0 || (p.pressed(INPUT_ABSOLUTE) && (p.aim_x != 0 || p.aim_y != 0));
    (p.buttons & !INPUT_ABSOLUTE) | if stick { INPUT_ABSOLUTE } else { 0 }
}

impl Receiver {
    fn sample(&mut self, first: bool, held: u8) {
        if first {
            self.remaining = if held != 0 { JAM } else { 0 };
        } else {
            let tap = held & !self.last != 0;
            self.remaining = self.remaining.saturating_sub(if tap { 17 } else { 1 });
        }
        self.last = held;
    }
}

impl UltimateState {
    pub(crate) fn signal_ticks(&self, slot: usize) -> u32 {
        if self.phase == SignalPulse {
            self.signal[slot].remaining
        } else {
            0
        }
    }
}

fn pulse(mut state: ResMut<UltimateState>, mut inputs: ResMut<SlotInputs>, ships: Query<&Ship>) {
    if state.phase != SignalPulse {
        return;
    }
    let Some(owner) = state.player_entity.and_then(|e| ships.get(e).ok()) else {
        return;
    };
    let first = state.phase_ticks == 0;
    let inputs = &mut *inputs;
    // Clones share controls. Gather slots, then process each exactly once.
    let mut targets = [false; 4];
    for ship in &ships {
        if ship.player_slot < targets.len() && hostile(owner.player_slot, ship.player_slot) {
            targets[ship.player_slot] = true;
        }
    }
    for (slot, rx) in state.signal.iter_mut().enumerate() {
        if !targets[slot] {
            continue;
        }
        rx.sample(first, controls(inputs.held[slot]));
        if rx.remaining > 0 {
            for p in [
                &mut inputs.held[slot],
                &mut inputs.just_pressed[slot],
                &mut inputs.just_released[slot],
            ] {
                *p = PlayerInput {
                    flags: p.flags,
                    class: p.class,
                    ..default()
                };
            }
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Crt {
    #[uniform(0)]
    origin: Vec4,
    #[uniform(1)]
    timing: Vec4,
}
impl Material2d for Crt {
    fn fragment_shader() -> ShaderRef {
        "shaders/signal_lost.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Resource, Default)]
struct SignalFx {
    layer: Option<(Entity, Handle<Crt>)>,
    prompt: Option<Entity>,
    ghosts: Vec<(Entity, [Entity; 2])>,
}

#[allow(clippy::too_many_arguments)]
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: ResMut<SignalFx>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Crt>>,
    ships: Query<(
        Entity,
        &Ship,
        &Position,
        &Sprite,
        &Transform,
        &Visibility,
        Has<crate::ship::Invisible>,
    )>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    let active = matches!(state.phase, SignalWarn | SignalPulse);
    let owner = state
        .player_entity
        .filter(|_| active)
        .and_then(|e| ships.get(e).ok());
    let Some((_, me, pos, ..)) = owner else {
        if let Some((e, _)) = fx.layer.take() {
            commands.entity(e).try_despawn();
        }
        if let Some(e) = fx.prompt.take() {
            commands.entity(e).try_despawn();
        }
        for (_, pair) in fx.ghosts.drain(..) {
            for e in pair {
                commands.entity(e).try_despawn();
            }
        }
        return;
    };
    let focus = camera.single().ok().map(|t| t.translation.truncate());
    let at = render_pos(pos.0, focus);
    let t = render_phase_t(&state, &clock);
    let warning = state.phase == SignalWarn;
    let age = if warning { t - WARN_S } else { t };
    let ticks = (0..4)
        .map(|i| state.signal_ticks(i))
        .max()
        .unwrap_or_default();
    let level = if warning {
        0.24 + 0.62 * t / WARN_S
    } else {
        (1.0 - t / 0.72)
            .max(0.0)
            .max(ticks as f32 / JAM as f32 * 0.66)
    };
    let (_, h) = fx.layer.get_or_insert_with(|| {
        let h = mats.add(Crt::default());
        (screen::spawn(&mut commands, &meshes, h.clone()), h)
    });
    if let Some(mat) = mats.get_mut(&*h) {
        mat.origin = at.extend(0.0).extend(0.0);
        mat.timing = Vec4::new(age, level, ticks as f32 / JAM as f32, 0.0);
    }
    let prompt = *fx.prompt.get_or_insert_with(|| {
        commands
            .spawn((
                Text::new(""),
                Visibility::Hidden, // on-screen instruction text disabled (owner request)
                TextFont {
                    font_size: 22.0,
                    ..default()
                },
                TextLayout::new_with_justify(Justify::Center),
                TextShadow::default(),
                Node {
                    position_type: PositionType::Absolute,
                    bottom: percent(8),
                    width: percent(100),
                    ..default()
                },
                GlobalZIndex(2),
            ))
            .id()
    });
    let label = if warning {
        format!("RELEASE CONTROLS   /   {:.1}", -age)
    } else if ticks > 0 {
        format!(
            "SIGNAL LOST   /   TAP TO RECONNECT   {:.1}",
            ticks as f32 * DT
        )
    } else if t < 0.65 {
        "PULSE EVADED".to_owned()
    } else {
        String::new()
    };
    commands.entity(prompt).insert(Text::new(label));

    // Actual hull silhouettes behind the originals, split like misaligned
    // colour guns. Never leave a ghost behind when a ship cloaks or dies.
    fx.ghosts.retain(|(e, pair)| {
        if ships.get(*e).is_ok() {
            return true;
        }
        for g in pair {
            commands.entity(*g).try_despawn();
        }
        false
    });
    for (e, ship, p, sprite, xf, vis, invisible) in &ships {
        if ship.player_slot != me.player_slot && !hostile(ship.player_slot, me.player_slot) {
            continue;
        }
        let pair = if let Some((_, pair)) = fx.ghosts.iter().find(|g| g.0 == e) {
            *pair
        } else {
            let ids = std::array::from_fn(|_| commands.spawn_empty().id());
            fx.ghosts.push((e, ids));
            ids
        };
        let a = level * 0.86 * sprite.color.alpha();
        let shift = level * (13.0 + 6.0 * (age * 37.0).sin());
        for (g, sign, tint) in [
            (pair[0], -1.0, Color::srgba(3.0, 0.03, 0.23, a)),
            (pair[1], 1.0, Color::srgba(0.02, 2.5, 3.0, a)),
        ] {
            let mut ghost = sprite.clone();
            ghost.color = tint;
            let mut pose = *xf;
            pose.translation =
                (render_pos(p.0, focus) + Vec2::X * sign * shift).extend(xf.translation.z - 0.04);
            let visible = if invisible || *vis == Visibility::Hidden || level == 0.0 {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            };
            commands.entity(g).insert((ghost, pose, visible));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::INPUT_FIRE;
    #[test]
    fn neutral_dodges_even_if_firing_next_tick() {
        let mut r = Receiver::default();
        r.sample(
            true,
            controls(PlayerInput {
                buttons: INPUT_ABSOLUTE,
                ..default()
            }),
        );
        r.sample(false, INPUT_FIRE);
        assert_eq!(r.remaining, 0);
    }
    #[test]
    fn holding_is_not_mashing() {
        let mut r = Receiver::default();
        r.sample(true, INPUT_FIRE);
        for _ in 0..32 {
            r.sample(false, INPUT_FIRE);
        }
        assert_eq!(r.remaining, JAM - 32);
        for _ in 0..7 {
            r.sample(false, 0);
            r.sample(false, INPUT_FIRE);
        }
        assert_eq!(r.remaining, 0);
    }
}
