//! Ship Tour: an endless offline duel loop for trying every ship.
//!
//! The player picks a starting ship on the normal ship-select screen;
//! after each duel the game moves on to the next ship in roster order
//! (Star Control 1, 2, 3, then TimeWarp and TW-Light, wrapping round)
//! against a fresh random AI opponent. Between duels it waits a few
//! seconds on the result banner, or goes straight on with R / REMATCH.

use bevy::prelude::*;

use crate::hud::MatchPhase;
use crate::ship::{MatchConfig, ShipCatalog, SlotConfig};
use crate::AppState;

/// Seconds the result banner stays up before the next duel starts.
pub const TOUR_PAUSE_S: f32 = 4.0;

#[derive(Resource, Default)]
pub struct ShipTour {
    pub active: bool,
    /// Seconds spent on the current result banner.
    pub waited_s: f32,
    /// Duels played so far in this tour.
    pub duels: u32,
}

pub struct TourPlugin;

impl Plugin for TourPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShipTour>()
            .add_systems(OnEnter(AppState::MainMenu), |mut t: ResMut<ShipTour>| *t = ShipTour::default())
            .add_systems(Update, advance_tour.run_if(in_state(AppState::InMatch)));
    }
}

/// The ship after `current` in roster order.
pub fn next_ship(catalog: &ShipCatalog, current: crate::ship::ShipClass) -> crate::ship::ShipClass {
    let order = crate::ship_select::grid_order(catalog);
    let i = order.iter().position(|c| *c == current).unwrap_or(order.len() - 1);
    order[(i + 1) % order.len()]
}

fn advance_tour(
    time: Res<Time<Real>>,
    phase: Res<MatchPhase>,
    slot_inputs: Res<crate::input::SlotInputs>,
    virt: Res<crate::input::VirtualInput>,
    catalog: Res<ShipCatalog>,
    mut tour: ResMut<ShipTour>,
    mut config: ResMut<MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
) {
    if !tour.active {
        return;
    }
    if *phase != MatchPhase::PostMatch {
        tour.waited_s = 0.0;
        return;
    }
    tour.waited_s += time.delta_secs();
    let skip = slot_inputs.any_flag_just_pressed(crate::input::FLAG_REMATCH) || virt.rematch_just_pressed;
    if tour.waited_s < TOUR_PAUSE_S && !skip {
        return;
    }
    let order = crate::ship_select::grid_order(&catalog);
    let Some(current) = config.first(0) else { return };
    let mine = next_ship(&catalog, current);
    let foe = order[fastrand::usize(..order.len())];
    config.slots = vec![SlotConfig::human(mine), SlotConfig::ai(foe)];
    tour.waited_s = 0.0;
    tour.duels += 1;
    info!("ship tour: duel {} — {:?} vs {:?}", tour.duels + 1, mine, foe);
    next.set(AppState::Resetting);
}
