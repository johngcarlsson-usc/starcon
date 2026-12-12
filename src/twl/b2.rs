//! TW-Light ports, batch b2: choex, clofl, conca, conho, crapl, crore, deees, djila, dragr, ducla, earc2.
//! Ported from `reference/tw-light/src/ships/shp<code>.cpp` + `.ini`.
//! (Stub — not yet ported.)

use bevy::prelude::*;

use crate::ability::ShipAbilities;
use crate::ship::ShipClass;

pub const CLASSES: &[ShipClass] = &[ShipClass::Choex, ShipClass::Clofl, ShipClass::Conca, ShipClass::Conho, ShipClass::Crapl, ShipClass::Crore, ShipClass::Deees, ShipClass::Djila, ShipClass::Dragr, ShipClass::Ducla, ShipClass::Earc2];

pub fn collider_radius(class: ShipClass) -> Option<f32> {
    CLASSES.contains(&class).then_some(22.0)
}

pub fn abilities_for(_class: ShipClass) -> Option<ShipAbilities> {
    None
}

pub fn rotation_frame_filename(_class: ShipClass, _frame: usize) -> Option<String> {
    None
}

pub fn insert_ship_components(_ec: &mut EntityCommands, _class: ShipClass, _assets: &AssetServer) {}

pub struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, _app: &mut App) {}
}

pub(crate) fn register_rollback(_app: &mut App) {}
