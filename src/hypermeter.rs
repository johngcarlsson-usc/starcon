//! Hyper meter (open battle only, for now): hyper combos have to be earned,
//! as in Marvel vs. Capcom 3. Dealing damage fills most of it, taking damage
//! a little, and a shot asteroid a tiny bit. It belongs to the player, not
//! the ship: it survives losing one and carries over when people drop in.
//!
//! As in Marvel vs. Capcom 2 every point of damage counts: each crew member
//! killed is worth the same, whatever ship they were on, and each one lost
//! gives a quarter of that. The measure is Star Control's own war: a side of
//! the Alliance against the Hierarchy is about 140 crew, and a player who
//! trades evenly has a full meter two thirds of the way through. A combo's
//! own damage doesn't fill anything.

use avian2d::prelude::Position;
use bevy::prelude::*;

use crate::melee::FleetMatch;
use crate::ship::{Asteroid, Crew, Ship};

pub const FULL: u16 = 10_000;
/// Per crew member killed.
const DEALT: i32 = 85;
/// Per crew member lost.
const TAKEN: i32 = 21;
/// Shooting an asteroid.
const ROCK: i32 = 40;
/// An asteroid that vanishes farther than this from every ship wasn't shot.
const ROCK_REACH: f32 = 1_000.0;

#[derive(Resource, Clone, Default)]
pub struct HyperMeter {
    pub level: [u16; 4],
    /// Crew of every ship at the end of the last tick, with slot and place.
    ships: Vec<(Entity, usize, i32, i32, Vec2)>,
    rocks: Vec<(Entity, Vec2)>,
}

impl HyperMeter {
    pub fn ready(&self, slot: usize) -> bool {
        self.level.get(slot).is_some_and(|l| *l >= FULL)
    }
    fn add(&mut self, slot: usize, n: i32) {
        if let Some(l) = self.level.get_mut(slot) {
            *l = (*l as i32 + n).clamp(0, FULL as i32) as u16;
        }
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<HyperMeter>()
        .add_systems(
            FixedPostUpdate,
            fill.run_if(in_state(crate::AppState::InMatch)),
        );
}

pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    app.rollback_resource::<HyperMeter>();
}

fn fill(
    mut meter: ResMut<HyperMeter>,
    fleet: Res<FleetMatch>,
    ultimate: Res<crate::ultimate::UltimateState>,
    ships: Query<(Entity, &Ship, &Crew, &Position), Without<crate::ultimate::PkunkClone>>,
    rocks: Query<(Entity, &Position), With<Asteroid>>,
    planets: Query<&Position, With<crate::ship::Planet>>,
) {
    if !fleet.endless {
        return;
    }
    let now: Vec<(Entity, usize, i32, i32, Vec2)> = ships
        .iter()
        .map(|(e, s, c, p)| (e, s.player_slot, c.current.max(0), s.stats.crew_start.max(1), p.0))
        .collect();
    let rocks_now: Vec<(Entity, Vec2)> = rocks.iter().map(|(e, p)| (e, p.0)).collect();
    let before = std::mem::replace(&mut meter.ships, now.clone());
    let rocks_before = std::mem::replace(&mut meter.rocks, rocks_now.clone());
    if ultimate.active() {
        return;
    }
    // The nearest ship to a place (ties: lower slot; never query order).
    let nearest = |at: Vec2, not: Option<usize>| {
        now.iter()
            .filter(|s| not.is_none_or(|v| crate::ship::hostile(v, s.1)))
            .map(|s| (crate::physics::min_image(s.4 - at).length(), s.1))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
    };
    for (e, slot, crew, full, at) in before {
        // A ship that is gone lost everybody it still had.
        let left = now.iter().find(|s| s.0 == e).map_or(0, |s| s.2);
        let lost = (crew - left).min(full);
        if lost <= 0 {
            continue;
        }
        meter.add(slot, lost * TAKEN);
        if let Some((_, by)) = nearest(at, Some(slot)) {
            meter.add(by, lost * DEALT);
        }
    }
    for (e, at) in rocks_before {
        if rocks_now.iter().any(|r| r.0 == e) {
            continue;
        }
        // Burnt up on the planet: nobody's doing.
        if planets.iter().any(|p| crate::physics::min_image(p.0 - at).length() < 200.0) {
            continue;
        }
        if let Some((_, by)) = nearest(at, None).filter(|n| n.0 < ROCK_REACH) {
            meter.add(by, ROCK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_two_thirds_into_alliance_against_hierarchy() {
        let crew = |codes: [&str; 7]| -> i32 {
            let of = |c: &str| {
                let ini = std::fs::read_to_string(format!("assets/ships/{c}.ini")).unwrap();
                let line = ini.lines().find(|l| l.starts_with("Crew ") || l.starts_with("Crew=")).unwrap().to_string();
                line.split('=').nth(1).unwrap().trim().parse::<i32>().unwrap()
            };
            codes.into_iter().map(of).sum()
        };
        let alliance = crew(["earcr", "chebr", "mmrxf", "arisk", "shosc", "syrpe", "yehte"]);
        let hierarchy = crew(["kzedr", "mycpo", "ilwav", "andgu", "vuxin", "umgdr", "spael"]);
        let even = (alliance + hierarchy) as f32 / 2.0;
        let share = FULL as f32 / (DEALT + TAKEN) as f32 / even;
        assert!((0.62..0.71).contains(&share), "{share}");
    }

    #[test]
    fn level_stops_at_full() {
        let mut m = HyperMeter::default();
        m.add(1, 99_999);
        assert!(m.ready(1) && !m.ready(0));
        m.add(9, 5);
    }
}
