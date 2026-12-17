//! Iaijutsu. A single rollback-backed line is locked when play resumes.
//! The post-process samples the actual world image before Bevy draws UI.
use super::{
    render_phase_t, UltRenderClock,
    UltimatePhase::{DaggerCut, DaggerMark},
    UltimateState, DT,
};
use crate::physics::min_image;
use crate::ship::{hostile, Crew, Invisible, ShieldActive, Ship};
use avian2d::prelude::{ColliderDisabled, LinearVelocity, Position};
use bevy::prelude::*;

mod fracture;
pub(super) const MARK: f32 = 72. * DT;
pub(super) const CUT: f32 = 44. * DT;
const HALF_WIDTH: f32 = 26.;

#[derive(Clone, Copy, Debug)]
pub(super) struct Slash {
    anchor: Vec2,
    axis: Vec2,
}
impl Slash {
    fn through(origin: Vec2, target: Vec2) -> Self {
        Self {
            anchor: target,
            axis: min_image(target - origin).normalize_or(Vec2::Y),
        }
    }
    fn hits(self, p: Vec2) -> bool {
        min_image(p - self.anchor).perp_dot(self.axis).abs() <= HALF_WIDTH
    }
}

pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick.after(crate::ship::apply_player_input)
            .after(crate::twl::TwlSimSet)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    );
    fracture::build(app);
}

fn tick(
    mut state: ResMut<UltimateState>,
    ships: Query<(
        &Ship,
        &Position,
        Option<&ShieldActive>,
        Has<ColliderDisabled>,
        Has<Invisible>,
        Entity,
    )>,
    mut crews: Query<&mut Crew>,
    mut velocities: Query<&mut LinearVelocity>,
) {
    if !matches!(state.phase, DaggerMark | DaggerCut) {
        return;
    }
    let Some(owner) = state.player_entity else {
        return;
    };
    let Ok((me, pos, ..)) = ships.get(owner) else {
        return;
    };
    if let Ok(mut v) = velocities.get_mut(owner) {
        v.0 = Vec2::ZERO;
    }
    if state.phase_ticks != 0 {
        return;
    }
    let enemies = ships
        .iter()
        .filter(|(s, _, _, phased, ..)| !*phased && hostile(me.player_slot, s.player_slot));
    if state.phase == DaggerMark {
        state.slash = enemies
            .filter(|(_, _, _, _, hidden, _)| !*hidden)
            .min_by_key(|(s, p, ..)| {
                (
                    min_image(p.0 - pos.0).length_squared().to_bits(),
                    s.player_slot,
                    crate::rng::pos_key(p.0),
                )
            })
            .map(|(_, p, ..)| Slash::through(pos.0, p.0));
    } else if let Some(line) = state.slash {
        // Independent writes, once per enemy. A cloaked ship cannot be picked
        // for the mark, but can still fly into an existing cut.
        for (_, p, shield, _, _, e) in enemies {
            if !line.hits(p.0) {
                continue;
            }
            let damage = (12. * shield.map_or(1., |s| s.damage_factor.max(0.))).round() as i32;
            if let Ok(mut c) = crews.get_mut(e) {
                c.current = (c.current - damage).max(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_along_the_cut_is_not_a_dodge() {
        let l = Slash::through(Vec2::ZERO, Vec2::new(300., 400.));
        assert!(l.hits(Vec2::new(600., 800.)));
        assert!(!l.hits(l.anchor + l.axis.perp() * 27.));
        assert!(l.hits(l.anchor - l.axis.perp() * 25.));
    }
    #[test]
    fn lock_across_a_seam_uses_the_short_image() {
        let x = crate::physics::arena_half();
        let l = Slash::through(Vec2::new(x - 80., 0.), Vec2::new(-x + 80., 120.));
        assert!(l.hits(Vec2::new(x - 40., 30.)));
        assert!(!l.hits(Vec2::new(x - 40., 100.)));
    }
}
