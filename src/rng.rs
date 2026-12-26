//! Deterministic per-match RNG. Gameplay-affecting random
//! choices (projectile spread, asteroid spawn positions, crystal-
//! shard angles, etc.) must produce the same outputs on every
//! peer for GGRS rollback to converge. This module owns the
//! seeded RNG resource and the policy.
//!
//! ## Policy
//!
//! Two RNG channels coexist in the codebase:
//!
//!   1. `GameRng` (this module) — seeded `fastrand::Rng`,
//!      reset at the start of every match. **Use for anything
//!      that affects game state**: damage rolls, projectile
//!      spread, spawn positions, AI decisions, ability dice.
//!
//!   2. Global `fastrand::f32()` / `fastrand::bool()` etc. —
//!      non-deterministic across runs (and across peers).
//!      **Use only for purely visual effects** that don't feed
//!      back into game state: starfield star positions, sprite
//!      colour jitter, particle alpha noise, trail rendering.
//!
//! Both peers running the same binary version with the same
//! seed will produce the same `GameRng` output stream **as long
//! as call order and call count are identical**. Beware:
//!
//!   - Iterating a `Query` and drawing from `GameRng` per entity
//!     is order-sensitive, and query order differs between peers
//!     (it follows each machine's own spawn/rollback history).
//!     Sorting by `Entity` does NOT fix it: Entity ids differ
//!     between machines too. Use [`SimRand::keyed`] with a key
//!     from the entity's own state (`ship_key`, `pos_key`).
//!   - Branching on `Time<Real>` to decide whether to consume
//!     RNG is non-deterministic. Use `Time<Physics>` /
//!     `Time<Fixed>` for gameplay logic instead.
//!   - Conditional RNG draws (e.g. `if some_flag { rng.f32() }`)
//!     must be driven only by deterministic state.
//!
//! Online, `netplay` derives `MatchSeed` from the sorted peer ids, so
//! every peer starts each match from the same seed.

use bevy::prelude::*;

/// Seed used to initialise `GameRng` at the start of every
/// match. Mutate before transitioning into `AppState::InMatch`
/// (e.g. from a netplay handshake) to control the per-match
/// random sequence.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct MatchSeed(pub u64);

/// Per-match seeded RNG. Mutated by gameplay systems to draw
/// numbers; reset on every `OnEnter(InMatch)` from `MatchSeed`.
///
/// Wraps `fastrand::Rng` for the same generator the rest of the
/// codebase already used in its non-deterministic form. Same
/// distribution, same speed — just owned by a Bevy resource so
/// peers see the same draws in the same order. Clone enables
/// bevy_ggrs to snapshot/restore the stream position on rollback.
#[derive(Resource, Clone)]
pub struct GameRng(pub fastrand::Rng);

impl Default for GameRng {
    fn default() -> Self {
        Self(fastrand::Rng::with_seed(0))
    }
}

/// SplitMix64 finaliser: turns any 64-bit key into well-mixed bits.
/// Use it to derive per-entity randomness from one RNG draw plus the
/// entity's own state, so the result doesn't depend on query order.
pub fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Order-independent randomness for draws made inside a query loop.
///
/// Drawing from the shared [`GameRng`] once per entity in query order
/// desyncs online play: query order follows each peer's own spawn and
/// rollback history, so peers hand the same draws to different
/// entities. Instead, seed a small RNG per entity from things every
/// peer agrees on: the match seed, the sim tick, a per-system salt and
/// a key taken from the entity's own state (player slot, position).
#[derive(bevy::ecs::system::SystemParam)]
pub struct SimRand<'w> {
    tick: Res<'w, crate::rollback::SimTick>,
    seed: Res<'w, MatchSeed>,
}

impl SimRand<'_> {
    /// A fresh RNG for this (system, entity) on this tick. Calling it
    /// twice with the same salt and key gives the same stream.
    pub fn keyed(&self, salt: u64, key: u64) -> GameRng {
        GameRng(fastrand::Rng::with_seed(mix64(self.seed.0 ^ mix64(self.tick.0 ^ mix64(salt ^ mix64(key))))))
    }
}

/// Key from a position (exact bits: identical on every peer in sync).
pub fn pos_key(p: Vec2) -> u64 {
    (p.x.to_bits() as u64) | ((p.y.to_bits() as u64) << 32)
}

/// Key for a ship: its slot plus position (clones share a slot).
pub fn ship_key(slot: usize, p: Vec2) -> u64 {
    mix64(slot as u64) ^ pos_key(p)
}

/// Compile-time salt from a name, so each system draws its own stream.
pub const fn salt(name: &str) -> u64 {
    let b = name.as_bytes();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < b.len() {
        h ^= b[i] as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    h
}

impl GameRng {
    pub fn f32(&mut self) -> f32 {
        self.0.f32()
    }
    pub fn i32(&mut self, range: std::ops::RangeInclusive<i32>) -> i32 {
        self.0.i32(range)
    }
    pub fn usize_range(&mut self, range: std::ops::Range<usize>) -> usize {
        self.0.usize(range)
    }
    pub fn u32_exclusive(&mut self, range: std::ops::Range<u32>) -> u32 {
        self.0.u32(range)
    }
    pub fn bool(&mut self) -> bool {
        self.0.bool()
    }
    /// Convenience: signed in [-1.0, 1.0).
    pub fn signed_unit(&mut self) -> f32 {
        self.f32() * 2.0 - 1.0
    }
}

pub struct RngPlugin;

impl Plugin for RngPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MatchSeed>()
            .init_resource::<GameRng>()
            // Reset the RNG at the start of every match so the
            // sequence is reproducible from the seed. The seed
            // itself can be mutated by the netplay handshake
            // (or by tests) before entering InMatch.
            //
            // **Must** run before `ship::spawn_match` — that's the
            // first consumer of the per-match RNG (planet quadrant
            // + jitter, asteroid placements). Without an explicit
            // `.before(spawn_match)`, Bevy is free to schedule
            // `reseed_for_match` either side of `spawn_match`, and
            // when it runs after, every peer's planet draws from
            // stale RNG state — desync.
            .add_systems(
                OnEnter(crate::AppState::InMatch),
                reseed_for_match.before(crate::ship::spawn_match),
            );
    }
}

fn reseed_for_match(seed: Res<MatchSeed>, mut rng: ResMut<GameRng>) {
    rng.0 = fastrand::Rng::with_seed(seed.0);
}
