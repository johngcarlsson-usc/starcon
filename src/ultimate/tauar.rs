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
}

pub(super) fn build(app: &mut App) {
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
    if state.variant != UltimateVariant::Archon { return; }
    let Some(owner) = state.player_entity else { return };
    let Ok((_, me, pos, rot, _)) = ships.get(owner) else { return };
    let phase = state.phase;
    let n = state.phase_ticks;
    let ice = &mut state.ice;
    if (phase == IceAim && n == 0) || (phase == IceSweep && ice.victim.is_none()) {
        let dir = direction(ice.bearing, n as f32 / phase_total_ticks(IceSweep) as f32);
        // Only a single target, with the same stable ordering as Ring of Fire.
        let nearest = ships.iter()
            .filter(|(_, s, ..)| hostile(s.player_slot, me.player_slot))
            .map(|(e, s, p, _, shield)| (e, s.player_slot, min_image(p.0 - pos.0), shield))
            .filter(|(_, _, d, shield)| phase == IceAim ||
                (touches(*d, dir) && shield.is_none_or(|s| s.damage_factor > 0.0)))
            .min_by_key(|(_, slot, d, _)| (d.length_squared().to_bits(), *slot, crate::rng::ship_key(*slot, *d)));
        if phase == IceAim {
            let aim = nearest.map(|v| v.2).unwrap_or(Vec2::new(-rot.sin, rot.cos));
            ice.bearing = aim.y.atan2(aim.x);
        } else {
            ice.victim = nearest.map(|v| v.0);
        }
    }
    let Some(victim) = ice.victim else { return };
    if ice.cracks >= BREAK { return; }
    let Ok((_, target, p, _, shield)) = ships.get(victim) else { return };
    if matches!(phase, IceSweep | IceBind) {
        // Read the button, not successful shots: even an empty battery can escape.
        if inputs.pressed(target.player_slot, INPUT_FIRE) {
            ice.cracks += 1;
            if ice.cracks == BREAK {
                ice.burst_at = Some(p.0);
                return;
            }
        }
        if let Ok(mut v) = velocities.get_mut(victim) { v.0 *= 0.82; }
    } else if phase == IceBurst && n == 0 {
        ice.burst_at = Some(p.0);
        let damage = (DAMAGE as f32 * shield.map_or(1.0, |s| s.damage_factor)).round() as i32;
        if let Ok(mut c) = crew.get_mut(victim) {
            c.current = (c.current - damage.max(0)).max(0);
        }
    }
}
