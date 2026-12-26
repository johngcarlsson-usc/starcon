//! Ship art style: Classic (the original sprites) or HD (the re-rendered
//! frames in `assets/ships_hd/`, see `artgen/SPEC.md`).
//!
//! HD frames are drawn at 1/`HD_SCALE` so ships keep their in-game size;
//! collision shapes always come from the classic sprites, so the setting
//! is purely visual and never affects the simulation (safe online, where
//! each player can pick their own). Ships without HD art yet fall back to
//! classic. The choice is remembered in the browser (localStorage).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use bevy::prelude::*;

use crate::ship::ShipClass;

/// HD frames are this many times the classic canvas size.
pub const HD_SCALE: f32 = 2.0;

/// The player's art choice.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShipArt {
    pub hd: bool,
}

impl Default for ShipArt {
    fn default() -> Self {
        Self { hd: load_pref().unwrap_or(true) }
    }
}

/// Mirror of `ShipArt.hd` for code that loads frames without access to
/// resources (ship spawning helpers).
static HD_ON: AtomicBool = AtomicBool::new(true);

pub fn hd_enabled() -> bool {
    HD_ON.load(Ordering::Relaxed)
}

/// Ship codes with HD art, from `assets/ships_hd/index.json` (compiled in,
/// so no file probing in the browser).
fn hd_codes() -> &'static [String] {
    static CODES: OnceLock<Vec<String>> = OnceLock::new();
    CODES.get_or_init(|| parse_index(include_str!("../assets/ships_hd/index.json")))
}

/// Pull the quoted codes out of the index's `"ships": [...]` array.
fn parse_index(json: &str) -> Vec<String> {
    let Some(start) = json.find("\"ships\"") else { return Vec::new() };
    let rest = &json[start + 7..];
    let (Some(open), Some(close)) = (rest.find('['), rest.find(']')) else { return Vec::new() };
    rest[open + 1..close]
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn has_hd(code: &str) -> bool {
    hd_codes().iter().any(|c| c == code)
}

/// Whether this ship should draw HD frames right now.
pub fn use_hd(class: ShipClass) -> bool {
    hd_enabled() && has_hd(class.code())
}

/// Asset path of HD frame `i` (0 = north, clockwise like the classic frames).
pub fn hd_frame_path(code: &str, i: usize) -> String {
    format!("ships_hd/{code}/r{i:02}.png")
}

pub struct HdArtPlugin;

impl Plugin for HdArtPlugin {
    fn build(&self, app: &mut App) {
        let art = ShipArt::default();
        HD_ON.store(art.hd, Ordering::Relaxed);
        app.insert_resource(art).add_systems(Update, sync_art_pref);
    }
}

fn sync_art_pref(art: Res<ShipArt>) {
    if art.is_changed() && !art.is_added() {
        HD_ON.store(art.hd, Ordering::Relaxed);
        save_pref(art.hd);
    }
}

const PREF_KEY: &str = "starcon.shipArt";

#[cfg(target_arch = "wasm32")]
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

#[cfg(target_arch = "wasm32")]
fn load_pref() -> Option<bool> {
    let v = storage()?.get_item(PREF_KEY).ok().flatten()?;
    Some(v != "classic")
}

#[cfg(target_arch = "wasm32")]
fn save_pref(hd: bool) {
    if let Some(s) = storage() {
        let _ = s.set_item(PREF_KEY, if hd { "hd" } else { "classic" });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_pref() -> Option<bool> {
    std::env::var("STARCON_ART").ok().map(|v| v != "classic")
}

#[cfg(not(target_arch = "wasm32"))]
fn save_pref(_hd: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_parses() {
        assert!(has_hd("earcr"));
        assert!(!has_hd("nosuchship"));
        assert_eq!(parse_index(r#"{"version":1,"ships":["a", "b"]}"#), vec!["a", "b"]);
    }
}
