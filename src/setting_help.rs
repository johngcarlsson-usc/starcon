//! One-line, player-facing names and explanations for every user setting,
//! shared by the main-menu chips and the in-match settings panel. Both
//! menus show the explanation for whichever setting is hovered (or was
//! just tapped, on touch screens), so there's one standard way to find out
//! what an option means.

use crate::ai::AiDifficulty;
use crate::mobile_controls::MobileScheme;
use crate::ship::AngularControl;
use crate::starfield::CameraFollowMode;

pub fn steering_name(v: Option<AngularControl>) -> &'static str {
    match v {
        None => "Per-ship",
        Some(AngularControl::Classic) => "Classic",
        Some(AngularControl::Inertial) => "Inertial",
    }
}

pub fn steering_help(v: Option<AngularControl>) -> &'static str {
    match v {
        Some(AngularControl::Classic) => {
            "Classic: turning is instant and exact, like the original Star Control. \
             Hits never spin your ship."
        }
        Some(AngularControl::Inertial) => {
            "Inertial: your ship has spin momentum. Collisions and hits can send it \
             tumbling; turning pulls the spin back under control."
        }
        None => {
            "Per-ship: every ship uses its own built-in steering \
             (Classic for all the original ships)."
        }
    }
}

pub fn difficulty_help(v: AiDifficulty) -> &'static str {
    match v {
        AiDifficulty::Easy => "AI Easy: computer captains react slowly and aim loosely.",
        AiDifficulty::Medium => "AI Medium: about the original game's default opponents.",
        AiDifficulty::Hard => "AI Hard: computer captains react fast, aim well and use specials smartly.",
        AiDifficulty::Trained => "AI Trained: ships with a learned pilot fly it; the rest play on Hard.",
    }
}

pub fn touch_controls_help(on: bool) -> &'static str {
    if on {
        "Touch controls On: an on-screen stick and fire/special buttons for phones and tablets."
    } else {
        "Touch controls Off: keyboard (or gamepad) only. Turn on for phones and tablets."
    }
}

pub fn ship_art_help(hd: bool) -> &'static str {
    if hd {
        "Ship art HD: new high-resolution renders where available (more coming); other ships keep their classic sprite. Looks only: hit areas are unchanged."
    } else {
        "Ship art Classic: the original sprites for every ship."
    }
}

pub fn arena_help(canon: bool) -> &'static str {
    if canon {
        "Arena Original (default): the TW-Light layout. A smaller map with the planet in the middle, 4 asteroids, and ships starting at random spots. Online, you only meet players with the same setting."
    } else {
        "Arena Large: a roomier map with the planet off to one side, 8 asteroids, and ships starting facing each other. Online, you only meet players with the same setting."
    }
}

pub const KEY_BINDINGS_HELP: &str = "Key bindings: change which keys each player uses.";

pub fn colliders_help(on: bool) -> &'static str {
    if on {
        "Colliders On: outlines every ship's and shot's hit area (a debug view). Shortcut: F3."
    } else {
        "Colliders Off: normal view. Turn on to see exact hit areas. Shortcut: F3."
    }
}

pub fn camera_help(v: CameraFollowMode) -> &'static str {
    match v {
        CameraFollowMode::Auto => {
            "Camera Auto: pans and zooms to keep every ship in view. Shortcut: C."
        }
        CameraFollowMode::Manual => {
            "Camera Manual: stays where you put it; zoom with the mouse wheel, pan by dragging with the right or middle mouse button. Shortcut: C."
        }
    }
}

pub fn steer_mode_name(v: MobileScheme) -> &'static str {
    match v {
        MobileScheme::Normal => "Turn stick",
        MobileScheme::AbsoluteTilt => "Aim + tilt",
        MobileScheme::Absolute => "Aim stick",
    }
}

pub fn steer_mode_help(v: MobileScheme) -> &'static str {
    match v {
        MobileScheme::Normal => {
            "Touch steering, Turn stick: left/right on the stick turns the ship, up thrusts \
             (like the keyboard)."
        }
        MobileScheme::AbsoluteTilt => {
            "Touch steering, Aim + tilt: the ship points where you push the stick; with the stick \
             released, tilting the phone turns it."
        }
        MobileScheme::Absolute => {
            "Touch steering, Aim stick: the ship points wherever you push the stick."
        }
    }
}

pub fn quit_help(online: bool) -> &'static str {
    if online {
        "Leave match: return to the title screen. The other players see you disconnect."
    } else {
        "Quit to menu: end this match and return to the title screen."
    }
}
