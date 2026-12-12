//! TW-Light ship ports, one batch module per file (`b1.rs` .. `b8.rs`).
//! Each batch module owns a fixed set of `ShipClass`es and exposes the same
//! small API; this file only dispatches to them, so batches never touch
//! shared code. See `crate::sc3` for the reference implementation style.

use bevy::prelude::*;

use crate::ability::{AbilityKind, AbilitySpec, ShipAbilities};
use crate::ship::ShipClass;

pub mod b1;
pub mod b2;
pub mod b3;
pub mod b4;
pub mod b5;
pub mod b6;
pub mod b7;
pub mod b8;

/// True for every class owned by one of the batch modules.
pub fn owns(class: ShipClass) -> bool {
    b1::CLASSES.contains(&class) || b2::CLASSES.contains(&class) || b3::CLASSES.contains(&class) || b4::CLASSES.contains(&class) || b5::CLASSES.contains(&class) || b6::CLASSES.contains(&class) || b7::CLASSES.contains(&class) || b8::CLASSES.contains(&class)
}

/// Collider radius for the circle fallback before the sprite polygon loads.
pub fn collider_radius(class: ShipClass) -> f32 {
    if let Some(v) = b1::collider_radius(class) {
        return v;
    }
    if let Some(v) = b2::collider_radius(class) {
        return v;
    }
    if let Some(v) = b3::collider_radius(class) {
        return v;
    }
    if let Some(v) = b4::collider_radius(class) {
        return v;
    }
    if let Some(v) = b5::collider_radius(class) {
        return v;
    }
    if let Some(v) = b6::collider_radius(class) {
        return v;
    }
    if let Some(v) = b7::collider_radius(class) {
        return v;
    }
    if let Some(v) = b8::collider_radius(class) {
        return v;
    }
    22.0
}

/// Abilities: a batch may return data-driven abilities; the default is
/// "managed externally" (the batch's own systems read input directly).
pub fn abilities_for(class: ShipClass) -> Option<ShipAbilities> {
    if let Some(v) = b1::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b2::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b3::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b4::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b5::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b6::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b7::abilities_for(class) {
        return Some(v);
    }
    if let Some(v) = b8::abilities_for(class) {
        return Some(v);
    }
    Some(managed())
}

pub fn managed() -> ShipAbilities {
    ShipAbilities {
        primary: AbilitySpec { kind: AbilityKind::ManagedExternally { ident: "twl-primary" }, cooldown_s: 0.0 },
        special: AbilitySpec { kind: AbilityKind::ManagedExternally { ident: "twl-special" }, cooldown_s: 0.0 },
    }
}

/// TW-Light ships that carry ONE hull image which the original engine
/// rotates at runtime (no 64 pre-rendered frames), with that image's file
/// name. `ship::single_sprite_ship` and `rotation_frame_filename` consult
/// this, so the game rotates the sprite like the GeomanNL single-sprite
/// ships. (Ships listed here with a few extra `ship_sNN` images use them
/// as alternate looks/animation, handled by their batch module.)
pub fn single_sprite_file(class: ShipClass) -> Option<&'static str> {
    match class {
        ShipClass::Aktgu | ShipClass::Artem | ShipClass::Ayrbs | ShipClass::Batde | ShipClass::Clofl | ShipClass::Crapl | ShipClass::Djila | ShipClass::Fopsl | ShipClass::Fweav | ShipClass::Garty | ShipClass::Gerhe | ShipClass::Klidr | ShipClass::Korsn | ShipClass::Mekpi | ShipClass::Moisp | ShipClass::Panav | ShipClass::Phepa | ShipClass::Quawr | ShipClass::Samat | ShipClass::Sefna | ShipClass::Staba | ShipClass::Telno | ShipClass::Tougr | ShipClass::Uosli | ShipClass::Venke | ShipClass::Xilcr | ShipClass::Yevme | ShipClass::Zeksh | ShipClass::Nisha | ShipClass::Deees | ShipClass::Ducla | ShipClass::Koaja | ShipClass::Oliha | ShipClass::Quasi | ShipClass::Radfi | ShipClass::Xxxas | ShipClass::Xxxma => Some("ship_s01.png"),
        ShipClass::Qlore => Some("ship_x00_bmp.png"),
        ShipClass::Rekas => Some("ship_x00_bmp.png"),
        ShipClass::Geror => Some("ship_s0_00_bmp.png"),
        ShipClass::Ostor => Some("ship_s0_00_bmp.png"),
        ShipClass::Plala => Some("ship_s00_bmp.png"),
        _ => None,
    }
}

/// Rotation sprite filename override for ships whose extracted frames
/// don't follow the default naming.
pub fn rotation_frame_filename(class: ShipClass, frame: usize) -> Option<String> {
    if let Some(v) = b1::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b2::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b3::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b4::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b5::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b6::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b7::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    if let Some(v) = b8::rotation_frame_filename(class, frame) {
        return Some(v);
    }
    single_sprite_file(class).map(str::to_string)
}

pub fn insert_ship_components(ec: &mut EntityCommands, class: ShipClass, assets: &AssetServer) {
    b1::insert_ship_components(ec, class, assets);
    b2::insert_ship_components(ec, class, assets);
    b3::insert_ship_components(ec, class, assets);
    b4::insert_ship_components(ec, class, assets);
    b5::insert_ship_components(ec, class, assets);
    b6::insert_ship_components(ec, class, assets);
    b7::insert_ship_components(ec, class, assets);
    b8::insert_ship_components(ec, class, assets);
}

/// Every TW-Light batch's simulation systems live in this set, which runs
/// after the tick's `SlotInputs` are final (gathered, scripted, jammed).
/// Without it, Bevy may order a batch system before the input producer,
/// so it reads stale or empty input (seen as "never fires" in shiptest).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TwlSimSet;

pub struct TwlPlugin;

impl Plugin for TwlPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(FixedUpdate, TwlSimSet.after(crate::input::SlotInputProducerSet));
        app.add_plugins(b1::BatchPlugin);
        app.add_plugins(b2::BatchPlugin);
        app.add_plugins(b3::BatchPlugin);
        app.add_plugins(b4::BatchPlugin);
        app.add_plugins(b5::BatchPlugin);
        app.add_plugins(b6::BatchPlugin);
        app.add_plugins(b7::BatchPlugin);
        app.add_plugins(b8::BatchPlugin);
    }
}

pub(crate) fn register_rollback(app: &mut App) {
    b1::register_rollback(app);
    b2::register_rollback(app);
    b3::register_rollback(app);
    b4::register_rollback(app);
    b5::register_rollback(app);
    b6::register_rollback(app);
    b7::register_rollback(app);
    b8::register_rollback(app);
}
