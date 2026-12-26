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
        MobileScheme::Fly => "Fly",
        MobileScheme::Aim => "Aim stick",
        MobileScheme::TwoStage => "Two-stage",
        MobileScheme::GoButton => "Stick + GO",
        MobileScheme::Twin => "Twin stick",
        MobileScheme::Follow => "Follow finger",
        MobileScheme::Tilt => "Tilt",
        MobileScheme::Turn => "Turn stick",
    }
}

pub fn steer_mode_help(v: MobileScheme) -> &'static str {
    match v {
        MobileScheme::Fly => "Touch, Fly: push the stick where you want to travel. The ship cancels its own drift.",
        MobileScheme::Aim => "Touch, Aim stick: the ship points where you push the stick, and goes.",
        MobileScheme::TwoStage => "Touch, Two-stage: a light push only turns the ship, a full push flies.",
        MobileScheme::GoButton => "Touch, Stick + GO: the stick only turns the ship, GO thrusts.",
        MobileScheme::Twin => "Touch, Twin stick: the left stick flies, the right stick aims; push it to the edge to fire.",
        MobileScheme::Follow => "Touch, Follow finger: the ship heads for your finger; close to the ship it only turns.",
        MobileScheme::Tilt => "Touch, Tilt: tilt the phone to turn, hold GO (or anywhere on the left) to thrust.",
        MobileScheme::Turn => "Touch, Turn stick: left / right turns, up thrusts, like the keyboard.",
    }
}

pub fn aim_help_help(on: bool) -> &'static str {
    if on {
        "Aim help On (touch only): holding FIRE without steering turns the ship toward the nearest enemy."
    } else {
        "Aim help Off: the ship only turns when you steer."
    }
}

pub fn quit_help(online: bool) -> &'static str {
    if online {
        "Leave match: return to the title screen. The other players see you disconnect."
    } else {
        "Quit to menu: end this match and return to the title screen."
    }
}
