//! On-screen controls for phones and tablets. They drive the `VirtualInput`
//! resource that `input.rs` merges into player 1's keyboard input, so the
//! rest of the game can't tell them from keys.
//!
//! **Fingers.** Bevy's UI buttons only ever follow the *first* finger on
//! the screen, so with one thumb on the stick a button under the other did
//! nothing. Here every finger is tracked by itself ([`Fingers`]): a finger
//! that lands on the left side becomes the stick (which appears right under
//! it and follows when dragged past its rim), and every other finger is
//! tested against every button each frame, with some slop, so a thumb can
//! slide from FIRE to SPEC or cover both.
//!
//! **Schemes** ([`MobileScheme`]) turn those fingers into steering. They all
//! run here, on the player's own machine, and only produce ordinary inputs,
//! so online play needs nothing special. Facing one way without thrusting
//! uses `input::FLAG_AIM_COAST`.
//!
//! The controls show up by themselves at the first touch; the small knob in
//! the top-left corner hides them. A mouse works as one finger, for testing
//! on a desktop. `tools/netharness/touch.mjs` tests all of it.

use avian2d::prelude::{LinearVelocity, Position, Rotation};
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

use crate::input::{
    PlayerInput, VirtualInput, FLAG_TARGET_NEXT, INPUT_FIRE, INPUT_LEFT, INPUT_RIGHT, INPUT_SPECIAL, INPUT_THRUST, INPUT_ULTIMATE,
};
use crate::ship::{BossHealth, Invisible, Ship, ShipClass, ShipPhysicsDerived};
use crate::AppState;

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchAction {
    Fire,
    Special,
    /// Thrust (Stick + GO scheme only).
    Go,
    Ultimate,
    /// Cycle P1 to the previous / next ship class. Triggers a
    /// rematch reset (handled by `class_picker_input` in ship.rs).
    CyclePrev,
    CycleNext,
    /// Cycle P1's homing-missile lock to the next target.
    Target,
    /// Show / hide every other touch button; always visible itself.
    ToggleButtons,
    /// Restart / rematch — stands in for the `R` key. Only shown during
    /// PostMatch (see `show_rematch_button`).
    Rematch,
}

impl TouchAction {
    fn mask(self) -> u8 {
        match self {
            TouchAction::Fire => INPUT_FIRE,
            TouchAction::Special => INPUT_SPECIAL,
            TouchAction::Go => INPUT_THRUST,
            TouchAction::Ultimate => INPUT_ULTIMATE,
            _ => 0,
        }
    }
    /// Buttons a thumb may slide onto. The rest need the finger to land on
    /// them, so nobody triggers a hyper combo or a rematch in passing.
    fn slides(self) -> bool {
        matches!(self, TouchAction::Fire | TouchAction::Special | TouchAction::Go)
    }
    fn label(self) -> &'static str {
        match self {
            TouchAction::Fire => "FIRE",
            TouchAction::Special => "SPEC",
            TouchAction::Go => "GO",
            TouchAction::Ultimate => "ULT",
            TouchAction::CyclePrev => "<<",
            TouchAction::CycleNext => ">>",
            TouchAction::Target => "TGT",
            TouchAction::ToggleButtons => "+",
            TouchAction::Rematch => "REMATCH",
        }
    }
}

/// How the fingers steer, picked in the settings panel under Touch controls.
/// Saved in the browser.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub enum MobileScheme {
    /// The stick says where to *travel*: the ship leans against its drift
    /// so it really goes that way.
    Fly,
    /// The ship points where the stick points, and goes.
    Aim,
    /// Light push: only turn. Full push: go.
    TwoStage,
    /// The stick only turns; a GO button thrusts.
    GoButton,
    /// Left stick flies, right stick aims and fires.
    Twin,
    /// The ship heads for the finger.
    Follow,
    /// Tilting the phone turns; holding the left side thrusts.
    Tilt,
    /// Left / right on the stick turns, up thrusts, like the keyboard.
    Turn,
}

impl MobileScheme {
    pub const ALL: [(MobileScheme, &'static str); 8] = [
        (MobileScheme::TwoStage, "twostage"),
        (MobileScheme::Fly, "fly"),
        (MobileScheme::Aim, "aim"),
        (MobileScheme::GoButton, "go"),
        (MobileScheme::Twin, "twin"),
        (MobileScheme::Follow, "follow"),
        (MobileScheme::Tilt, "tilt"),
        (MobileScheme::Turn, "turn"),
    ];

    fn key(self) -> &'static str {
        Self::ALL.iter().find(|s| s.0 == self).map_or("twostage", |s| s.1)
    }
}

impl Default for MobileScheme {
    /// `?touch=NAME`, else the saved choice, else Two-stage.
    fn default() -> Self {
        crate::physics::url_param("touch")
            .or_else(|| load_pref(SCHEME_KEY))
            .and_then(|k| Self::ALL.iter().find(|s| s.1 == k).map(|s| s.0))
            .unwrap_or(MobileScheme::TwoStage)
    }
}

/// Holding FIRE without steering turns the ship toward the nearest enemy.
/// Touch only. `?aimhelp=0` turns it off.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct AimHelp(pub bool);

impl Default for AimHelp {
    fn default() -> Self {
        Self(crate::physics::url_param("aimhelp").or_else(|| load_pref(HELP_KEY)).is_none_or(|v| v != "0"))
    }
}

const SCHEME_KEY: &str = "starcon.touch";
const HELP_KEY: &str = "starcon.aimhelp";

#[cfg(target_arch = "wasm32")]
fn load_pref(key: &str) -> Option<String> {
    web_sys::window()?.local_storage().ok().flatten()?.get_item(key).ok().flatten()
}
#[cfg(target_arch = "wasm32")]
fn save_pref(key: &str, value: &str) {
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.set_item(key, value);
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn load_pref(_: &str) -> Option<String> {
    None
}
#[cfg(not(target_arch = "wasm32"))]
fn save_pref(_: &str, _: &str) {}

fn save_prefs(scheme: Res<MobileScheme>, help: Res<AimHelp>) {
    if scheme.is_changed() && !scheme.is_added() {
        save_pref(SCHEME_KEY, scheme.key());
    }
    if help.is_changed() && !help.is_added() {
        save_pref(HELP_KEY, if help.0 { "1" } else { "0" });
    }
}

#[derive(Component)]
pub struct RematchButton;

/// Whether the controls are on. Off until the first touch.
#[derive(Resource, Debug, Default)]
pub struct TouchButtonsVisible(pub bool);

/// Everything the knob hides (and everything only shown in a match).
#[derive(Component)]
pub struct TouchButtonCluster;

/// The finger holding a thumb stick.
#[derive(Clone, Copy, Debug)]
struct Stick {
    id: u64,
    /// Centre; moves along when the finger goes past the rim.
    origin: Vec2,
    pos: Vec2,
}

impl Stick {
    /// Deflection, y up, length 0..1.
    fn vec(&self) -> Vec2 {
        let d = (self.pos - self.origin) / STICK_R;
        Vec2::new(d.x, -d.y).clamp_length_max(1.0)
    }
}

/// Which finger is doing what.
#[derive(Resource, Default)]
pub struct Fingers {
    left: Option<Stick>,
    right: Option<Stick>,
    /// Fingers used by the controls, so the camera's pinch leaves them be.
    pub busy: Vec<u64>,
    /// Buttons down now, and until when a short tap still counts (a tap can
    /// be shorter than a frame, or fall between two simulation ticks).
    down: Vec<(TouchAction, f64)>,
    /// Tilt: the left side is held, which thrusts like GO does.
    hold: bool,
    /// The steering finger has the engine on: the stick's rim lights up.
    thrusting: bool,
}

/// Left (false) or right (true) stick: rim and knob.
#[derive(Component, Clone, Copy)]
struct StickArt {
    right: bool,
    knob: bool,
}

#[derive(Component)]
struct ButtonCluster;

pub struct MobileControlsPlugin;

impl Plugin for MobileControlsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TouchButtonsVisible>()
            .init_resource::<MobileScheme>()
            .init_resource::<AimHelp>()
            .init_resource::<TiltInput>()
            .init_resource::<Fingers>()
            .add_systems(Startup, (spawn_touch_controls, setup_tilt_listener))
            .init_resource::<TestShots>()
            .add_systems(Update, touch_test_start.run_if(in_state(AppState::MainMenu)))
            .add_systems(FixedUpdate, count_test_shots.run_if(in_state(AppState::InMatch)))
            .add_systems(
                Update,
                (
                    pump_tilt,
                    drive_virtual_input,
                    apply_visibility,
                    layout_buttons,
                    draw_controls,
                    show_rematch_button,
                    request_tilt_permission_on_enable,
                    save_prefs,
                )
                    .chain(),
            );
    }
}

// ------------------------------------------------------------------- tilt

/// Latest device tilt, refreshed from the browser's `deviceorientation`
/// event and rotated into the SCREEN's frame, so it reads correctly in
/// portrait and either landscape. `lr` is the left-right roll in
/// degrees as the player perceives it on screen (~[-90, 90]).
#[derive(Resource, Default)]
pub struct TiltInput {
    pub lr: f32,
}

/// Tilt (degrees) that is still level, and tilt for the full turn rate.
const TILT_DEAD_DEG: f32 = 3.0;
const TILT_FULL_TURN_DEG: f32 = 22.0;

#[cfg(target_arch = "wasm32")]
thread_local! {
    // Raw event angles in the device's natural (portrait) frame.
    static TILT_GAMMA: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    static TILT_BETA: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// Register a `deviceorientation` listener that stashes the latest tilt
/// in a thread-local; `pump_tilt` copies it into `TiltInput` each frame.
/// On Android / desktop sensor emulation this starts firing immediately;
/// on iOS it stays silent until `requestPermission` is granted.
#[cfg(target_arch = "wasm32")]
fn setup_tilt_listener() {
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;
    let Some(window) = web_sys::window() else { return };
    let cb = Closure::<dyn FnMut(web_sys::DeviceOrientationEvent)>::new(
        |e: web_sys::DeviceOrientationEvent| {
            if let Some(g) = e.gamma() {
                TILT_GAMMA.with(|c| c.set(g as f32));
            }
            if let Some(b) = e.beta() {
                TILT_BETA.with(|c| c.set(b as f32));
            }
        },
    );
    let _ = window
        .add_event_listener_with_callback("deviceorientation", cb.as_ref().unchecked_ref());
    cb.forget(); // keep the closure alive for the page's lifetime
}

#[cfg(not(target_arch = "wasm32"))]
fn setup_tilt_listener() {}

/// Current screen orientation angle (0/90/180/270), read via reflection
/// so we don't need extra web-sys features. Falls back to 0 (portrait).
#[cfg(target_arch = "wasm32")]
fn screen_orientation_angle() -> f32 {
    use wasm_bindgen::JsValue;
    let Some(win) = web_sys::window() else { return 0.0 };
    let get = |obj: &JsValue, key: &str| js_sys::Reflect::get(obj, &JsValue::from_str(key)).ok();
    get(&win, "screen")
        .and_then(|s| get(&s, "orientation"))
        .and_then(|o| get(&o, "angle"))
        .and_then(|a| a.as_f64())
        .unwrap_or(0.0) as f32
}

#[cfg(target_arch = "wasm32")]
fn pump_tilt(mut tilt: ResMut<TiltInput>) {
    let gamma = TILT_GAMMA.with(|c| c.get());
    let beta = TILT_BETA.with(|c| c.get());
    // DeviceOrientation angles are in the device's natural (portrait)
    // frame, so in landscape the player's left-right roll lands on
    // `beta`, not `gamma`. Rotate the (gamma, beta) tilt vector by the
    // screen orientation so `lr` is always the on-screen left-right
    // roll: portrait → gamma, landscape → ±beta.
    let theta = screen_orientation_angle().to_radians();
    let lr = gamma * theta.cos() + beta * theta.sin();
    if tilt.lr != lr {
        tilt.lr = lr;
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pump_tilt(_tilt: ResMut<TiltInput>) {}

/// iOS 13+ gates motion sensors behind `DeviceOrientationEvent
/// .requestPermission()`, which must be asked during a tap: when the
/// player picks Tilt, and (for a saved choice) at the first touches.
#[cfg(target_arch = "wasm32")]
fn request_tilt_permission_on_enable(scheme: Res<MobileScheme>, touches: Res<Touches>, mut asked: Local<u8>) {
    if *scheme != MobileScheme::Tilt || *asked >= 2 {
        return;
    }
    if !scheme.is_changed() && !touches.any_just_released() {
        return;
    }
    *asked += 1;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;
    let Some(window) = web_sys::window() else { return };
    if let Ok(doe) = js_sys::Reflect::get(&window, &JsValue::from_str("DeviceOrientationEvent")) {
        if let Ok(rp) = js_sys::Reflect::get(&doe, &JsValue::from_str("requestPermission")) {
            if rp.is_function() {
                let f: js_sys::Function = rp.unchecked_into();
                let _ = f.call0(&doe);
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn request_tilt_permission_on_enable(_scheme: Res<MobileScheme>) {}

// --------------------------------------------------------------- steering

/// Stick travel from centre to rim (logical px).
const STICK_R: f32 = 56.0;
/// Deflection below which a stick reads as centred.
const STICK_DEAD: f32 = 0.22;
/// Two-stage: deflection from which it thrusts.
const FULL_PUSH: f32 = 0.78;
/// Twin stick: right-stick deflection from which it fires.
const FIRE_PUSH: f32 = 0.86;
/// Twin stick: while aiming, thrust only if the nose is within 45 degrees
/// of where the left stick points (cosine).
const NOSE_ON_COURSE: f32 = 0.707;
/// Turn stick: angle off straight up that gives the full turn rate.
const STICK_FULL_TURN_DEG: f32 = 30.0;
/// Follow finger: closer than this it only turns / does nothing (px).
const FOLLOW_GO_PX: f32 = 80.0;
const FOLLOW_DEAD_PX: f32 = 22.0;
/// Extra reach around a button (px).
const SLOP: f32 = 14.0;
/// A tap counts for at least this long.
const MIN_TAP_S: f64 = 0.05;

/// The player's own ship, as far as steering cares.
#[derive(Clone, Copy, Debug)]
struct Me {
    pos: Vec2,
    vel: Vec2,
    forward: Vec2,
    speed_max: f32,
}

/// What the fingers are doing.
#[derive(Clone, Copy, Debug, Default)]
struct Hands {
    left: Option<Vec2>,
    right: Option<Vec2>,
    /// Finger relative to the ship on screen (px, y up).
    finger: Option<Vec2>,
    /// Left side held (Tilt).
    hold: bool,
    tilt_deg: f32,
    buttons: u8,
}

/// The input a scheme makes of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Steer {
    absolute: bool,
    /// Face `aim`, thrust only with `INPUT_THRUST`.
    coast: bool,
    aim: Vec2,
    turn: f32,
    buttons: u8,
}

/// Turn fingers into input. `target` is the way to the nearest enemy when
/// aim help is on.
fn steer(scheme: MobileScheme, h: &Hands, me: Option<Me>, target: Option<Vec2>) -> Steer {
    let push = |v: Option<Vec2>| v.filter(|v| v.length() > STICK_DEAD);
    let mut s = Steer { absolute: true, coast: true, buttons: h.buttons, ..default() };
    let left = push(h.left);
    match scheme {
        MobileScheme::Fly => {
            if let Some(d) = left {
                let dir = d.normalize();
                // Aim past the wanted velocity by as much as we're off it:
                // straight ahead once on course, into the drift otherwise.
                s.aim = me.map_or(dir, |m| {
                    let want = dir * m.speed_max;
                    (want * 2.0 - m.vel.clamp_length_max(m.speed_max * 1.4)).normalize_or(dir)
                });
                if me.is_none_or(|m| m.forward.dot(s.aim) > 0.6) {
                    s.buttons |= INPUT_THRUST;
                }
            }
        }
        MobileScheme::Aim => {
            if let Some(d) = left {
                s.aim = d.normalize();
                s.coast = false;
            }
        }
        MobileScheme::TwoStage => {
            if let Some(d) = left {
                s.aim = d.normalize();
                if d.length() > FULL_PUSH {
                    s.buttons |= INPUT_THRUST;
                }
            }
        }
        MobileScheme::GoButton => {
            if let Some(d) = left {
                s.aim = d.normalize();
            }
        }
        MobileScheme::Twin => {
            if let Some(d) = push(h.right) {
                s.aim = d.normalize();
                if d.length() > FIRE_PUSH {
                    s.buttons |= INPUT_FIRE;
                }
                // The ship has one nose, and the right stick has it: the
                // left one thrusts when that helps, else the ship coasts.
                let nose = me.map_or(s.aim, |m| m.forward);
                if left.is_some_and(|l| l.normalize().dot(nose) > NOSE_ON_COURSE) {
                    s.buttons |= INPUT_THRUST;
                }
            } else if let Some(d) = left {
                s.aim = d.normalize();
                s.coast = false;
            }
        }
        MobileScheme::Follow => {
            if let Some(d) = h.finger.filter(|d| d.length() > FOLLOW_DEAD_PX) {
                s.aim = d.normalize();
                if d.length() > FOLLOW_GO_PX {
                    s.buttons |= INPUT_THRUST;
                }
            }
        }
        MobileScheme::Tilt => {
            s.absolute = false;
            s.coast = false;
            let over = (h.tilt_deg.abs() - TILT_DEAD_DEG).max(0.0) / (TILT_FULL_TURN_DEG - TILT_DEAD_DEG);
            // Roll right (+) turns right (−).
            s.turn = -over.min(1.0) * h.tilt_deg.signum();
            if h.hold {
                s.buttons |= INPUT_THRUST;
            }
        }
        MobileScheme::Turn => {
            s.absolute = false;
            s.coast = false;
            if let Some(d) = left {
                let off = d.x.atan2(d.y); // 0 = straight up, + = right
                s.turn = (-off / STICK_FULL_TURN_DEG.to_radians()).clamp(-1.0, 1.0);
                if d.y > STICK_DEAD {
                    s.buttons |= INPUT_THRUST;
                }
            }
        }
    }
    // Digital turn bits for systems that read them (Supox strafe, the
    // Inertial release edge).
    if s.turn.abs() > 0.15 {
        s.buttons |= if s.turn > 0.0 { INPUT_LEFT } else { INPUT_RIGHT };
    }
    let idle = s.aim == Vec2::ZERO && s.turn == 0.0;
    if let Some(t) = target.filter(|_| idle && s.buttons & INPUT_FIRE != 0) {
        s.absolute = true;
        s.coast = true;
        s.aim = t.normalize_or_zero();
    }
    s
}

/// Holding SPECIAL locks these hulls and turns a turret instead.
fn special_turns_turret(class: ShipClass) -> bool {
    matches!(class, ShipClass::Orzne | ShipClass::Taumc | ShipClass::Trige)
}

/// Fit stick steering to ships that do more than turn with the turn keys.
fn fit_ship(s: &mut Steer, h: &Hands, me: Me, class: ShipClass) {
    if !s.absolute {
        return;
    }
    if special_turns_turret(class) && s.buttons & INPUT_SPECIAL != 0 {
        // The stick is the turret's: point it exactly there, and don't fly
        // off on a full push (GO still thrusts).
        if let Some(d) = h.right.or(h.left).or(h.finger).filter(|d| d.length() > STICK_DEAD) {
            s.aim = d.normalize();
        }
        s.coast = true;
        s.buttons = (s.buttons & !INPUT_THRUST) | (h.buttons & INPUT_THRUST);
    } else if s.aim != Vec2::ZERO {
        // Side thrusters, strafing, banking and the like read the turn
        // keys: hold the one that turns toward the stick.
        let off = me.forward.angle_to(s.aim);
        if off.abs() > 0.1 {
            s.buttons |= if off > 0.0 { INPUT_LEFT } else { INPUT_RIGHT };
        }
    }
}

/// One finger (or the mouse) on the screen, in logical px.
struct Finger {
    id: u64,
    start: Vec2,
    pos: Vec2,
    new: bool,
}

const MOUSE: u64 = u64::MAX;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn drive_virtual_input(
    mut virt: ResMut<VirtualInput>,
    mut visible: ResMut<TouchButtonsVisible>,
    scheme: Res<MobileScheme>,
    mut fingers: ResMut<Fingers>,
    (help, tilt, state, time, local, settings): (
        Res<AimHelp>,
        Res<TiltInput>,
        Res<State<AppState>>,
        Res<Time<Real>>,
        Res<crate::netcode::LocalHandle>,
        Res<crate::settings_menu::SettingsMenuOpen>,
    ),
    touches: Res<Touches>,
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window>,
    buttons: Query<(&TouchAction, &ComputedNode, &UiGlobalTransform, &InheritedVisibility)>,
    other_ui: Query<
        (&ComputedNode, &UiGlobalTransform, &InheritedVisibility),
        (Or<(With<Button>, With<crate::settings_menu::SettingsPanel>)>, Without<TouchAction>),
    >,
    ships: Query<(&Ship, &Position, &LinearVelocity, &Rotation, &ShipPhysicsDerived, &GlobalTransform, Has<Invisible>, &ShipClass)>,
    boss: Query<&Position, With<BossHealth>>,
    camera: Query<(&Camera, &GlobalTransform), With<crate::starfield::PrimaryCamera>>,
    mut mouse_start: Local<Option<Vec2>>,
    mut seen_touch: Local<bool>,
    (mut log_in, shots, turrets, bolts): (Local<f32>, Res<TestShots>, Query<&crate::ship::OrzTurret>, Query<(&crate::ship::Projectile, &LinearVelocity)>),
) {
    let Ok(window) = windows.single() else { return };
    let (w, h, scale) = (window.width(), window.height(), window.scale_factor());
    let now = time.elapsed_secs_f64();
    let in_match = *state.get() == AppState::InMatch;

    // A touch means a touch screen: bring the controls up (once, so the
    // player can still put them away).
    if touches.any_just_pressed() && !*seen_touch {
        *seen_touch = true;
        visible.0 = true;
    }

    let mut on_screen: Vec<Finger> = touches
        .iter()
        .map(|t| Finger { id: t.id(), start: t.start_position(), pos: t.position(), new: touches.just_pressed(t.id()) })
        .collect();
    // Browsers also send a mouse press for a tap; ignore it then.
    let click = mouse.pressed(MouseButton::Left) && on_screen.is_empty() && !touches.any_just_released();
    match window.cursor_position().filter(|_| click) {
        Some(p) => {
            let new = mouse_start.is_none();
            let start = *mouse_start.get_or_insert(p);
            on_screen.push(Finger { id: MOUSE, start, pos: p, new });
        }
        None => *mouse_start = None,
    }
    on_screen.sort_by_key(|f| f.id);

    let hit = |node: &ComputedNode, gt: &UiGlobalTransform, p: Vec2, slop: f32| {
        let d = (p * scale - gt.translation).abs() - node.size() * 0.5;
        d.max(Vec2::ZERO).length() <= slop * scale
    };
    let on_button = |p: Vec2| buttons.iter().any(|(_, n, gt, v)| v.get() && hit(n, gt, p, 0.0));
    let on_other = |p: Vec2| other_ui.iter().any(|(n, gt, v)| v.get() && hit(n, gt, p, 0.0));

    // Sticks: keep the finger that has one, or give one to a new finger on
    // that side of the screen that isn't on a button.
    let controls = visible.0 && in_match && !settings.0;
    let stick_scheme = !matches!(*scheme, MobileScheme::Follow | MobileScheme::Tilt);
    let f = &mut *fingers;
    for right in [false, true] {
        let wanted = controls && if right { *scheme == MobileScheme::Twin } else { stick_scheme };
        let taken = f.busy.clone();
        let slot = if right { &mut f.right } else { &mut f.left };
        let held = slot.filter(|_| wanted).and_then(|s| on_screen.iter().find(|x| x.id == s.id).map(|x| (s, x.pos)));
        *slot = held.map(|(mut s, pos)| {
            s.pos = pos;
            let d = pos - s.origin;
            if d.length() > STICK_R {
                s.origin = pos - d.normalize() * STICK_R;
            }
            s
        });
        if slot.is_none() && wanted {
            let rest = stick_rest(right, w, h);
            *slot = on_screen
                .iter()
                .find(|x| {
                    x.new
                        && !taken.contains(&x.id)
                        && ((x.start.x > w * 0.5) == right)
                        && x.start.y > 60.0
                        && !on_button(x.start)
                        && !on_other(x.start)
                        && (x.id != MOUSE || x.start.distance(rest) < STICK_R * 1.5)
                })
                .map(|x| Stick { id: x.id, origin: x.start, pos: x.pos });
        }
    }

    // Buttons: every finger that isn't on a stick, against every button.
    let stick_ids = [f.left.map(|s| s.id), f.right.map(|s| s.id)];
    let mut busy: Vec<u64> = stick_ids.iter().flatten().copied().collect();
    let mut down: Vec<TouchAction> = Vec::new();
    for finger in on_screen.iter().filter(|x| !stick_ids.contains(&Some(x.id)) && !on_other(x.start)) {
        for (action, node, gt, vis) in &buttons {
            if !vis.get() {
                continue;
            }
            let ok = if action.slides() {
                hit(node, gt, finger.pos, SLOP)
            } else {
                hit(node, gt, finger.start, SLOP * 0.4) && hit(node, gt, finger.pos, SLOP)
            };
            if ok {
                busy.push(finger.id);
                if !down.contains(action) {
                    down.push(*action);
                }
            }
        }
    }
    let was: Vec<TouchAction> = f.down.iter().map(|d| d.0).collect();
    let edge = |a: TouchAction| down.contains(&a) && !was.contains(&a);
    let toggle = edge(TouchAction::ToggleButtons);
    let edges = [TouchAction::Ultimate, TouchAction::CycleNext, TouchAction::CyclePrev, TouchAction::Rematch].map(edge);
    f.down.retain_mut(|(a, until)| down.contains(a) || now < *until);
    for a in &down {
        if !was.contains(a) {
            f.down.push((*a, now + MIN_TAP_S));
        }
    }

    // A free finger: where the ship should go (Follow) or the throttle (Tilt).
    let free = |left_half: bool| {
        on_screen.iter().find(|x| {
            !busy.contains(&x.id) && x.start.y > 60.0 && (!left_half || x.start.x < w * 0.5) && !on_other(x.start) && x.id != MOUSE
        })
    };
    let me_ship = ships.iter().find(|s| s.0.player_slot == local.0);
    let me = me_ship.map(|(_, p, v, r, d, _, _, _)| Me {
        pos: p.0,
        vel: v.0,
        forward: Vec2::new(-r.sin, r.cos),
        speed_max: d.speed_max,
    });
    let mut hands = Hands {
        left: f.left.map(|s| s.vec()),
        right: f.right.map(|s| s.vec()),
        tilt_deg: tilt.lr,
        buttons: f.down.iter().fold(0, |b, (a, _)| b | a.mask()),
        ..default()
    };
    let mut free_id = None;
    if controls && *scheme == MobileScheme::Follow {
        let at = me_ship.zip(camera.single().ok()).and_then(|(s, (c, gt))| c.world_to_viewport(gt, s.5.translation()).ok());
        if let (Some(x), Some(at)) = (free(false), at) {
            free_id = Some(x.id);
            hands.finger = Some(Vec2::new(x.pos.x - at.x, at.y - x.pos.y));
        }
    } else if controls && *scheme == MobileScheme::Tilt {
        if let Some(x) = free(true) {
            free_id = Some(x.id);
            hands.hold = true;
        }
    }
    busy.extend(free_id);
    f.hold = hands.hold;
    f.busy = busy;

    let target = me.filter(|_| help.0).and_then(|m| {
        ships
            .iter()
            .filter(|s| crate::ship::hostile(local.0, s.0.player_slot) && !s.6)
            .map(|s| s.1 .0)
            .chain(boss.iter().map(|p| p.0))
            .map(|p| crate::physics::min_image(p - m.pos))
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
    });
    let mut s = if controls {
        steer(*scheme, &hands, me, target)
    } else {
        Steer { buttons: hands.buttons, ..default() }
    };

    if let Some((m, class)) = me.zip(me_ship.map(|x| *x.7)) {
        fit_ship(&mut s, &hands, m, class);
    }

    f.thrusting = s.buttons & INPUT_THRUST != 0 || (s.absolute && !s.coast && s.aim != Vec2::ZERO);
    let target_key = if f.down.iter().any(|d| d.0 == TouchAction::Target) { FLAG_TARGET_NEXT } else { 0 };
    *virt = VirtualInput {
        held: PlayerInput { buttons: s.buttons, flags: target_key, ..default() },
        ultimate_just_pressed: edges[0],
        cycle_next_just_pressed: edges[1],
        cycle_prev_just_pressed: edges[2],
        rematch_just_pressed: edges[3],
        turn: s.turn,
        absolute: s.absolute,
        coast: s.coast,
        aim: s.aim,
    };
    if toggle {
        visible.0 = !visible.0;
    }

    // `?touchtest=`: what the harness checks.
    if let Some(m) = me.filter(|_| touch_test().is_some()) {
        *log_in -= time.delta_secs();
        let to_enemy = ships
            .iter()
            .find(|s| s.0.player_slot != local.0)
            .map_or(Vec2::ZERO, |s| crate::physics::min_image(s.1 .0 - m.pos).normalize_or_zero());
        if *log_in <= 0.0 {
            *log_in = 0.1;
            let turret = turrets.iter().next().map_or(0.0, |t| t.offset_rad);
            let shot = bolts.iter().next().map_or(Vec2::ZERO, |b| b.1 .0.normalize_or_zero());
            info!(
                "touch: scheme={} fingers={} buttons={} turn={:.2} aim=({:.2},{:.2}) fwd=({:.2},{:.2}) vel=({:.0},{:.0}) max={:.0} pos=({:.0},{:.0}) taps={} enemy=({:.2},{:.2}) turret={:.2} shot=({:.2},{:.2})",
                scheme.key(), on_screen.len(), s.buttons, s.turn, s.aim.x, s.aim.y, m.forward.x, m.forward.y, m.vel.x, m.vel.y, m.speed_max, m.pos.x, m.pos.y, shots.0, to_enemy.x, to_enemy.y, turret, shot.x, shot.y
            );
        }
    }
}

/// `?touchtest=`: FIRE presses the simulation got.
#[derive(Resource, Default)]
struct TestShots(u32);

fn count_test_shots(inputs: Res<crate::input::SlotInputs>, mut shots: ResMut<TestShots>) {
    if touch_test().is_some() && inputs.just_pressed(0, INPUT_FIRE) {
        shots.0 += 1;
    }
}

fn touch_test() -> Option<&'static str> {
    static SHIPS: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    SHIPS.get_or_init(|| crate::physics::url_param("touchtest")).as_deref()
}

/// `?touchtest=SHIP,SHIP`: straight into a match against a second player
/// who never touches the keys, logging `touch:` lines.
fn touch_test_start(
    mut done: Local<bool>,
    mut config: ResMut<crate::ship::MatchConfig>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(codes) = touch_test().filter(|_| !*done) else { return };
    *done = true;
    let mut ships = codes.split(',').filter_map(|c| crate::ship::ALL_CLASSES.iter().copied().find(|k| k.code() == c));
    let (Some(a), Some(b)) = (ships.next(), ships.next()) else { return };
    *config = crate::ship::MatchConfig::local_two(a, b);
    next.set(AppState::InMatch);
}

// ------------------------------------------------------------------- look

const CHIP_BTN: f32 = 34.0;
const MARGIN: f32 = 16.0;
const CLUSTER_W: f32 = 210.0;
const CLUSTER_H: f32 = 190.0;
const KNOB: f32 = 58.0;
/// The HUD column while the controls are up (`hud::HUD_WIDTH_COMPACT`).
const HUD_W: f32 = 132.0;

/// Where a stick waits while nobody holds it.
fn stick_rest(right: bool, w: f32, h: f32) -> Vec2 {
    if right {
        let (r, b) = cluster_offset(w, h);
        Vec2::new(w - r - STICK_R - 6.0, h - b - STICK_R - 6.0)
    } else {
        Vec2::new(MARGIN + STICK_R + 10.0, h - MARGIN - STICK_R - 10.0)
    }
}

/// Right and bottom inset of the button cluster: beside the HUD column in
/// landscape, above its bottom panel in portrait (too narrow for beside).
fn cluster_offset(w: f32, h: f32) -> (f32, f32) {
    if w < h {
        (MARGIN, 150.0)
    } else {
        (HUD_W + 12.0, MARGIN)
    }
}

fn button_color(a: TouchAction) -> Color {
    match a {
        TouchAction::Fire => Color::srgb(1.0, 0.45, 0.25),
        TouchAction::Special => Color::srgb(0.68, 0.38, 1.0),
        TouchAction::Go => Color::srgb(0.30, 0.75, 1.0),
        TouchAction::Ultimate => Color::srgb(1.0, 0.82, 0.25),
        TouchAction::Target | TouchAction::CyclePrev | TouchAction::CycleNext | TouchAction::Rematch => {
            Color::srgb(0.35, 0.9, 0.55)
        }
        TouchAction::ToggleButtons => Color::srgb(0.6, 0.65, 0.75),
    }
}

fn spawn_touch_controls(mut commands: Commands) {
    // Sticks: soft round base with a knob, placed by `draw_controls`.
    for right in [false, true] {
        for knob in [false, true] {
            let size = if knob { KNOB } else { STICK_R * 2.0 };
            commands.spawn((
                TouchButtonCluster,
                StickArt { right, knob },
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Px(size),
                    height: Val::Px(size),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BackgroundColor::default(),
                BorderColor::default(),
                BoxShadow::default(),
                Visibility::Hidden,
                ZIndex(knob as i32),
            ));
        }
    }

    // Thumb buttons, placed by `layout_buttons`.
    commands
        .spawn((
            TouchButtonCluster,
            ButtonCluster,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Px(CLUSTER_W),
                height: Val::Px(CLUSTER_H),
                ..default()
            },
            Visibility::Hidden,
        ))
        .with_children(|c| {
            for (a, font) in [
                (TouchAction::Fire, 20.0),
                (TouchAction::Special, 16.0),
                (TouchAction::Go, 20.0),
                (TouchAction::Ultimate, 14.0),
                (TouchAction::Target, 13.0),
            ] {
                spawn_button(c, a, Node { position_type: PositionType::Absolute, ..default() }, font);
            }
        });

    // Top centre: ship cycling.
    let chips = CHIP_BTN * 2.0 + 10.0;
    commands
        .spawn((
            TouchButtonCluster,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(MARGIN),
                left: Val::Percent(50.0),
                margin: UiRect::left(Val::Px(-chips * 0.5)),
                column_gap: Val::Px(10.0),
                ..default()
            },
            Visibility::Hidden,
        ))
        .with_children(|row| {
            for a in [TouchAction::CyclePrev, TouchAction::CycleNext] {
                spawn_button(row, a, sized(CHIP_BTN), 15.0);
            }
        });

    // The knob that shows / hides the rest.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(MARGIN),
            left: Val::Px(MARGIN),
            ..default()
        })
        .with_children(|root| spawn_button(root, TouchAction::ToggleButtons, sized(30.0), 18.0));

    // REMATCH, bottom centre, only between rounds and whether or not the
    // controls are up.
    commands
        .spawn((
            RematchButton,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(90.0),
                left: Val::Percent(50.0),
                margin: UiRect::left(Val::Px(-90.0)),
                ..default()
            },
        ))
        .with_children(|root| {
            spawn_button(root, TouchAction::Rematch, Node { width: Val::Px(180.0), height: Val::Px(56.0), ..default() }, 20.0);
        });
}

fn sized(px: f32) -> Node {
    Node { width: Val::Px(px), height: Val::Px(px), ..default() }
}

fn spawn_button(parent: &mut ChildSpawnerCommands, action: TouchAction, node: Node, font: f32) {
    parent
        .spawn((
            Button,
            action,
            Node {
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.5)),
                border_radius: BorderRadius::MAX,
                ..node
            },
            BackgroundColor::default(),
            BorderColor::default(),
            BoxShadow::default(),
        ))
        .with_children(|b| {
            b.spawn((
                Text::new(action.label()),
                TextFont::from_font_size(font),
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.9)),
            ));
        });
}

/// Size and place of a thumb button in the cluster (diameter, right,
/// bottom); `None` = not used by this scheme.
fn button_place(scheme: MobileScheme, a: TouchAction) -> Option<(f32, f32, f32)> {
    let twin = scheme == MobileScheme::Twin;
    let go = scheme == MobileScheme::GoButton;
    Some(match a {
        TouchAction::Fire if twin => return None,
        TouchAction::Fire => (88.0, 0.0, 0.0),
        TouchAction::Special if twin => (70.0, 134.0, 0.0),
        TouchAction::Special => (70.0, 98.0, 0.0),
        TouchAction::Go if go => (80.0, 4.0, 98.0),
        // Under the left thumb: `layout_buttons` moves it there.
        TouchAction::Go if scheme == MobileScheme::Tilt => (100.0, 0.0, 0.0),
        TouchAction::Ultimate if twin => (52.0, 128.0, 84.0),
        TouchAction::Ultimate if go => (52.0, 94.0, 84.0),
        TouchAction::Ultimate => (52.0, 72.0, 92.0),
        TouchAction::Target if twin => (46.0, 66.0, 130.0),
        TouchAction::Target if go => (46.0, 152.0, 76.0),
        TouchAction::Target => (46.0, 134.0, 78.0),
        _ => return None,
    })
}

fn layout_buttons(
    scheme: Res<MobileScheme>,
    windows: Query<&Window>,
    mut cluster: Query<&mut Node, (With<ButtonCluster>, Without<TouchAction>)>,
    mut buttons: Query<(&TouchAction, &mut Node)>,
    mut last: Local<Option<(MobileScheme, Vec2)>>,
) {
    let Ok(win) = windows.single() else { return };
    let key = (*scheme, win.size());
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    let (right, bottom) = cluster_offset(win.width(), win.height());
    for mut n in &mut cluster {
        n.right = Val::Px(right);
        n.bottom = Val::Px(bottom);
    }
    for (a, mut n) in &mut buttons {
        if !matches!(a, TouchAction::Fire | TouchAction::Special | TouchAction::Go | TouchAction::Ultimate | TouchAction::Target) {
            continue;
        }
        match button_place(*scheme, *a) {
            Some((d, mut r, mut b)) => {
                if *a == TouchAction::Go && *scheme == MobileScheme::Tilt {
                    let at = stick_rest(false, win.width(), win.height());
                    r = win.width() - right - at.x - d * 0.5;
                    b = win.height() - bottom - at.y - d * 0.5;
                }
                n.display = Display::Flex;
                (n.width, n.height, n.right, n.bottom) = (Val::Px(d), Val::Px(d), Val::Px(r), Val::Px(b));
            }
            None => n.display = Display::None,
        }
    }
}

/// Sticks under the fingers, buttons lit while pressed.
fn draw_controls(
    fingers: Res<Fingers>,
    scheme: Res<MobileScheme>,
    windows: Query<&Window>,
    mut art: Query<(&StickArt, &mut Node, &mut BackgroundColor, &mut BorderColor, &mut BoxShadow), Without<TouchAction>>,
    mut buttons: Query<(&TouchAction, &mut BackgroundColor, &mut BorderColor, &mut BoxShadow)>,
    fleet: Res<crate::melee::FleetMatch>,
    meter: Res<crate::hypermeter::HyperMeter>,
    local: Option<Res<crate::netcode::LocalHandle>>,
) {
    let Ok(win) = windows.single() else { return };
    for (a, mut node, mut bg, mut border, mut glow) in &mut art {
        let stick = if a.right { fingers.right } else { fingers.left };
        let used = if a.right {
            *scheme == MobileScheme::Twin
        } else {
            !matches!(*scheme, MobileScheme::Follow | MobileScheme::Tilt)
        };
        let show = if used { Display::Flex } else { Display::None };
        let centre = stick.map_or(stick_rest(a.right, win.width(), win.height()), |s| s.origin);
        let v = stick.map_or(Vec2::ZERO, |s| s.vec());
        let thrust = !a.right && stick.is_some() && fingers.thrusting;
        let (r, at) = if a.knob {
            (KNOB * 0.5, centre + Vec2::new(v.x, -v.y) * STICK_R)
        } else {
            // The rim jumps outward when the engine lights.
            (if thrust { STICK_R * 1.14 } else { STICK_R }, centre)
        };
        let (left, top) = (Val::Px(at.x - r), Val::Px(at.y - r));
        if node.left != left || node.top != top || node.display != show {
            (node.left, node.top, node.display) = (left, top, show);
            (node.width, node.height) = (Val::Px(r * 2.0), Val::Px(r * 2.0));
            node.border = UiRect::all(Val::Px(if thrust && !a.knob { 3.5 } else { 1.5 }));
        }
        let tint = if thrust { Color::srgb(1.0, 0.62, 0.22) } else if a.right { Color::srgb(1.0, 0.55, 0.35) } else { Color::srgb(0.45, 0.72, 1.0) };
        let firing = thrust || (a.right && v.length() > FIRE_PUSH);
        let (fill, rim, light) = match (stick.is_some(), a.knob) {
            (true, true) if firing => (0.75, 1.0, 0.60),
            (true, false) if firing => (0.06, 1.0, 0.22),
            (true, true) => (0.45, 0.80, 0.35),
            (true, false) => (0.07, 0.40, 0.10),
            (false, true) => (0.16, 0.35, 0.0),
            (false, false) => (0.04, 0.20, 0.0),
        };
        paint(tint, fill, rim, light, &mut bg, &mut border, &mut glow);
    }
    for (a, mut bg, mut border, mut glow) in &mut buttons {
        let on = fingers.down.iter().any(|d| d.0 == *a) || (*a == TouchAction::Go && fingers.hold);
        let c = button_color(*a);
        // In an open battle the hyper button lights up once it is earned.
        let earned = *a == TouchAction::Ultimate && fleet.endless;
        let (fill, rim, light) = match (on, earned) {
            (true, _) => (0.50, 0.90, 0.40),
            (_, true) if meter.ready(local.as_ref().map_or(0, |l| l.0)) => (0.45, 1.0, 0.70),
            (_, true) => (0.04, 0.18, 0.0),
            _ => (0.13, 0.42, 0.0),
        };
        paint(c, fill, rim, light, &mut bg, &mut border, &mut glow);
    }
}

/// Fill, rim and soft glow of one round control, at these opacities.
fn paint(c: Color, fill: f32, rim: f32, light: f32, bg: &mut Mut<BackgroundColor>, border: &mut Mut<BorderColor>, glow: &mut Mut<BoxShadow>) {
    let fill = c.with_alpha(fill);
    if bg.0 != fill {
        bg.0 = fill;
        **border = BorderColor::all(c.with_alpha(rim));
        **glow = BoxShadow::new(c.with_alpha(light), Val::Px(0.0), Val::Px(0.0), Val::Px(0.0), Val::Px(16.0));
    }
}

/// Reveal the REMATCH button only during PostMatch.
fn show_rematch_button(
    phase: Res<crate::hud::MatchPhase>,
    mut q: Query<&mut Visibility, With<RematchButton>>,
) {
    if !phase.is_changed() {
        return;
    }
    let target = if *phase == crate::hud::MatchPhase::PostMatch { Visibility::Visible } else { Visibility::Hidden };
    for mut v in &mut q {
        *v = target;
    }
}

/// The controls show in a match, while they're on and the settings panel
/// (which covers the stick) is closed.
fn apply_visibility(
    visible: Res<TouchButtonsVisible>,
    state: Res<State<AppState>>,
    settings: Res<crate::settings_menu::SettingsMenuOpen>,
    mut clusters: Query<&mut Visibility, With<TouchButtonCluster>>,
) {
    let target = if visible.0 && *state.get() == AppState::InMatch && !settings.0 { Visibility::Visible } else { Visibility::Hidden };
    for mut v in &mut clusters {
        if *v != target {
            *v = target;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me(vel: Vec2) -> Option<Me> {
        Some(Me { pos: Vec2::ZERO, vel, forward: Vec2::Y, speed_max: 100.0 })
    }
    fn left(v: Vec2) -> Hands {
        Hands { left: Some(v), ..default() }
    }

    #[test]
    fn fly_leans_against_the_drift_and_settles_on_course() {
        let s = steer(MobileScheme::Fly, &left(Vec2::Y), me(Vec2::new(0.0, 100.0)), None);
        assert!(s.aim.distance(Vec2::Y) < 1e-4 && s.buttons & INPUT_THRUST != 0);
        // Drifting right: point left of up.
        let s = steer(MobileScheme::Fly, &left(Vec2::Y), me(Vec2::new(80.0, 0.0)), None);
        assert!(s.aim.x < -0.2 && s.aim.y > 0.8);
    }

    #[test]
    fn two_stage_is_the_default_and_first_in_the_list() {
        assert_eq!(MobileScheme::default(), MobileScheme::TwoStage);
        assert_eq!(MobileScheme::ALL[0].0, MobileScheme::TwoStage);
    }

    #[test]
    fn special_gives_the_stick_to_the_turret() {
        // Pushed all the way left with SPEC held; `me` faces up.
        let h = Hands { left: Some(-Vec2::X), buttons: INPUT_SPECIAL, ..default() };
        let fit = |scheme, class| {
            let m = me(Vec2::new(0.0, 90.0));
            let mut s = steer(scheme, &h, m, None);
            fit_ship(&mut s, &h, m.unwrap(), class);
            s
        };
        for scheme in [MobileScheme::TwoStage, MobileScheme::Fly, MobileScheme::Aim] {
            let s = fit(scheme, ShipClass::Orzne);
            assert_eq!((s.aim, s.coast, s.buttons), (-Vec2::X, true, INPUT_SPECIAL));
        }
        // Everyone else flies on, with the turn key that matches.
        let s = fit(MobileScheme::TwoStage, ShipClass::Earcr);
        assert_eq!(s.buttons, INPUT_SPECIAL | INPUT_THRUST | INPUT_LEFT);
    }

    #[test]
    fn two_stage_only_thrusts_on_a_full_push() {
        let go = |v: f32| steer(MobileScheme::TwoStage, &left(Vec2::X * v), me(Vec2::ZERO), None);
        assert_eq!(go(0.5).buttons & INPUT_THRUST, 0);
        assert_eq!(go(0.5).aim, Vec2::X);
        assert_ne!(go(1.0).buttons & INPUT_THRUST, 0);
        assert!(go(1.0).coast);
        assert_eq!(go(0.1).aim, Vec2::ZERO);
    }

    #[test]
    fn right_stick_aims_and_only_fires_at_its_edge() {
        // `me` faces up.
        let go = |l: Vec2, r: Vec2| {
            let s = steer(MobileScheme::Twin, &Hands { left: Some(l), right: Some(r), ..default() }, me(Vec2::ZERO), None);
            (s.aim, s.buttons, s.coast)
        };
        assert_eq!(go(Vec2::X, Vec2::Y * 0.6), (Vec2::Y, 0, true)); // aims, coasts
        assert_eq!(go(Vec2::X, Vec2::Y), (Vec2::Y, INPUT_FIRE, true));
        assert_eq!(go(Vec2::Y, Vec2::Y * 0.6), (Vec2::Y, INPUT_THRUST, true));
        assert_eq!(go(Vec2::Y, Vec2::Y), (Vec2::Y, INPUT_THRUST | INPUT_FIRE, true));
    }

    #[test]
    fn aim_help_only_acts_with_fire_held_and_no_steering() {
        let t = Some(Vec2::new(300.0, 0.0));
        let fire = Hands { buttons: INPUT_FIRE, ..default() };
        for (scheme, _) in MobileScheme::ALL {
            let s = steer(scheme, &fire, me(Vec2::ZERO), t);
            assert_eq!((s.aim, s.absolute, s.coast), (Vec2::X, true, true), "{scheme:?}");
            assert_eq!(steer(scheme, &Hands::default(), me(Vec2::ZERO), t).aim, Vec2::ZERO);
        }
        let s = steer(MobileScheme::Aim, &Hands { left: Some(Vec2::Y), ..fire }, me(Vec2::ZERO), t);
        assert_eq!(s.aim, Vec2::Y);
    }

    #[test]
    fn tilt_right_turns_right_and_level_is_still() {
        let t = |deg: f32| steer(MobileScheme::Tilt, &Hands { tilt_deg: deg, ..default() }, None, None).turn;
        assert_eq!(t(2.0), 0.0);
        assert!(t(12.0) < 0.0 && t(12.0) > -1.0);
        assert_eq!(t(-40.0), 1.0);
    }
}
