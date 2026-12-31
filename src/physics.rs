//! Physics integration. Owned by Avian 2D (XPBD).
//!
//! Avian's `PhysicsSchedule` runs in `FixedPreUpdate`, i.e. at the start
//! of every simulation tick, before the gameplay systems in
//! `FixedUpdate`. That ordering means the collision messages physics
//! writes (`CollisionStart`) are consumed by gameplay in the same tick,
//! so nothing is "in flight" across a tick boundary — required for
//! rollback (see `crate::rollback`), which restores state at tick
//! boundaries and can't restore message-reader cursors.

use avian2d::prelude::*;
use bevy::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Roomy (non-default) arena: wraps at ±this value on each axis.
///
/// Sized at twice the original 1500 so the torus wraps over a longer
/// distance — duels (and the lumbering capital-ship boss) get room to
/// manoeuvre without the world flipping under you too quickly. The
/// camera auto-fits and the starfield/minimap key off `arena_half()`,
/// so nothing else needs hand-tuning when it changes.
pub const CLASSIC_ARENA_HALF: f32 = 3000.0;

/// Canonical TW-Light arena: `server.ini` `[Game] MapSize = 3840`
/// (1 wu = 1 TW-Light pixel), i.e. ±1920.
pub const CANON_ARENA_HALF: f32 = 1920.0;

/// Half-extent of the arena for the current match. Set once at match
/// start (`ship::spawn_match`) from the Arena setting and constant for the
/// whole match, so rollback never needs to restore it; every peer picks
/// the same value because the setting is part of the signaling room key.
static ARENA_HALF_BITS: AtomicU32 = AtomicU32::new(0x44F0_0000); // 1920.0
static ARENA_CANON: AtomicBool = AtomicBool::new(true);
/// Mirror of `ArenaSetting.canon` for code without resource access
/// (the signaling room key).
static ARENA_PREF_CANON: AtomicBool = AtomicBool::new(true);

/// The player's Arena preference (not the live match's layout).
pub fn arena_pref_canon() -> bool {
    ARENA_PREF_CANON.load(Ordering::Relaxed)
}

/// Arena wraps at ±this value on each axis.
pub fn arena_half() -> f32 {
    f32::from_bits(ARENA_HALF_BITS.load(Ordering::Relaxed))
}

/// Full wrap period on each axis — the arena is a torus of this size.
pub fn arena_size() -> f32 {
    arena_half() * 2.0
}

/// True when the current match uses the canonical TW-Light layout
/// (3840 map, centred planet, random spawns, 4 asteroids).
pub fn arena_canon() -> bool {
    ARENA_CANON.load(Ordering::Relaxed)
}

/// Training-only arena half-extent override; 0 = use the normal layout.
#[cfg(feature = "train")]
static TRAIN_ARENA_HALF_BITS: AtomicU32 = AtomicU32::new(0);

/// Set the training arena override (applied at the next `set_arena`).
#[cfg(feature = "train")]
pub fn set_train_arena_half(half: f32) {
    TRAIN_ARENA_HALF_BITS.store(half.max(0.0).to_bits(), Ordering::Relaxed);
}

/// Choose the arena layout for the match about to start.
pub fn set_arena(canon: bool) {
    let half = if canon { CANON_ARENA_HALF } else { CLASSIC_ARENA_HALF };
    // Training-only override (train_env `reset` `"arena_half"`): a smaller
    // canon-layout arena. Not compiled into the game.
    #[cfg(feature = "train")]
    let (canon, half) = match f32::from_bits(TRAIN_ARENA_HALF_BITS.load(Ordering::Relaxed)) {
        o if o > 0.0 => (true, o),
        _ => (canon, half),
    };
    ARENA_HALF_BITS.store(half.to_bits(), Ordering::Relaxed);
    ARENA_CANON.store(canon, Ordering::Relaxed);
}

/// The player's Arena preference (menu setting, saved locally).
/// `canon = true` (the original TW-Light map) is the default; `false` is
/// the roomier ±3000 arena.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaSetting {
    pub canon: bool,
}

impl Default for ArenaSetting {
    fn default() -> Self {
        Self { canon: load_arena_pref().unwrap_or(true) }
    }
}

fn sync_arena_pref(setting: Res<ArenaSetting>) {
    if setting.is_changed() {
        ARENA_PREF_CANON.store(setting.canon, Ordering::Relaxed);
        if !setting.is_added() {
            save_arena_pref(setting.canon);
        }
    }
}

// v2: the default flipped to the canon map; old saved "classic" values
// (mostly just the old default) are ignored.
const ARENA_PREF_KEY: &str = "starcon.arena2";

/// A query parameter from the page URL (wasm) or `STARCON_<KEY>` (native).
#[cfg(target_arch = "wasm32")]
pub fn url_param(key: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let prefix = format!("{key}=");
    search
        .trim_start_matches('?')
        .split('&')
        .find_map(|kv| kv.strip_prefix(prefix.as_str()).map(str::to_string))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn url_param(key: &str) -> Option<String> {
    std::env::var(format!("STARCON_{}", key.to_ascii_uppercase())).ok()
}

#[cfg(target_arch = "wasm32")]
fn load_arena_pref() -> Option<bool> {
    // `?arena=canon|classic` overrides the saved choice (test harness).
    if let Some(v) = url_param("arena") {
        return Some(v == "canon");
    }
    let s = web_sys::window()?.local_storage().ok().flatten()?;
    let v = s.get_item(ARENA_PREF_KEY).ok().flatten()?;
    Some(v == "canon")
}

#[cfg(target_arch = "wasm32")]
fn save_arena_pref(canon: bool) {
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.set_item(ARENA_PREF_KEY, if canon { "canon" } else { "classic" });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_arena_pref() -> Option<bool> {
    std::env::var("STARCON_ARENA").ok().map(|v| v == "canon")
}

#[cfg(not(target_arch = "wasm32"))]
fn save_arena_pref(_canon: bool) {}

/// Minimum-image convention: wrap a displacement to the shortest
/// equivalent vector on the torus (into `[-half, half]` per axis).
/// This is the only correct notion of "the vector from A to B" when
/// space wraps — two ships on opposite edges are actually adjacent.
pub fn min_image(delta: Vec2) -> Vec2 {
    let size = arena_size();
    Vec2::new(
        delta.x - size * (delta.x / size).round(),
        delta.y - size * (delta.y / size).round(),
    )
}

/// The periodic image of `pos` nearest to `focus`. Rendering draws
/// every wrappable entity in the copy of the torus closest to the
/// camera, so a ship crossing an edge slides in from the opposite
/// side instead of teleporting — and the camera (which shares the
/// same `focus`) never jerks to chase the jump.
pub fn nearest_image(pos: Vec2, focus: Vec2) -> Vec2 {
    focus - min_image(focus - pos)
}

/// Gap between two collider shapes (0 when they overlap), with `b` taken
/// at its image nearest `a`. Ships collide on polygon hulls traced from
/// their sprites, which reach well past their nominal radius, so contact
/// abilities (rams, drills, contact shields) must test the real hulls or
/// the ships bounce apart before a radius check ever passes. `None` for
/// a shape pair parry can't measure; callers fall back to radii.
pub fn hull_gap(
    a: &avian2d::prelude::Collider,
    pa: Vec2,
    ra: avian2d::prelude::Rotation,
    b: &avian2d::prelude::Collider,
    pb: Vec2,
    rb: avian2d::prelude::Rotation,
) -> Option<f32> {
    let pb = nearest_image(pb, pa);
    avian2d::collision::collider::contact_query::distance(a, pa, ra, b, pb, rb).ok()
}

pub struct PhysicsPlugin;

impl Plugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PhysicsPlugins::new(FixedPreUpdate).with_collision_hooks::<crate::heist::WallHooks>())
            .insert_resource(Gravity(Vec2::ZERO))
            .insert_resource({
                let a = ArenaSetting::default();
                ARENA_PREF_CANON.store(a.canon, Ordering::Relaxed);
                a
            })
            .add_systems(Update, sync_arena_pref)
            // Never put bodies to sleep. Avian's sleeping is island-based
            // solver state that rollback can't snapshot, so a body at rest
            // could be asleep in the original run and awake in the resim
            // (a restored Position wakes it), and its integration diverges.
            // Found by the ship test: a parked asteroid's spin went out of
            // sync when the Planetoid grabbed it. Bodies here are almost
            // always moving, so sleeping saves next to nothing.
            .insert_resource(TimeToSleep(f32::INFINITY))
            // Avian's default `transform_to_position: true` reads
            // `Transform` back into `Position+Rotation` each step. We
            // explicitly set `transform.rotation = Quat::IDENTITY` in
            // `swap_rotation_frame` (so the pre-rotated sprite image
            // isn't double-rotated by Avian's Transform sync) — without
            // disabling the back-sync, that zero gets pulled into the
            // ship's `Rotation` every frame, resetting the player's
            // turning input. Disabling the read-back keeps Avian
            // authoritative on Rotation; Transform is render-only.
            .insert_resource(avian2d::physics_transform::PhysicsTransformConfig {
                transform_to_position: false,
                ..default()
            })
            .add_systems(
                PhysicsSchedule,
                wrap_arena.in_set(PhysicsStepSystems::Last),
            );
    }
}

/// Wrap any rigid body that crosses the arena edge to the opposite side.
/// Runs after the physics solver so we don't fight Avian over positions.
fn wrap_arena(mut q: Query<&mut Position>) {
    let half = arena_half();
    let extent = half * 2.0;
    for mut pos in &mut q {
        let p = pos.0;
        let wrapped = Vec2::new(
            ((p.x + half).rem_euclid(extent)) - half,
            ((p.y + half).rem_euclid(extent)) - half,
        );
        if wrapped != p {
            pos.0 = wrapped;
        }
    }
}
