//! "Ultimate" (hyper combo) cinematics — hold the ultimate chord and the
//! world freezes, the camera dollies onto the ship, a soft-edged captain
//! portrait fades in, a vocal sample fires, then the ship's signature
//! move plays out (Arilou's spinning lightsaber, Earthling's light-speed
//! ram, Chmmr's satellite swarm, ...).
//!
//! Architecture (rollback-safe, identical offline and online)
//! ----------------------------------------------------------
//! Everything that affects gameplay is simulation state, advanced per
//! sim tick and registered for rollback:
//!
//! - [`hyper_trigger`] (FixedUpdate) reads `INPUT_ULTIMATE` from
//!   `SlotInputs` — the bit rides the input channel, so every peer sees
//!   the same press on the same tick — and starts the cinematic.
//! - [`UltimateState`] holds the phase machine; phase timers count sim
//!   ticks (`phase_ticks`, [`SIM_DT`] each), never wall-clock time.
//! - The **time freeze** no longer pauses `Time<Virtual>` (that would
//!   stop the rollback session driver and the other peer would keep
//!   going). Instead the fixed schedule order becomes
//!   `FixedFirst → UltimateSim → [gate] → FixedLast`, where the gate runs
//!   `FixedPreUpdate`/`FixedUpdate`/`FixedPostUpdate` (physics + every
//!   gameplay system) only while [`UltimateState::freezes_sim`] is false.
//!   During a freeze ticks still run — `SimTick` advances, the session
//!   keeps exchanging inputs — but ships, projectiles, cooldowns and
//!   physics hold still, while [`UltimateSim`] counts the cinematic's
//!   paused phases down and runs their (deterministic) effects.
//! - Sim entities are spawned inside the sim schedules (so they get
//!   `SimEntity`) and removed with `sim_despawn`. Randomness uses
//!   `SimRand::keyed` with ship keys; damage uses fixed per-tick amounts.
//!
//! Everything purely visual — camera dolly, portrait, blade layers, glow
//! halos, auras, lightning, the Chmmr laser web, screen flashes, sounds —
//! lives in `Update`, reads the sim state, and keeps its own entities and
//! bookkeeping in [`UltimateFx`] (not rolled back). One-shot effects are
//! keyed by the cinematic's `(ship, start tick)` (or `(entity, tick)` for
//! per-tick events) so a rollback re-simulation never fires them twice.
//! The camera is driven locally on each peer.
//!
//! Portrait edges are softened by a custom `PortraitMaterial`
//! (assets/shaders/portrait_fade.wgsl) — a radial alpha falloff so
//! the rectangular sprite doesn't show its corners.

use avian2d::prelude::*;
use bevy::app::FixedMainScheduleOrder;
use bevy::asset::uuid_handle;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::math::Dir2;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dPlugin};

use crate::rollback::{SimDespawnExt, SimTick};
use crate::ship::{Crew, Ship, ShipClass};
use crate::starfield::ZoomState;

mod hypers;
mod orz;
mod druuge;
mod shofixti;
mod zfp;
mod ilwrath;
mod supox;
mod utwig;
mod syreen;
mod vux;
mod melnorme;
mod androsynth;

/// One sim tick in seconds (`crate::rollback::SIM_DT`, 1/64 s).
const DT: f32 = 1.0 / 64.0;

/// A duration in seconds as a whole number of sim ticks (at least 1).
fn secs_to_ticks(s: f32) -> u32 {
    ((s / DT).round() as u32).max(1)
}

// ----------------------------------------------------------------
// Custom material — radial alpha fade portrait.
// ----------------------------------------------------------------

/// Renders the captain portrait with a soft radial alpha falloff so
/// the sprite's rectangular edges fade to transparent instead of
/// showing a hard square. `params.x` is a global alpha multiplier
/// driven from the cinematic's fade-in/out timer.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct PortraitMaterial {
    #[texture(0)]
    #[sampler(1)]
    pub image: Handle<Image>,
    #[uniform(2)]
    pub params: Vec4,
}

impl Material2d for PortraitMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/portrait_fade.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

/// Pulsating bluish-white halo used by the Earthling
/// jump-to-light-speed ultimate. Radial gradient + tint baked into
/// the shader; only `params.x` (intensity) is animated.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct GlowMaterial {
    #[uniform(0)]
    pub params: Vec4,
}

impl Material2d for GlowMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/lightspeed_glow.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

/// Soft-edge blade triangle material. Used by the Arilou blade
/// layers and the BeamTrail / BlastTrail ghosts so each triangle
/// fades to transparent at its edges instead of reading as a hard
/// polygon. `color` is the full RGBA tint; the shader multiplies
/// the alpha by a barycentric-distance smoothstep.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct SoftBladeMaterial {
    #[uniform(0)]
    pub color: LinearRgba,
}

impl Material2d for SoftBladeMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/soft_blade.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

// ----------------------------------------------------------------
// Sequencer state + components.
// ----------------------------------------------------------------

/// The cinematic's simulation state. Rolled back with the sim, so it
/// must hold only deterministic data (no asset handles, no render-only
/// entities — those live in [`UltimateFx`]).
#[derive(Resource, Debug, Default, Clone)]
pub struct UltimateState {
    pub phase: UltimatePhase,
    /// Sim ticks spent in the current phase (0 on the tick it began).
    pub phase_ticks: u32,
    /// `phase_ticks` in seconds — always derived from it, kept as a
    /// field for the progress curves (and the render code) that read it.
    pub phase_timer_s: f32,
    pub variant: UltimateVariant,
    pub player_entity: Option<Entity>,
    /// Sim tick the cinematic was triggered on. With `player_entity`
    /// it identifies this cinematic for render-side dedupe.
    pub start_tick: u64,
    /// Ship's original Transform.scale, captured at the start of the
    /// Earthling cinematic so we can restore it after stretching.
    pub orig_ship_scale: Option<Vec3>,
    /// Forward world direction captured at the start of the blast —
    /// the ship can't steer mid-jump, so we lock the direction.
    pub blast_dir: Option<Vec2>,
    // -- Pkunk --
    pub pkunk_clones: Vec<Entity>,
    // -- Mmrnmhrm transform --
    pub mmrxf_laser_cooldown_s: f32,
    pub mmrxf_missile_cooldown_s: f32,
    /// Mega-ship pieces, in `mmrxf_mega::PIECES` order: HP left (<= 0 =
    /// shot off).
    pub mmrxf_piece_hp: Vec<i8>,
    /// Sim tick each piece was shot off (0 = still attached).
    pub mmrxf_piece_lost: Vec<u64>,
    /// Gun cooldowns: [bow + forward guns, broadsides, main turret].
    pub mmrxf_gun_cd_s: [f32; 3],
    /// Volleys fired (cycles barrels and missile cells).
    pub mmrxf_volley: u32,
    /// Druuge wheel volleys fired so far (`druuge`).
    pub druuge_shots_fired: usize,
    /// Druuge wheel: fixed centre, angle (rad) and spin (rad/s).
    pub druuge_center: Vec2,
    pub druuge_angle: f32,
    pub druuge_omega: f32,
    /// Shofixti comet: start, Bézier control point and end of its arc
    /// (sim positions; the arc is built from minimum-image offsets),
    /// and the planet it is diving into.
    pub shosc_from: Vec2,
    pub shosc_ctrl: Vec2,
    pub shosc_to: Vec2,
    pub shosc_planet: Option<Entity>,
    /// Zoq-Fot-Pik tongue: the swallowed ship, the tongue's length and
    /// direction, where the victim was grabbed (offset from the mouth),
    /// and whether it has been spat out.
    pub zfp_victim: Option<Entity>,
    pub zfp_len: f32,
    pub zfp_dir: Vec2,
    pub zfp_grab: Vec2,
    pub zfp_released: bool,
    /// Ilwrath web: centre (where the enemy stood), first anchor's
    /// angle, and blink-jumps made so far.
    pub ilw_center: Vec2,
    pub ilw_angle0: f32,
    pub ilw_jumps: u32,
    /// Supox bloom: volleys fired so far.
    pub sup_volleys: u32,
    /// Utwig shield: damage absorbed so far.
    pub utw_absorbed: i32,
    /// Syreen hysteria: whether the wave has lured a crew yet, and whose.
    pub syr_lured: bool,
    pub syr_target: Option<Entity>,
    /// VUX infestation: the ship the giant limpet latched onto.
    pub vux_victim: Option<Entity>,
    /// Melnorme billiard ball: position, velocity, table centre, bounces,
    /// enemy hits and the hit cool-down (ticks).
    pub mel_pos: Vec2,
    pub mel_vel: Vec2,
    pub mel_box: Vec2,
    pub mel_bounces: u32,
    pub mel_hits: u32,
    pub mel_cd: u32,
    /// Androsynth chain: bubble positions, which are still alive, the
    /// ram cool-down (ticks) and bubbles popped.
    pub and_bubbles: Vec<Vec2>,
    pub and_alive: u32,
    pub and_cd: u32,
    pub and_pops: u32,
    /// Snapshot of the Thraddash ship's pre-ultimate `speed_max`
    /// in `ShipPhysicsDerived`. Restored on cinematic exit.
    pub thraddash_orig_speed_max: Option<f32>,
    /// Time accumulator for emitting Thraddash flame puffs.
    pub thraddash_flame_timer_s: f32,
    /// Mycon orb entities spawned during MyconGathering.
    pub mycon_orbs: Vec<Entity>,
    /// Opponent targeted by the Chmmr swarm.
    pub chmmr_opponent: Option<Entity>,
    /// Orz gunner: the silver turret's world heading (rad).
    pub orz_aim: f32,
}

impl UltimateState {
    pub fn active(&self) -> bool {
        self.phase != UltimatePhase::Idle
    }
    /// True while the current phase holds the rest of the world still.
    pub fn freezes_sim(&self) -> bool {
        phase_freezes(self.phase)
    }
    /// Identity of the running cinematic: (ship, trigger tick).
    pub fn key(&self) -> Option<(Entity, u64)> {
        if !self.active() {
            return None;
        }
        self.player_entity.map(|e| (e, self.start_tick))
    }
    fn set_phase(&mut self, phase: UltimatePhase) {
        self.phase = phase;
        self.phase_ticks = 0;
        self.phase_timer_s = 0.0;
    }
}

/// Marker stamped on an Alary battle cruiser once its ultimate
/// has doubled it. Prevents the ultimate from doubling the same
/// ship a second time — re-triggering plays the cinematic but
/// the grow step no-ops.
#[derive(Component, Debug, Clone)]
pub struct AlaryDoubled;

/// Marker on the Mmrnmhrm ship during MmrxfUnleashing. Normal
/// Mmrxf primary / special abilities check for this and skip so
/// the ultimate's weapons replace them rather than stacking on
/// top.
#[derive(Component, Debug, Clone)]
pub struct MmrxfActive;

/// Marker on the alt-form overlay sprite spawned during the
/// transform. Despawned on cinematic exit. Stamped with a `NetId`
/// on add so the host's snapshot stream mirrors it to the guest
/// (otherwise the opponent sees the Mmrxf transform with no
/// visible "unleashed" overlay — just the underlying ship sprite
/// vanishing into invisibility).
#[derive(Component, Debug, Clone)]
#[component(on_add = crate::ship::auto_assign_net_id_pub)]
pub struct MmrxfOverlaySprite;

/// Component on the parent guided missile fired by Mmrnmhrm's
/// special during the ultimate. After `split_at_s` seconds it
/// despawns + spawns `child_count` smaller homing projectiles.
#[derive(Component, Debug, Clone)]
pub struct MmrxfSplitMissile {
    pub timer_s: f32,
    pub split_at_s: f32,
    pub child_count: usize,
    /// Carries the owner Entity so the children inherit the
    /// same firer for self-hit checks.
    pub owner: Entity,
}

/// One short-lived sprite segment of the tangled laser. Lifetime
/// is one FixedUpdate tick — the system redraws the segments
/// every tick to "animate" the wavy path. The fade lets each
/// segment stay visible for a couple of render frames between
/// physics ticks.
#[derive(Component, Debug, Clone)]
pub struct MmrxfLaserSegment {
    pub remaining_s: f32,
    pub total_s: f32,
    pub base_color: Color,
}

/// Ephemeral clone of a Pkunk ship spawned by its ultimate. Shares
/// the original's player_slot so `apply_player_input` /
/// `dispatch_primary` / `dispatch_special` all drive it as if it
/// were the original ship — the player effectively controls a
/// formation of three identical ships at once for `remaining_s`
/// seconds before the clone fades out and despawns.
///
/// `reveal_at_pan_t` is the PkunkPan timer fraction (0..1) at
/// which this clone should start warping into view; the render code
/// derives the warp-in from the phase timer (see `clone_warp`).
#[derive(Component, Debug, Clone)]
pub struct PkunkClone {
    pub remaining_s: f32,
    pub total_s: f32,
    pub reveal_at_pan_t: f32,
    /// Position offset relative to the leader's local frame at
    /// spawn. The aggressive-AI tick uses the SIGN of `.x` to bias
    /// which way the clone whirls (left clone spins left, right
    /// clone spins right) — the magnitude is otherwise unused now
    /// that clones no longer hold formation.
    pub formation_offset_local: Vec2,
    /// Aggro/Retreat state machine. `false` = charge in and fire;
    /// `true` = turn 180° away from the target and hold special to
    /// refill battery. Set by `tick_pkunk_aggressive_clones` based
    /// on Battery level with hysteresis.
    pub retreating: bool,
}

/// Soft halo entity glued to a Pkunk clone for the duration of
/// the cinematic. Makes it obvious which Pkunk on screen is the
/// "real" one (no aura) vs the ephemeral clones (auras). One
/// aura per clone — despawned in `exit_cinematic` alongside the
/// clones themselves.
///
/// The on-add hook stamps a `NetId` so the host's snapshot stream
/// can mirror the halo onto the guest as a `CinematicVisualMirror`
/// — without it the opponent wouldn't be able to tell clones from
/// the real Pkunk on their own screen.
#[derive(Component, Debug, Clone)]
#[component(on_add = crate::ship::auto_assign_net_id_pub)]
pub struct PkunkAura {
    pub clone: Entity,
}

/// Marker on an asteroid that's been thrown by the Slylandro
/// ultimate. While present, the asteroid glows luminescent and any
/// CollisionStart with a ship that isn't the firer dispenses
/// `damage` crew. The marker self-removes when `remaining_s` hits
/// 0, at which point the asteroid returns to being an inert
/// drifting rock.
#[derive(Component, Debug, Clone)]
pub struct SlylandroLaunched {
    pub owner: Entity,
    pub damage: i32,
    pub remaining_s: f32,
    pub total_s: f32,
    /// Counts down from SLYP_HIT_FLASH_S on each crew hit so the
    /// asteroid flashes white briefly — visible confirmation that
    /// this rock just landed damage. Decremented in
    /// `tick_slylandro_glow`.
    pub hit_flash_remaining_s: f32,
}

/// Fading ghost of a SlylandroLaunched asteroid spawned each tick
/// behind it for the trail effect. Carries its source sprite handle
/// and an initial tint; tick_asteroid_ghosts decays alpha over the
/// total lifetime and despawns on zero.
#[derive(Component, Debug, Clone)]
pub struct AsteroidGhost {
    pub remaining_s: f32,
    pub total_s: f32,
    pub base_color: Color,
}

/// Yehat ultimate sub-entity — a fighter orbiting the parent
/// Terminator. Fires periodically at the nearest enemy ship.
/// `NetId` on-add so the host mirrors the orbiting sprite to the
/// guest (the projectiles it fires are already covered by the
/// `Projectile` snapshot path).
#[derive(Component, Debug, Clone)]
#[component(on_add = crate::ship::auto_assign_net_id_pub)]
pub struct YehatFighter {
    pub owner: Entity,
    pub angle_offset: f32,
    pub fire_cooldown_s: f32,
}

/// Persistent Yehat-ultimate orb. The cinematic spawns one; it then
/// lives ~20 s in normal gameplay tracing a pentagram around its owner.
/// Later steps add projectile/asteroid absorption (accumulating into
/// `absorbed_damage`) and a homing-missile finish.
#[derive(Component, Debug, Clone)]
pub struct YehatOrb {
    pub owner: Entity,
    pub owner_slot: usize,
    pub age_s: f32,
    pub phase: f32,
    pub absorbed_damage: i32,
}

/// One of the Mycon plasma orbs that orbits the Podship during the
/// `MyconGathering` phase. Tracks its phase angle so the orbital
/// motion is deterministic; `radius_t` is 0..1 across the gather
/// (orb starts wide, spirals in to MYCON_ORBIT_R). On phase
/// transition to MyconHurricane the orbs convert into homing
/// seekers via `tick_mycon_hurricane_release`.
#[derive(Component, Debug, Clone)]
#[component(on_add = crate::ship::auto_assign_net_id_pub)]
pub struct MyconOrbit {
    pub owner: Entity,
    pub theta: f32,
    pub omega: f32,
    /// Current orbit position (sim; the release launches from here).
    pub pos: Vec2,
}

/// A Kohr-Ah spinning blade mine swept up by the Kohr-Ah hyper combo
/// (one the Marauder had already laid, or one of the extra blades that
/// burst out of its hull). While the combo charges it glows in place (the
/// extra ones fan out around the ship); on release it is flung at `speed`
/// toward the enemy and steers onto it (`hypers::tick_kohrah_blades`).
#[derive(Component, Debug, Clone)]
pub struct KohrAhBlade {
    pub owner: Entity,
    /// Launch speed (wu/s); 0 until launched.
    pub speed: f32,
    /// Born from the hull by the combo: its fan angle around the ship
    /// (world radians). `None` for a blade the primary laid.
    pub fan: Option<f32>,
}

/// Which captain's ultimate is currently playing. Drives portrait /
/// voice asset selection and which behaviours run during the active
/// phases.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum UltimateVariant {
    #[default]
    None,
    /// Arilou: spin-and-slash lightsaber blade.
    Arilou,
    /// Earthling: jump-to-light-speed; ship charges, springs, then
    /// blasts forward at 4× top speed for 3 s, dealing massive
    /// contact damage.
    Earthling,
    /// Yehat: summon a battle fleet — three fighter sub-entities
    /// orbit the Terminator and auto-fire missiles at the nearest
    /// enemy for the duration.
    Yehat,
    /// Spathi: missile storm — fires a barrage of BUTT-style
    /// homing missiles in every direction at once.
    Spathi,
    /// Chenjesu: crystal tempest — emits ring after ring of
    /// crystal shards radiating outward.
    Chenjesu,
    /// Shofixti: Glory comet — overloads, flies into the planet as a
    /// comet and shatters it into deadly shards, dying in the impact
    /// (see `shofixti`).
    Shofixti,
    /// Pkunk: two ephemeral clones spawn alongside the Fury in
    /// an equilateral formation; all three share the same input
    /// channel so the player commands three ships at once for a
    /// few seconds. Camera does a three-step pan over the trio
    /// during the paused reveal, then time resumes and the
    /// formation flies until the clones expire.
    Pkunk,
    /// Slylandro: every asteroid in the arena glows hot, then
    /// launches itself with a one-shot impulse toward the
    /// opponent at randomised chaotic speeds. Each hit on the
    /// opponent (or anything else) deducts crew.
    Slylandro,
    /// Mmrnmhrm: ship triples in size, both T-form and Y-form
    /// sprites superimposed; primary becomes a curvy "tangled
    /// rope" homing laser at 2× range; special fires guided
    /// missiles that split into smaller guided missiles
    /// mid-flight (Owa-style cluster).
    Mmrnmhrm,
    /// Druuge: Catherine wheel — four Maulers on a spinning ring, all
    /// cannons firing along the rim, the recoil spinning it faster
    /// (see `druuge`).
    Druuge,
    /// Kohr-Ah: Sanctified Slaughter. Every spinning blade mine the
    /// Marauder has laid, plus eight more that burst out of its hull,
    /// glows hot and is then flung at the enemy at high speed.
    KohrAh,
    /// Mycon: Plasma Hurricane. Eight plasmoids orbit the Podship
    /// in a tightening spiral during the buildup, then launch as
    /// homing seekers in a synchronized swarm.
    Mycon,
    /// Thraddash: Afterburner Inferno. Speed cap quintuples for
    /// a brief duration and the exhaust trail behind the Torch
    /// becomes a lethal damage zone — the player flies through
    /// the arena painting kill streaks.
    Thraddash,
    /// Chmmr: bump-set-spike-laser. The three orbiting satellites
    /// snap into a volleyball formation; sat 1 zips to the
    /// opponent and slams them at sat 2, sat 2 sets them toward
    /// sat 3, sat 3 spikes them into the Chmmr's face where the
    /// Avatar finishes with a sustained laser. Every contact
    /// flashes the screen white and chips crew.
    Chmmr,
    /// Alary: permanently doubles the battle cruiser's size
    /// (visual + collider). One-time only — once grown, the
    /// ultimate can't double it again.
    Alary,
    // ---- Cinematic-only placeholders ----
    // Each of these maps to a unique class so the schwing + voice +
    // (eventually) portrait swap is class-specific, but the actual
    // gameplay payoff is just the zoom-in → zoom-out → brief
    // `GenericFlourish` finale — no new spawns, no damage, no state
    // changes. Safe to ship while the real per-ship cinematics get
    // designed. Mapped via `variant_for_class` and run through
    // `UltimatePhase::GenericFlourish` for the post-zoom-out beat.
    /// Ur-Quan Kzer-Za: one thick sustained column of fusion flame
    /// straight out of the Dreadnought's nose (see `hypers`).
    KzerZa,
    /// Ilwrath: Web of Torment — blink-jumps a burning web round the
    /// enemy, then tightens it (see `ilwrath`).
    Ilwrath,
    /// VUX: The Great Infestation — a giant limpet chases the enemy and
    /// covers it in little limpets (see `vux`).
    Vux,
    /// Supox: Bloom — six afterimage copies strafe out to a ring and
    /// fire synchronised volleys (see `supox`).
    Supox,
    /// Syreen: Mass Hysteria — the enemy crew are lured out, swirl round
    /// the Syreen and are hurled back as kamikazes (see `syreen`).
    Syreen,
    /// Androsynth: Chain Reaction — a bubble cloud, then a comet pinball
    /// through it (see `androsynth`).
    Androsynth,
    /// Utwig: Ultron Discharge — a giant absorbing shield, then a
    /// beam scaled by what it soaked up (see `utwig`).
    Utwig,
    /// Zoq-Fot-Pik: frog's tongue — grabs the opponent, swallows it,
    /// swells up and spits it at the planet (see `zfp`).
    ZoqFotPik,
    /// Orz: half barrel roll to a silver underside whose turret tracks
    /// the nearest opponent and fires as a machine gun while the pilot
    /// keeps flying (see `orz`).
    Orz,
    /// Umgah: a forward antimatter blast — narrower, shorter and
    /// weaker than the Kzer-Za column (see `hypers`).
    Umgah,
    /// Melnorme: Cosmic Billiards — a ricocheting rainbow energy ball
    /// (see `melnorme`).
    Melnorme,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum UltimatePhase {
    #[default]
    Idle,
    /// Time is paused. Camera rams toward the ship, portrait fades
    /// in. No active behaviour yet — the held breath before the
    /// move. Shared by all variants.
    DramaticZoomIn,
    /// Time STILL paused. Camera pulls all the way back out to the
    /// original framing (and untilts) while the portrait zips away.
    /// Only once this completes does time resume — so no part of the
    /// ultimate's action ever plays while the camera is zoomed in.
    /// Shared by all variants.
    DramaticZoomOut,
    // ---- Arilou ----
    /// Time resumes. Camera pulls back to its original framing
    /// *while* the ship spins and the blade slashes — the zoom-out
    /// itself is the punch of the move.
    ArilouUnleashing,
    // ---- Earthling jump-to-light-speed ----
    /// Time paused. Ship is covered in a pulsating bluish-white
    /// glow that ramps up — the energy-buildup beat.
    EarthlingCharging,
    /// Time paused. Ship loses all velocity and stretches
    /// vertically like a spring loading up.
    EarthlingStretching,
    /// Time resumes. Ship snaps back to its normal scale and
    /// blasts forward at 4× top speed for 3 s. Anything in its
    /// path takes massive contact damage. Leaves a jagged trail.
    EarthlingBlasting,
    // ---- Yehat battle fleet ----
    /// Paused. Three fighter silhouettes materialise around the
    /// Terminator.
    YehatSummoning,
    /// Unpaused. Fighters orbit and auto-fire at the nearest enemy.
    YehatBattle,
    // ---- Spathi missile storm ----
    /// Paused. The Eluder visibly winds up — small reticles
    /// flicker around it as it locks every direction.
    SpathiLockOn,
    /// Unpaused single moment: 30 homing missiles launch outward,
    /// then the cinematic exits.
    SpathiBarrage,
    // ---- Chenjesu crystal tempest ----
    /// Paused. Broodhome glows crystal-blue, charging.
    ChenjesuCharging,
    /// Unpaused. Concentric rings of crystal shards emit from the
    /// ship every few hundred ms.
    ChenjesuTempest,
    // ---- Shofixti Glory comet ----
    /// Paused. System overload: the Scout glows red- to white-hot.
    ShofixtiCharging,
    /// Unpaused. The Scout flies into the planet as a comet.
    ShofixtiComet,
    /// Paused. Freeze-frame flash at the moment of impact.
    ShofixtiImpact,
    /// Unpaused. The planet shatters; the Scout is gone.
    ShofixtiNova,
    // ---- Pkunk clone formation ----
    /// Paused. Two clones spawn at the trailing vertices of an
    /// equilateral triangle. Their sprites fade in over the phase.
    PkunkSummoning,
    /// Paused. Camera pans original → clone-1 → clone-2 → all-3
    /// centroid (with a slow zoom-out by the final step) so the
    /// player sees who they're now commanding.
    PkunkPan,
    /// Unpaused. All three ships share the same player_slot so
    /// every input the player gives drives all three identically.
    /// Clones tick down their lifetime and fade as they expire.
    PkunkFormation,
    // ---- Slylandro asteroid storm ----
    /// Paused. Every asteroid in the field gets the
    /// `SlylandroLaunched` marker and starts glowing in place —
    /// energy buildup for the impending barrage. Camera stays
    /// tight on the firer.
    SlylandroCharging,
    /// Paused. Camera pulls back from the close-up to the
    /// original perspective — the player surveys the field of
    /// glowing asteroids before they fly. Time stays stopped.
    SlylandroPullback,
    /// Unpaused. Each asteroid receives a one-shot impulse along
    /// the predicted intercept of the nearest enemy ship and
    /// deals contact damage for the duration.
    SlylandroStorm,
    // ---- Mmrnmhrm transform ----
    /// Paused. Ship visually scales 3× and the alternate form's
    /// sprite is overlaid — the "X-form fusion" beat.
    MmrxfTransform,
    /// Unpaused. Primary = tangled-rope homing laser, special =
    /// splitting guided missiles. Normal Mmrxf abilities are
    /// suppressed for the duration via the MmrxfActive marker.
    MmrxfUnleashing,
    // ---- Druuge Catherine wheel ----
    /// Paused. Three copies swing out of the Mauler; the four settle on
    /// a ring round where it stood, each facing along the rim.
    DruugeCharging,
    /// Unpaused. The wheel spins and every volley fires all four
    /// cannons along the rim; the recoil spins it faster.
    DruugeBarrage,
    /// Unpaused. The copies fly back into the ship.
    DruugeCollapse,
    // ---- Kohr-Ah sanctified slaughter ----
    /// Paused. Every laid blade mine is swept up, eight more are
    /// burst out of the Marauder and fan around it, and they all glow hot.
    KohrAhSharpening,
    /// Unpaused. The blades are flung at the enemy at high speed and
    /// steer onto it.
    KohrAhSlaughter,
    // ---- Kzer-Za fusion column ----
    /// Paused. Energy gathers at the Dreadnought's nose.
    KzerZaCharging,
    /// Unpaused. The column of flame fires straight ahead.
    KzerZaBeam,
    // ---- Umgah antimatter blast ----
    /// Paused. Antimatter gathers at the Drone's nose.
    UmgahCharging,
    /// Unpaused. The antimatter beam fires straight ahead.
    UmgahBlast,
    // ---- Orz silver gunner ----
    /// Paused. Half barrel roll to the silver underside.
    OrzRoll,
    /// Unpaused. Free flight; the silver turret auto-fires. Rolls back
    /// upright at the end.
    OrzGunner,
    // ---- Zoq-Fot-Pik frog's tongue ----
    /// Unpaused. The tongue lashes out and sticks to an enemy.
    ZfpLash,
    /// Unpaused. The enemy is reeled in to the mouth.
    ZfpReel,
    /// Unpaused. The gulp: the Stinger swells.
    ZfpGulp,
    /// Unpaused. The enemy is inside, taking damage.
    ZfpHold,
    /// Unpaused. Spat out at the planet.
    ZfpSpit,
    // ---- Ilwrath web of torment ----
    /// Unpaused. Six cloaked blink-jumps lay the burning web.
    IlwWeb,
    /// Unpaused. The web tightens.
    IlwTighten,
    // ---- Supox bloom ----
    /// Unpaused. Six copies strafe out along petal curves.
    SupBloom,
    /// Unpaused. The ring of copies fires synchronised volleys.
    SupVolley,
    /// Unpaused. The copies collapse back into the Blade.
    SupCollapse,
    // ---- Utwig ultron discharge ----
    /// Unpaused. The giant shield soaks up all incoming fire.
    UtwShield,
    /// Unpaused. The discharge beam, scaled by what was absorbed.
    UtwBeam,
    // ---- Syreen mass hysteria ----
    /// Unpaused. The pink shockwave expands and lures the crew out.
    SyrWave,
    /// Unpaused. The lured crew swirl round the Syreen.
    SyrVortex,
    /// Unpaused. They are hurled back at their ship.
    SyrHurl,
    // ---- VUX great infestation ----
    /// Unpaused. The giant limpet chases the enemy.
    VuxChase,
    /// Unpaused. Little limpets breed over the enemy hull.
    VuxInfest,
    // ---- Melnorme cosmic billiards ----
    /// Paused. The energy ball charges at the nose.
    MelCharge,
    /// Unpaused. The ball ricochets round the battle.
    MelBall,
    // ---- Androsynth chain reaction ----
    /// Unpaused. The bubble cloud spreads out.
    AndCloud,
    /// Unpaused. The comet pinballs through the bubbles.
    AndPinball,
    // ---- Mycon plasma hurricane ----
    /// Paused. Eight plasmoids spawn orbiting the ship in a
    /// tightening spiral, glowing brighter as they close in.
    MyconGathering,
    /// Unpaused. The orbiting plasmoids release as homing
    /// seekers, locking the nearest enemy and pursuing.
    MyconHurricane,
    // ---- Thraddash afterburner ----
    /// Paused for a brief moment as the engine ignites — visual
    /// flare-up, no damage yet.
    ThraddashIgniting,
    /// Unpaused. Speed cap quintuples, exhaust trail becomes a
    /// lethal damage zone for the duration. Player keeps control.
    ThraddashBurning,
    // ---- Chmmr bump-set-spike ----
    /// Paused. The three satellites snap from their normal orbit
    /// to the volleyball formation:
    ///   sat 0 → at the opponent's current position
    ///   sat 1 → 5-o'clock of the Chmmr in its local frame
    ///   sat 2 → directly in front of the Chmmr, far out
    ChmmrCharging,
    /// Unpaused. Sub-stage machine in `UltimateState.chmmr_stage`
    /// drives Bump → Set → Spike → Laser: each contact slams an
    /// impulse on the opponent toward the next sat (or the
    /// Chmmr's face for the final), flashes the screen, and
    /// chips crew.
    ChmmrVolley,
    // ---- Alary grow ----
    /// Paused. The Alary battle cruiser scales 1× → 2× over the
    /// phase; on completion its collider is doubled and an
    /// `AlaryDoubled` marker is stamped so it can never grow
    /// again. The 2× scale is permanent (not restored on exit).
    AlaryGrowing,
    /// Unpaused. Cinematic-only finale shared by the placeholder
    /// variants (`Androsynth`). No spawns, no damage — the portrait has
    /// already faded out at the end of zoom-out, so this is just
    /// a short tail where time has resumed and the cinematic
    /// settles back into normal play before exiting.
    GenericFlourish,
}

/// True only for the two dramatic beats where the cinematic owns the
/// camera (the zoom-in and the zoom-out). During every other phase —
/// the paused wind-ups and the unpaused action — the ordinary
/// `follow_ships_with_camera` drives the view, so the action plays out
/// at normal zoom with normal movement. `follow_ships_with_camera`
/// bails when this is true; `drive_camera_during_ultimate` only acts
/// when it's true.
pub fn is_cinematic_camera_phase(phase: UltimatePhase) -> bool {
    matches!(
        phase,
        UltimatePhase::DramaticZoomIn
            | UltimatePhase::DramaticZoomOut
            // Pkunk's clone-reveal pan keeps its bespoke (paused, zoomed)
            // camera choreography: zoom in on the leader, pan across the
            // trio, then pull back — all before time resumes.
            | UltimatePhase::PkunkSummoning
            | UltimatePhase::PkunkPan
    )
}

/// Marker on the ship while the cinematic is active.
/// `apply_player_input` reads this and stops touching the ship's
/// AngularVelocity / LinearVelocity / thrust. `cap_velocity` also
/// reads it so the Earthling jump isn't clamped to speed_max.
/// `tick_beams` reads it and fattens the regular beam visual.
#[derive(Component, Debug, Clone)]
pub struct HyperActive {
    pub forced_ang_vel: f32,
    pub beam_width_mult: f32,
}

/// Marker on the bluish glow halo that overlays the Earthling ship
/// during the charge / stretch phases. Despawned on exit. Stamped
/// with a `NetId` on add so the guest can mirror the halo via
/// the cinematic snapshot stream.
#[derive(Component, Clone)]
#[component(on_add = crate::ship::auto_assign_net_id_pub)]
pub struct LightspeedGlow;

/// Sticks on the Earthling ship for a few seconds AFTER the blast
/// ends, while it still has the over-cap velocity from the jump.
/// While present:
///   - `cap_velocity` doesn't clamp the ship to speed_max, so it
///     keeps coasting at whatever speed the blast left it at.
///   - `apply_player_input` interprets THRUST as a *brake* — applies
///     a force opposite the current velocity instead of forward —
///     so the player can shed the over-speed at will.
/// Auto-removes when the ship's speed drops at or below speed_max.
#[derive(Component, Debug, Clone)]
pub struct PostUltimateCoasting;

/// Spawned each frame during `EarthlingBlasting` behind the ship —
/// a stretched triangular streak with a chaotic alpha gradient.
/// Fades and despawns over `total_s`.
#[derive(Component, Debug, Clone)]
pub struct BlastTrail {
    pub remaining_s: f32,
    pub total_s: f32,
    pub peak_alpha: f32,
    pub base_color: Color,
    pub material: Handle<SoftBladeMaterial>,
}

/// One of the layered beam sprites that make up the lightsaber:
/// 0 = inner white core, 1 = mid cyan glow, 2 = outer halo.
/// Stamped with a `NetId` so each layer gets its own mirror on
/// the guest — the lightsaber blade is the centrepiece of the
/// Arilou ultimate's visible spectacle.
#[derive(Component, Debug, Clone)]
#[component(on_add = crate::ship::auto_assign_net_id_pub)]
pub struct UltimateBeam {
    pub layer: u8,
}

/// Fading copy of an `UltimateBeam` triangle — spawned each Update
/// during `Unleashing` so the blade trails a glowing smoke smear.
/// Stores its own `ColorMaterial` handle so the alpha can be
/// animated per-trail. Width grows over the lifetime (smoke billows
/// outward) while alpha falls. `drift_vel` pushes the ghost off the
/// blade so the smear scatters chaotically rather than sitting in
/// place — the "fiery" wisp effect.
#[derive(Component, Debug, Clone)]
pub struct BeamTrail {
    pub remaining_s: f32,
    pub total_s: f32,
    pub peak_alpha: f32,
    pub base_color: Color,
    pub start_width: f32,
    pub start_length: f32,
    pub material: Handle<SoftBladeMaterial>,
    /// World-units / second the trail position drifts at. Mostly
    /// tangential to the blade so wisps "fling off" sideways.
    pub drift_vel: Vec2,
    /// Width grows by `1 + width_growth * age` over the lifetime.
    /// Randomised per-trail for chaotic flickering.
    pub width_growth: f32,
}

/// Strong-handle holders for the ultimate cinematic's meshes. Bevy
/// considers `uuid_handle!` constants to be `Handle::Uuid` — which
/// per the docs "does not necessarily reference a live asset, nor
/// will it keep assets alive". With our asset preload pushing
/// pressure on the GC, those weak handles dropped and the blade /
/// portrait stopped rendering. The fix is to keep strong handles
/// in a resource: insert the mesh assets at Startup, store the
/// strong handles here, hand out clones from inside the
/// cinematic code. Strong clones keep the asset alive.
#[derive(Resource, Default, Clone)]
pub struct UltimateMeshes {
    pub quad: Handle<Mesh>,
    pub blade: Handle<Mesh>,
}

#[derive(Component, Clone)]
pub struct UltimatePortraitTag;

/// Marker on the audio entity playing the Arilou ultimate voice
/// line. (Stinger SFX is no longer triggered on its despawn —
/// see `tick_arilou_stinger` for the new timing.)
#[derive(Component, Clone)]
pub struct ArilouVoicePlayer;

/// Marker on the audio entity playing ANY ultimate's voice line
/// (captain speech). `audio::tick_music_ducking` watches this to
/// fade the combat music down while the captain talks and back up
/// once the clip self-despawns.
#[derive(Component, Clone)]
pub struct UltimateVoicePlayer;

/// Stinger SFX entity spawned at the start of `ArilouUnleashing`.
/// `tick_arilou_stinger` fades its volume from 1.0 → 0.0 over the
/// attack window so the SFX matches the duration of the
/// blade-swing, then despawns at end.
#[derive(Component, Clone)]
pub struct ArilouStinger {
    pub total_s: f32,
    pub remaining_s: f32,
}

// ----------------------------------------------------------------
// Plugin.
// ----------------------------------------------------------------

pub struct UltimatePlugin;

/// Simulation schedule run every sim tick right after `FixedFirst` —
/// frozen or not — that drives the cinematic: phase timers and
/// transitions plus the effects of the paused phases. See the module
/// docs.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct UltimateSim;

/// Wraps `FixedPreUpdate` / `FixedUpdate` / `FixedPostUpdate` (physics
/// and all gameplay) so a cinematic can freeze them per tick.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct GatedGameplay;

/// Runs the gameplay schedules unless a cinematic phase is freezing the
/// world. The freeze flag comes from rolled-back state, so every peer
/// (and every re-simulation) makes the same call on the same tick.
fn run_gated_gameplay(world: &mut World) {
    if world.get_resource::<UltimateState>().is_some_and(|s| s.freezes_sim()) {
        return;
    }
    for label in [FixedPreUpdate.intern(), FixedUpdate.intern(), FixedPostUpdate.intern()] {
        let _ = world.try_run_schedule(label);
    }
}

fn install_time_freeze(app: &mut App) {
    let gated = [FixedPreUpdate.intern(), FixedUpdate.intern(), FixedPostUpdate.intern()];
    let mut order = app.world_mut().resource_mut::<FixedMainScheduleOrder>();
    order.labels.retain(|l| !gated.contains(l));
    order.insert_after(FixedFirst, UltimateSim);
    order.insert_after(UltimateSim, GatedGameplay);
    app.init_schedule(UltimateSim)
        .add_systems(GatedGameplay, run_gated_gameplay);
}

impl Plugin for UltimatePlugin {
    fn build(&self, app: &mut App) {
        install_time_freeze(app);
        hypers::build(app);
        orz::build(app);
        druuge::build(app);
        shofixti::build(app);
        zfp::build(app);
        ilwrath::build(app);
        supox::build(app);
        utwig::build(app);
        syreen::build(app);
        vux::build(app);
        melnorme::build(app);
        androsynth::build(app);
        app.add_plugins((
            Material2dPlugin::<PortraitMaterial>::default(),
            Material2dPlugin::<GlowMaterial>::default(),
            Material2dPlugin::<SoftBladeMaterial>::default(),
        ))
        .init_resource::<UltimateState>()
        .init_resource::<ChmmrSwarm>()
        .init_resource::<UltimateMeshes>()
        .init_resource::<UltimateFx>()
        .init_resource::<UltRenderClock>()
        .init_resource::<MmrxfBolts>()
        .init_resource::<MegaArt>()
        .init_resource::<MegaView>()
        .add_systems(Startup, build_ultimate_meshes)
        // A cinematic never carries over into another match: the
        // sim entities it references are swept between matches.
        .add_systems(OnEnter(crate::AppState::Resetting), reset_ultimate)
        .add_systems(
            OnEnter(crate::AppState::InMatch),
            reset_ultimate.before(crate::ship::spawn_match),
        )
        .add_systems(OnExit(crate::AppState::InMatch), reset_ultimate)
        // ---- Simulation: the cinematic phase machine. Runs every
        // tick, including frozen ones (see `UltimateSim`). ----
        .add_systems(
            UltimateSim,
            (
                advance_ultimate,
                (
                    tick_earthling_charge,
                    tick_yehat_summon,
                    tick_slylandro_storm,
                    tick_mycon_gather,
                    tick_chmmr_swarm,
                    tick_alary_grow,
                ),
            )
                .chain()
                .run_if(in_state(crate::AppState::InMatch)),
        )
        // ---- Simulation: effects of the unfrozen (action) phases,
        // with the rest of gameplay in FixedUpdate. ----
        .add_systems(
            FixedUpdate,
            hyper_trigger
                .after(crate::input::SlotInputProducerSet)
                .after(crate::detcheck::scripted_inputs)
                .run_if(in_state(crate::AppState::InMatch)),
        )
        .add_systems(
            FixedUpdate,
            (
                tick_ultimate_beams,
                tick_earthling_blast,
                tick_spathi_barrage,
                tick_chenjesu_tempest,
                tick_pkunk_clones,
                handle_slylandro_asteroid_hits,
                tick_slylandro_launched,
                tick_mycon_release,
                tick_yehat_orb,
            )
                .run_if(crate::netcode::role_is_authoritative),
        )
        .add_systems(
            FixedUpdate,
            (
                tick_thraddash_burn,
                tick_mmrxf_piece_hits,
                tick_mmrxf_tangled_laser,
                tick_mmrxf_mega_guns,
                tick_mmrxf_split_launcher,
                tick_mmrxf_split_missiles,
            )
                .run_if(crate::netcode::role_is_authoritative),
        )
        // ---- Render-only (Update): reads sim state, never writes it.
        // `sync_ultimate_fx` spawns / tears down the cinematic's
        // visuals as the sim starts / ends (or a rollback rewrites)
        // a cinematic; the rest animate them on real time. ----
        .add_systems(
            Update,
            (
                tick_render_clock,
                sync_ultimate_fx,
                (
                    detect_portrait_aspect,
                    drive_camera_during_ultimate,
                    drive_portrait_and_beams,
                    tick_beam_trails,
                    tick_lightspeed_glow,
                    tick_blast_trails,
                    tick_pkunk_clone_visual,
                    tick_pkunk_auras,
                    tick_slylandro_glow,
                    tick_asteroid_ghosts,
                    spawn_arilou_stinger_on_unleash,
                    tick_arilou_stinger,
                ),
            )
                .chain(),
        )
        .add_systems(
            Update,
            (
                preload_mega_art,
                draw_mmrxf_mega,
                draw_mmrxf_bolts,
                tick_mmrxf_laser_segments,
                drive_chmmr_fx,
                tick_chmmr_flashes,
            )
                .after(sync_ultimate_fx),
        )
        // Guest-side fade ticker for fire-and-forget cinematic
        // mirrors (host-authoritative netcode only).
        .add_systems(Update, tick_guest_cinematic_fades)
        .add_systems(
            Update,
            enqueue_cinematic_spawns
                .run_if(crate::netcode::role_is_authoritative),
        );
    }
}

/// Render-only cinematic bookkeeping: the visual entities and camera
/// framing of the cinematic being shown. Not rolled back — it follows
/// the sim's [`UltimateState`] (`sync_ultimate_fx`).
#[derive(Resource, Default)]
pub struct UltimateFx {
    /// The cinematic these visuals belong to (see `UltimateState::key`).
    pub key: Option<(Entity, u64)>,
    pub variant: UltimateVariant,
    pub orig_cam_pos: Vec3,
    pub orig_cam_scale: f32,
    pub portrait_entity: Option<Entity>,
    pub portrait_material: Option<Handle<PortraitMaterial>>,
    /// Animated 0..1 zip-in fraction for the portrait sprite. 1.0
    /// = fully in (anchored to the screen-left, aligned with the
    /// player's status panel). 0.0 = fully off-screen left.
    pub portrait_in_t: f32,
    /// Width/height of the loaded portrait image (0 until decoded).
    pub portrait_aspect: f32,
    /// Per-layer blade materials — [core, mid, halo].
    pub beam_materials: Vec<Handle<SoftBladeMaterial>>,
    pub beam_entities: Vec<Entity>,
    // -- Earthling lightspeed jump --
    pub glow_entity: Option<Entity>,
    pub glow_material: Option<Handle<GlowMaterial>>,
    // -- Mmrnmhrm --
    pub mmrxf_overlay_entity: Option<Entity>,
    /// Cinematics whose one-shot sounds already played.
    played: std::collections::VecDeque<(Entity, u64)>,
}

/// Sub-tick render clock: real seconds since the sim tick last
/// advanced (capped at one tick), so cinematic tweens driven by tick
/// counters move smoothly between 64 Hz ticks.
#[derive(Resource, Default)]
pub struct UltRenderClock {
    last_tick: u64,
    since: f32,
}

impl UltRenderClock {
    pub fn frac(&self) -> f32 {
        self.since.min(DT)
    }
}

fn tick_render_clock(time: Res<Time<Real>>, tick: Res<SimTick>, mut clock: ResMut<UltRenderClock>) {
    if tick.0 != clock.last_tick {
        clock.last_tick = tick.0;
        clock.since = 0.0;
    } else {
        clock.since += time.delta_secs();
    }
}

/// Smooth time into the current phase, for render tweens.
fn render_phase_t(state: &UltimateState, clock: &UltRenderClock) -> f32 {
    if !state.active() {
        return 0.0;
    }
    (state.phase_timer_s + clock.frac()).min(phase_total_s(state.phase))
}

/// Where to draw a sim position: its periodic image nearest the camera
/// (the same imaging `apply_toroidal_render_offset` uses for bodies).
fn render_pos(p: Vec2, focus: Option<Vec2>) -> Vec2 {
    match focus {
        Some(f) => crate::physics::nearest_image(p, f),
        None => p,
    }
}

// ----------------------------------------------------------------
// Tuning.
// ----------------------------------------------------------------

/// Fast ram-in while the world is paused — the dramatic pause
/// before the punch. Long enough to read the portrait and feel
/// the held breath. The portrait reaches full opacity early (see the
/// `DramaticZoomIn` arm) and then holds for the rest of this window, so
/// most of this duration is a clear freeze-frame of the captain.
pub(crate) const PHASE_ZOOM_IN_S: f32 = 0.95;
/// Time STILL paused. Camera pulls back from the close-up to the
/// original framing (and untilts the 90° flourish) across this
/// duration. Time only resumes once this finishes.
const PHASE_ZOOM_OUT_S: f32 = 0.5;
/// Time resumes for this phase. Camera pulls back from full close-
/// up to the original framing across this duration *while* the
/// blade slashes — the zoom-out itself sells the move.
const PHASE_UNLEASH_S: f32 = 1.6;
/// How far the camera rams in during the pause. Smaller = more
/// dramatic close-up (was 0.45; 0.18 fills the screen with the
/// ship).
const HYPER_CAM_SCALE: f32 = 0.20;
const HYPER_BEAM_LEN: f32 = 380.0;
/// Per-second crew damage applied to anything the blade is currently
/// touching. Scaled by `dt` each tick. ~600 dmg/sec — even high-
/// crew ships die in a couple frames of contact, and since the
/// Unleashing phase is only ~1.6 s the total damage is bounded.
const HYPER_DAMAGE_PER_SEC: f32 = 600.0;

// -- Earthling jump-to-light-speed --
const EARTH_CHARGE_S: f32 = 0.55;
const EARTH_STRETCH_S: f32 = 0.30;
const EARTH_BLAST_S: f32 = 3.0;
/// How much faster than `speed_max` the ship goes during the blast.
const EARTH_BLAST_SPEED_MULT: f32 = 12.0;
/// Crew damage applied per second to anything overlapping the
/// blasting ship. Enormous on purpose — the move should one-shot
/// almost anything in its path.
const EARTH_BLAST_DMG_PER_SEC: f32 = 1200.0;
/// Stretch ratio at peak: ship sprite is this many × longer along
/// its forward axis at the moment of spring-release.
const EARTH_STRETCH_PEAK: f32 = 2.4;

// -- Yehat battle fleet --
const YEHAT_SUMMON_S: f32 = 0.6;
const YEHAT_BATTLE_S: f32 = 4.0;
// -- Yehat orb (new ultimate) --
/// Radius of the five outer points of the pentagram.
const YEHAT_ORB_RADIUS: f32 = 200.0;
/// Diameter of the orb sprite (circle mesh).
const YEHAT_ORB_SIZE: f32 = 40.0;
/// Pentagram laps per second (one full one-stroke star ≈ every 4 s).
const YEHAT_ORB_STAR_RATE: f32 = 0.25;
/// How long the orb lives before launching as a homing missile.
const YEHAT_ORB_LIFE_S: f32 = 20.0;

/// Point along a one-stroke 5-pointed star (pentagram) of the given
/// point-radius, the way you'd draw it without lifting the pen: visit
/// the five outer points in every-other order (0→2→4→1→3→0). The five
/// long crossing lines form a pentagon in the middle with the ship at
/// its centre. `phase` wraps every 1.0 (one full lap). One point of the
/// star faces "up" (+y).
fn star_point(phase: f32, radius: f32) -> Vec2 {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let point = |k: usize| -> Vec2 {
        let a = FRAC_PI_2 + (k as f32) * TAU / 5.0;
        Vec2::new(a.cos(), a.sin()) * radius
    };
    // Draw order skips one point each step — that's what makes the
    // crossing lines (and the central pentagon) instead of a pentagon
    // outline.
    const ORDER: [usize; 5] = [0, 2, 4, 1, 3];
    let p = phase.rem_euclid(1.0) * 5.0; // 5 line segments
    let seg = (p.floor() as usize).min(4);
    let f = p - seg as f32;
    point(ORDER[seg]).lerp(point(ORDER[(seg + 1) % 5]), f)
}

// -- Spathi missile storm --
const SPATHI_LOCKON_S: f32 = 0.5;
const SPATHI_BARRAGE_S: f32 = 0.6;
const SPATHI_MISSILE_COUNT: usize = 30;

// -- Chenjesu crystal tempest --
const CHEBR_CHARGE_S: f32 = 0.6;
const CHEBR_TEMPEST_S: f32 = 2.5;
const CHEBR_RING_INTERVAL_S: f32 = 0.22;
const CHEBR_RING_SIZE: usize = 16;


// -- Pkunk formation --
const PKUNK_SUMMON_S: f32 = 0.5;
const PKUNK_PAN_S: f32 = 1.6;
/// Clones live this long in aggressive-AI mode after the pan ends.
/// Doubled from the original 5s — gives the swarm enough time to
/// actually pressure the opponent.
const PKUNK_FORMATION_S: f32 = 10.0;
/// Side length of the equilateral formation triangle (world units).
const PKUNK_FORMATION_SIDE: f32 = 240.0;

// -- Slylandro asteroid storm --
// Was 0.7 + 0.7 = 1.4 s of paused beat AFTER the (already paused)
// dramatic zoom-in / zoom-out — which felt like the game had frozen.
// Cut both: 0.25 s is enough to register the asteroid-arming flash;
// the legacy "camera pullback" was made obsolete by `DramaticZoomOut`
// pulling the camera back BEFORE the variant phases run, so the
// pullback phase is just a brief held-breath now.
const SLYP_CHARGE_S: f32 = 0.25;
const SLYP_PULLBACK_S: f32 = 0.15;
const SLYP_STORM_S: f32 = 4.0;
/// Min/max launch speed of each asteroid (world units / second).
/// Doubled from the first pass + narrower spread so the swarm
/// actually connects with the target instead of overshooting in
/// every direction.
const SLYP_LAUNCH_SPEED_MIN: f32 = 880.0;
const SLYP_LAUNCH_SPEED_MAX: f32 = 2480.0;
/// Max angular jitter applied to each asteroid's intercept aim,
/// in radians. ±0.08 ≈ ±4.6° — enough that the swarm spreads
/// visually but tight enough to actually hit a moving target.
const SLYP_AIM_JITTER_RAD: f32 = 0.08;
/// How long an asteroid stays "armed" — glowing and dealing contact
/// damage — after launch. Once it expires the rock returns to
/// being an inert physical obstacle.
const SLYP_ARMED_LIFE_S: f32 = 5.0;
/// Crew damage dealt per asteroid contact event.
const SLYP_ASTEROID_DAMAGE: i32 = 6;
/// On a damage hit the asteroid flashes white for this long so the
/// player can see which rocks are landing crew damage.
const SLYP_HIT_FLASH_S: f32 = 0.18;

// -- Mmrnmhrm transform --
/// The mega ship's assembly (1.2 s) plus a beat to admire it.
const MMRXF_TRANSFORM_S: f32 = 1.4;
const MMRXF_UNLEASH_S: f32 = 5.0;
/// Tangled laser primary: range = 2× the canonical Mmrxf T-form
/// laser (8 SC2 units → 320 wu), damage per SC2-frame, and the
/// number of curve segments to render per tick.
const MMRXF_LASER_RANGE: f32 = 2.0 * 8.0 * crate::ship::SC2_VEL_SCALE * 5.0; // 768 wu  (2 * canon)
const MMRXF_LASER_DAMAGE: i32 = 1;
/// Refire interval for the tangled beam tick (damage application
/// rate cap, in SC2 frames).
const MMRXF_LASER_FIRE_INTERVAL_S: f32 = 0.08;
/// Special: spawn the parent missile this often (max 1 in flight
/// from this firer).
const MMRXF_MISSILE_COOLDOWN_S: f32 = 0.55;
/// Time before the parent missile splits into children.
const MMRXF_MISSILE_SPLIT_AT_S: f32 = 0.7;
/// Number of children produced when a split missile splits.
const MMRXF_MISSILE_CHILD_COUNT: usize = 5;

// -- Kohr-Ah Sanctified Slaughter --
const KOHRAH_SHARPEN_S: f32 = hypers::KOHRAH_SHARPEN_S;
const KOHRAH_SLAUGHTER_S: f32 = hypers::KOHRAH_SLAUGHTER_S;

// -- Mycon Plasma Hurricane --
const MYCON_GATHER_S: f32 = 0.95;
const MYCON_HURRICANE_S: f32 = 3.5;
const MYCON_ORB_COUNT: usize = 8;
/// Final orbit radius at the end of MyconGathering, before release.
const MYCON_ORBIT_R: f32 = 140.0;

// -- Thraddash Afterburner Inferno --
const THRADDASH_IGNITE_S: f32 = 0.40;
const THRADDASH_BURN_S: f32 = 4.5;
/// Speed-cap multiplier while burning.
const THRADDASH_SPEED_MULT: f32 = 5.0;
/// Damage per second dealt by a Thraddash flame puff in contact. Damage
/// zones used to round every tick up to at least 1 (64 dps at 64 Hz); 64
/// keeps the inferno trail as deadly as it was tuned to be.
const THRADDASH_FLAME_DPS: f32 = 64.0;
/// Lifetime of each emitted flame puff.
const THRADDASH_FLAME_LIFE_S: f32 = 0.9;
/// Radius of each flame puff's damage zone.
const THRADDASH_FLAME_RADIUS: f32 = 38.0;
/// Interval between flame puff emissions.
const THRADDASH_FLAME_INTERVAL_S: f32 = 0.04;

// -- Chmmr satellite swarm (see tick_chmmr_ultimate) --
const CHMMR_CHARGE_S: f32 = 1.3;
const CHMMR_VOLLEY_S: f32 = 3.4;
const CHMMR_FLASH_S: f32 = 0.28;

// -- Alary "double in size" --
const ALARY_GROW_S: f32 = 0.8;
/// Final scale multiplier (one-time, permanent).
const ALARY_GROW_FACTOR: f32 = 2.0;

/// Duration of the `GenericFlourish` placeholder finale. Long enough
/// that the schwing + voice + zoom-out feel like a complete beat,
/// short enough that nothing of consequence happens while time is
/// running before the cinematic exits.
const GENERIC_FLOURISH_S: f32 = 0.6;

fn portrait_path(variant: UltimateVariant) -> &'static str {
    match variant {
        UltimateVariant::Earthling => "ultimate/portrait_earcr.png",
        UltimateVariant::Yehat => "ultimate/portrait_yehte.png",
        UltimateVariant::Spathi => "ultimate/portrait_spael.png",
        UltimateVariant::Chenjesu => "ultimate/portrait_chebr.png",
        UltimateVariant::Shofixti => "ultimate/portrait_shosc.png",
        UltimateVariant::Pkunk => "ultimate/portrait_pkufu.png",
        UltimateVariant::Slylandro => "ultimate/portrait_slypr.png",
        UltimateVariant::Mmrnmhrm => "ultimate/portrait_mmrxf.png",
        UltimateVariant::Chmmr => "ultimate/portrait_chmav.png",
        UltimateVariant::Druuge => "ultimate/portrait_druma.png",
        UltimateVariant::Mycon => "ultimate/portrait_mypo.png",
        UltimateVariant::Ilwrath => "ultimate/portrait_ilwav.png",
        // Kzer-Za uses the "Ur-Quan Dreadnought" portrait the user
        // supplied; Kohr-Ah now has its own distinct portrait.
        UltimateVariant::KzerZa => "ultimate/portrait_urqdr.png",
        UltimateVariant::KohrAh => "ultimate/portrait_kohma.png",
        UltimateVariant::Vux => "ultimate/portrait_vuxin.png",
        UltimateVariant::Supox => "ultimate/portrait_supbl.png",
        // User's filenames differ from our 5-char ship codes for
        // two races — keep our match arms keyed by the canon
        // `<code>` everywhere else but point to whatever PNG
        // they uploaded.
        UltimateVariant::Syreen => "ultimate/portrait_sypen.png",
        UltimateVariant::ZoqFotPik => "ultimate/portrait_zoqst.png",
        UltimateVariant::Androsynth => "ultimate/portrait_andgu.png",
        UltimateVariant::Utwig => "ultimate/portrait_utwju.png",
        UltimateVariant::Orz => "ultimate/portrait_orzne.png",
        UltimateVariant::Umgah => "ultimate/portrait_umgdr.png",
        UltimateVariant::Melnorme => "ultimate/portrait_meltr.png",
        UltimateVariant::Thraddash => "ultimate/portrait_thrto.png",
        // Alary — the lone race without a custom portrait yet —
        // falls through to the Arilou skiff placeholder so the
        // cinematic still has something to render.
        _ => "ultimate/portrait_arisk.png",
    }
}

fn voice_path(variant: UltimateVariant) -> &'static str {
    // Per-class voice paths; falls back to Arilou's sample if a
    // class-specific file isn't present (Bevy silently fails to
    // load missing assets, the audio just plays nothing for that
    // ult). Drop wavs in assets/ultimate/ to wire each up.
    match variant {
        UltimateVariant::Earthling => "ultimate/earcr_voi.wav",
        UltimateVariant::Yehat => "ultimate/yehte_voi.wav",
        UltimateVariant::Spathi => "ultimate/spael_voi.wav",
        UltimateVariant::Chenjesu => "ultimate/chebr_voi.wav",
        UltimateVariant::Shofixti => "ultimate/shosc_voi.wav",
        UltimateVariant::Pkunk => "ultimate/pkufu_voi.wav",
        UltimateVariant::Slylandro => "ultimate/slypr_voi.wav",
        UltimateVariant::Mmrnmhrm => "ultimate/mmrxf_voi.wav",
        UltimateVariant::Chmmr => "ultimate/chmav_voi.wav",
        // User filename mismatches: same as portraits, both Ur-Quan
        // factions share `urqdr_voi`, and Syreen / Mycon / ZoqFotPik
        // use the abbreviated stems from their uploaded files.
        UltimateVariant::Alary => "ultimate/alabc_voi.wav",
        UltimateVariant::KzerZa => "ultimate/urqdr_voi.wav",
        UltimateVariant::KohrAh => "ultimate/kohma_voi.wav",
        UltimateVariant::Ilwrath => "ultimate/ilwav_voi.wav",
        UltimateVariant::Vux => "ultimate/vuxin_voi.wav",
        UltimateVariant::Supox => "ultimate/supbl_voi.wav",
        UltimateVariant::Syreen => "ultimate/sypen_voi.wav",
        UltimateVariant::Androsynth => "ultimate/andgu_voi.wav",
        UltimateVariant::Utwig => "ultimate/utwju_voi.wav",
        UltimateVariant::ZoqFotPik => "ultimate/zoqst_voi.wav",
        UltimateVariant::Orz => "ultimate/orzne_voi.wav",
        UltimateVariant::Umgah => "ultimate/umgdr_voi.wav",
        UltimateVariant::Mycon => "ultimate/mypo_voi.wav",
        UltimateVariant::Druuge => "ultimate/druma_voi.wav",
        UltimateVariant::Thraddash => "ultimate/thrto_voi.wav",
        UltimateVariant::Melnorme => "ultimate/meltr_voi.wav",
        _ => "ultimate/arisk_voi.wav",
    }
}

fn variant_for_class(class: ShipClass) -> UltimateVariant {
    match class {
        ShipClass::Earcr => UltimateVariant::Earthling,
        ShipClass::Yehte => UltimateVariant::Yehat,
        ShipClass::Spael => UltimateVariant::Spathi,
        ShipClass::Chebr => UltimateVariant::Chenjesu,
        ShipClass::Shosc => UltimateVariant::Shofixti,
        ShipClass::Pkufu => UltimateVariant::Pkunk,
        ShipClass::Slypr => UltimateVariant::Slylandro,
        ShipClass::Mmrxf => UltimateVariant::Mmrnmhrm,
        ShipClass::Druma => UltimateVariant::Druuge,
        ShipClass::Kohma => UltimateVariant::KohrAh,
        ShipClass::Kzedr => UltimateVariant::KzerZa,
        ShipClass::Umgdr => UltimateVariant::Umgah,
        ShipClass::Mycpo => UltimateVariant::Mycon,
        ShipClass::Thrto => UltimateVariant::Thraddash,
        ShipClass::Chmav => UltimateVariant::Chmmr,
        ShipClass::Alabc => UltimateVariant::Alary,
        // Cinematic-only placeholders. Each gets its own variant so
        // portrait + voice + schwing are class-specific, and the
        // `GenericFlourish` finale keeps the cinematic harmless.
        ShipClass::Ilwav => UltimateVariant::Ilwrath,
        ShipClass::Vuxin => UltimateVariant::Vux,
        ShipClass::Supbl => UltimateVariant::Supox,
        ShipClass::Syrpe => UltimateVariant::Syreen,
        ShipClass::Andgu => UltimateVariant::Androsynth,
        ShipClass::Utwju => UltimateVariant::Utwig,
        ShipClass::Zfpst => UltimateVariant::ZoqFotPik,
        ShipClass::Orzne => UltimateVariant::Orz,
        ShipClass::Meltr => UltimateVariant::Melnorme,
        // Arilou is the original fallback; keep it explicit.
        ShipClass::Arisk => UltimateVariant::Arilou,
        // Tau fan ships have no canonical ultimate — use the harmless
        // generic-flourish fallback for now.
        ShipClass::Taugl => UltimateVariant::Arilou,
        ShipClass::Tauar => UltimateVariant::Arilou,
        ShipClass::Tauem => UltimateVariant::Arilou,
        ShipClass::Taule => UltimateVariant::Arilou,
        ShipClass::Taumc => UltimateVariant::Arilou,
        ShipClass::Taust => UltimateVariant::Arilou,
        ShipClass::Neodr => UltimateVariant::Arilou,
        ShipClass::Iceco => UltimateVariant::Arilou,
        ShipClass::Leimu => UltimateVariant::Arilou,
        ShipClass::Uxjba => UltimateVariant::Arilou,
        ShipClass::Vioge => UltimateVariant::Arilou,
        ShipClass::Hubde => UltimateVariant::Arilou,
        ShipClass::Neccr => UltimateVariant::Arilou,
        ShipClass::Yurpa => UltimateVariant::Arilou,
        ShipClass::Glacr => UltimateVariant::Arilou,
        ShipClass::Lyrwa => UltimateVariant::Arilou,
        ShipClass::Vezba => UltimateVariant::Arilou,
        ShipClass::Koapa => UltimateVariant::Arilou,
        ShipClass::Sclfr => UltimateVariant::Arilou,
        ShipClass::Ulzin => UltimateVariant::Arilou,
        ShipClass::Alhdr => UltimateVariant::Arilou,
        ShipClass::Gahmo => UltimateVariant::Arilou,
        ShipClass::Hydcr => UltimateVariant::Arilou,
        ShipClass::Rogsq => UltimateVariant::Arilou,
        ShipClass::Dajem => UltimateVariant::Arilou,
        ShipClass::Arkpi => UltimateVariant::Arilou,
        ShipClass::Kolfl => UltimateVariant::Arilou,
        ShipClass::Dakvi | ShipClass::Plopl | ShipClass::Ktacr | ShipClass::Vyrin | ShipClass::Exqen | ShipClass::Dooco | ShipClass::Clapi | ShipClass::Xchex | ShipClass::Harra | ShipClass::LkSa | ShipClass::Owavo => UltimateVariant::Arilou,
        ShipClass::Aktgu | ShipClass::Alckr | ShipClass::Aritr | ShipClass::Artem | ShipClass::Ayrbs | ShipClass::Bahbu | ShipClass::Batde | ShipClass::Bipka | ShipClass::Bogce | ShipClass::Bubex | ShipClass::Chmba | ShipClass::Choex | ShipClass::Clofl | ShipClass::Conca | ShipClass::Conho | ShipClass::Crapl | ShipClass::Crore | ShipClass::Deees | ShipClass::Djila | ShipClass::Dragr | ShipClass::Ducla | ShipClass::Earc2 | ShipClass::Earc3 | ShipClass::Estgu | ShipClass::Fiear | ShipClass::Fopsl | ShipClass::Forsh | ShipClass::Fweav | ShipClass::Garty | ShipClass::Gerhe | ShipClass::Geror | ShipClass::Glads | ShipClass::Gluse | ShipClass::Herex | ShipClass::Ilwsp | ShipClass::Impka | ShipClass::Jnkla | ShipClass::Jurcu | ShipClass::Jygst | ShipClass::Kahbo | ShipClass::Klidr | ShipClass::Koaja | ShipClass::Korsn | ShipClass::Ktesa | ShipClass::Mekpi | ShipClass::Moisp | ShipClass::Narlu | ShipClass::Nisha | ShipClass::Oliha | ShipClass::Ostdi | ShipClass::Ostor | ShipClass::Panav | ShipClass::Phepa | ShipClass::Plala | ShipClass::Qlore | ShipClass::Quasi | ShipClass::Quawr | ShipClass::Raame | ShipClass::Radfi | ShipClass::Rekas | ShipClass::Samat | ShipClass::Sefn2 | ShipClass::Sefna | ShipClass::Staba | ShipClass::Strsc | ShipClass::Taubo | ShipClass::Tauda | ShipClass::Taufi | ShipClass::Tauhu | ShipClass::Taume | ShipClass::Tausl | ShipClass::Tauto | ShipClass::Tautu | ShipClass::Telno | ShipClass::Tougr | ShipClass::Trige | ShipClass::Tulra | ShipClass::Uosli | ShipClass::Utwde | ShipClass::Velcr | ShipClass::Venke | ShipClass::Virli | ShipClass::Vuvji | ShipClass::Xilcr | ShipClass::Xxxas | ShipClass::Xxxma | ShipClass::Yevme | ShipClass::Yusra | ShipClass::Zeksh => UltimateVariant::Arilou,
    }
}

/// Shared 1×1 quad mesh used by the portrait. Width/height come from
/// `Transform.scale`.
const QUAD_MESH_HANDLE: Handle<Mesh> = uuid_handle!("ec3a8f1e-7e8b-4f1b-9b3c-43c2e7d39001");
/// Shared isosceles-triangle mesh used by the blade + trails. Apex at
/// local (0, 0), base at local (±0.5, 1). Width comes from
/// `Transform.scale.x`, length from `Transform.scale.y` — so the
/// blade renders as a cone whose tip is wider than its origin.
const BLADE_MESH_HANDLE: Handle<Mesh> = uuid_handle!("ec3a8f1e-7e8b-4f1b-9b3c-43c2e7d39002");

// ----------------------------------------------------------------
// Trigger.
// ----------------------------------------------------------------

// ----------------------------------------------------------------
// Phase table.
// ----------------------------------------------------------------

/// Phases that hold the rest of the world still (see `run_gated_gameplay`).
pub fn phase_freezes(phase: UltimatePhase) -> bool {
    use UltimatePhase::*;
    matches!(
        phase,
        DramaticZoomIn
            | DramaticZoomOut
            | EarthlingCharging
            | EarthlingStretching
            | YehatSummoning
            | SpathiLockOn
            | ChenjesuCharging
            | ShofixtiCharging
            | ShofixtiImpact
            | PkunkSummoning
            | PkunkPan
            | SlylandroCharging
            | SlylandroPullback
            | MmrxfTransform
            | DruugeCharging
            | MelCharge
            | KohrAhSharpening
            | KzerZaCharging
            | UmgahCharging
            | OrzRoll
            | MyconGathering
            | ThraddashIgniting
            | ChmmrCharging
            // Time stays frozen while the swarm's lasers fire.
            | ChmmrVolley
            | AlaryGrowing
    )
}

/// Length of a phase in seconds (rounded to whole ticks when run).
fn phase_total_s(phase: UltimatePhase) -> f32 {
    use UltimatePhase::*;
    match phase {
        Idle => 0.0,
        DramaticZoomIn => PHASE_ZOOM_IN_S,
        DramaticZoomOut => PHASE_ZOOM_OUT_S,
        ArilouUnleashing => PHASE_UNLEASH_S,
        EarthlingCharging => EARTH_CHARGE_S,
        EarthlingStretching => EARTH_STRETCH_S,
        EarthlingBlasting => EARTH_BLAST_S,
        YehatSummoning => YEHAT_SUMMON_S,
        YehatBattle => YEHAT_BATTLE_S,
        SpathiLockOn => SPATHI_LOCKON_S,
        SpathiBarrage => SPATHI_BARRAGE_S,
        ChenjesuCharging => CHEBR_CHARGE_S,
        ChenjesuTempest => CHEBR_TEMPEST_S,
        ShofixtiCharging => shofixti::SHOSC_OVERLOAD_S,
        ShofixtiComet => shofixti::SHOSC_COMET_S,
        ShofixtiImpact => shofixti::SHOSC_IMPACT_S,
        ShofixtiNova => shofixti::SHOSC_BURST_S,
        PkunkSummoning => PKUNK_SUMMON_S,
        PkunkPan => PKUNK_PAN_S,
        PkunkFormation => PKUNK_FORMATION_S,
        SlylandroCharging => SLYP_CHARGE_S,
        SlylandroPullback => SLYP_PULLBACK_S,
        SlylandroStorm => SLYP_STORM_S,
        MmrxfTransform => MMRXF_TRANSFORM_S,
        MmrxfUnleashing => MMRXF_UNLEASH_S,
        DruugeCharging => druuge::DRUUGE_CHARGE_S,
        DruugeBarrage => druuge::DRUUGE_SPIN_S,
        DruugeCollapse => druuge::DRUUGE_COLLAPSE_S,
        KohrAhSharpening => KOHRAH_SHARPEN_S,
        KohrAhSlaughter => KOHRAH_SLAUGHTER_S,
        KzerZaCharging => hypers::KZER.charge_s,
        KzerZaBeam => hypers::KZER.beam_s,
        UmgahCharging => hypers::UMGAH.charge_s,
        UmgahBlast => hypers::UMGAH.beam_s,
        OrzRoll => orz::ORZ_ROLL_PHASE_S,
        OrzGunner => orz::ORZ_GUN_S,
        ZfpLash => zfp::ZFP_LASH_S,
        ZfpReel => zfp::ZFP_REEL_S,
        ZfpGulp => zfp::ZFP_GULP_S,
        ZfpHold => zfp::ZFP_HOLD_S,
        ZfpSpit => zfp::ZFP_SPIT_S,
        IlwWeb => ilwrath::ILW_WEB_S,
        IlwTighten => ilwrath::ILW_TIGHTEN_S,
        SupBloom => supox::SUP_BLOOM_S,
        SupVolley => supox::SUP_VOLLEY_S,
        SupCollapse => supox::SUP_COLLAPSE_S,
        UtwShield => utwig::UTW_SHIELD_S,
        UtwBeam => utwig::UTW_BEAM_S,
        SyrWave => syreen::SYR_WAVE_S,
        SyrVortex => syreen::SYR_VORTEX_S,
        SyrHurl => syreen::SYR_HURL_S,
        VuxChase => vux::VUX_CHASE_S,
        VuxInfest => vux::VUX_INFEST_S,
        MelCharge => melnorme::MEL_CHARGE_S,
        MelBall => melnorme::MEL_BALL_S,
        AndCloud => androsynth::AND_CLOUD_S,
        AndPinball => androsynth::AND_PINBALL_S,
        MyconGathering => MYCON_GATHER_S,
        MyconHurricane => MYCON_HURRICANE_S,
        ThraddashIgniting => THRADDASH_IGNITE_S,
        ThraddashBurning => THRADDASH_BURN_S,
        ChmmrCharging => CHMMR_CHARGE_S,
        ChmmrVolley => CHMMR_VOLLEY_S,
        AlaryGrowing => ALARY_GROW_S,
        GenericFlourish => GENERIC_FLOURISH_S,
    }
}

fn phase_total_ticks(phase: UltimatePhase) -> u32 {
    secs_to_ticks(phase_total_s(phase))
}

/// What follows `phase` for `variant`; `None` ends the cinematic.
fn next_phase(phase: UltimatePhase, variant: UltimateVariant) -> Option<UltimatePhase> {
    use UltimatePhase as P;
    use UltimateVariant as V;
    Some(match (phase, variant) {
        // Pkunk runs its own paused, zoomed-in reveal pan straight
        // after the zoom-in (no generic zoom-out here — the pan ends
        // by pulling back to normal itself).
        (P::DramaticZoomIn, V::Pkunk) => P::PkunkSummoning,
        // Everyone else: zoom-in hands off to the (still-frozen)
        // zoom-out; only after THAT does the variant's first phase
        // begin, so time stays frozen until the camera is back to
        // normal.
        (P::DramaticZoomIn, _) => P::DramaticZoomOut,
        (P::DramaticZoomOut, V::Arilou) => P::ArilouUnleashing,
        (P::DramaticZoomOut, V::Earthling) => P::EarthlingCharging,
        (P::DramaticZoomOut, V::Yehat) => P::YehatSummoning,
        (P::DramaticZoomOut, V::Spathi) => P::SpathiLockOn,
        (P::DramaticZoomOut, V::Chenjesu) => P::ChenjesuCharging,
        (P::DramaticZoomOut, V::Shofixti) => P::ShofixtiCharging,
        (P::DramaticZoomOut, V::Slylandro) => P::SlylandroCharging,
        (P::DramaticZoomOut, V::Mmrnmhrm) => P::MmrxfTransform,
        (P::DramaticZoomOut, V::Druuge) => P::DruugeCharging,
        (P::DramaticZoomOut, V::KohrAh) => P::KohrAhSharpening,
        (P::DramaticZoomOut, V::Mycon) => P::MyconGathering,
        (P::DramaticZoomOut, V::Thraddash) => P::ThraddashIgniting,
        (P::DramaticZoomOut, V::Chmmr) => P::ChmmrCharging,
        (P::DramaticZoomOut, V::Alary) => P::AlaryGrowing,
        (P::DramaticZoomOut, V::KzerZa) => P::KzerZaCharging,
        (P::DramaticZoomOut, V::Umgah) => P::UmgahCharging,
        (P::DramaticZoomOut, V::Orz) => P::OrzRoll,
        (P::DramaticZoomOut, V::ZoqFotPik) => P::ZfpLash,
        (P::DramaticZoomOut, V::Ilwrath) => P::IlwWeb,
        (P::DramaticZoomOut, V::Supox) => P::SupBloom,
        (P::DramaticZoomOut, V::Utwig) => P::UtwShield,
        (P::DramaticZoomOut, V::Syreen) => P::SyrWave,
        (P::DramaticZoomOut, V::Vux) => P::VuxChase,
        (P::DramaticZoomOut, V::Melnorme) => P::MelCharge,
        (P::DramaticZoomOut, V::Androsynth) => P::AndCloud,
        (P::EarthlingCharging, _) => P::EarthlingStretching,
        (P::EarthlingStretching, _) => P::EarthlingBlasting,
        (P::YehatSummoning, _) => P::YehatBattle,
        (P::SpathiLockOn, _) => P::SpathiBarrage,
        (P::ChenjesuCharging, _) => P::ChenjesuTempest,
        (P::ShofixtiCharging, _) => P::ShofixtiComet,
        (P::ShofixtiComet, _) => P::ShofixtiImpact,
        (P::ShofixtiImpact, _) => P::ShofixtiNova,
        (P::PkunkSummoning, _) => P::PkunkPan,
        (P::PkunkPan, _) => P::PkunkFormation,
        (P::SlylandroCharging, _) => P::SlylandroPullback,
        (P::SlylandroPullback, _) => P::SlylandroStorm,
        (P::MmrxfTransform, _) => P::MmrxfUnleashing,
        (P::DruugeCharging, _) => P::DruugeBarrage,
        (P::DruugeBarrage, _) => P::DruugeCollapse,
        (P::KohrAhSharpening, _) => P::KohrAhSlaughter,
        (P::KzerZaCharging, _) => P::KzerZaBeam,
        (P::UmgahCharging, _) => P::UmgahBlast,
        (P::OrzRoll, _) => P::OrzGunner,
        (P::ZfpLash, _) => P::ZfpReel,
        (P::ZfpReel, _) => P::ZfpGulp,
        (P::ZfpGulp, _) => P::ZfpHold,
        (P::ZfpHold, _) => P::ZfpSpit,
        (P::IlwWeb, _) => P::IlwTighten,
        (P::SupBloom, _) => P::SupVolley,
        (P::SupVolley, _) => P::SupCollapse,
        (P::UtwShield, _) => P::UtwBeam,
        (P::SyrWave, _) => P::SyrVortex,
        (P::SyrVortex, _) => P::SyrHurl,
        (P::VuxChase, _) => P::VuxInfest,
        (P::MelCharge, _) => P::MelBall,
        (P::AndCloud, _) => P::AndPinball,
        (P::MyconGathering, _) => P::MyconHurricane,
        (P::ThraddashIgniting, _) => P::ThraddashBurning,
        (P::ChmmrCharging, _) => P::ChmmrVolley,
        // Final phases (and anything unexpected): exit.
        _ => return None,
    })
}

/// Variants whose pilot keeps normal control during the cinematic:
///   - Pkunk: player flies a three-ship formation.
///   - Slylandro: the asteroids do the work; the ship dodges.
///   - Mmrnmhrm: the transformed ship fights with its new weapons.
///   - Thraddash: flying around painting kill streaks IS the move.
/// Everyone else is locked (HyperActive + a forced turn rate).
fn needs_lock(variant: UltimateVariant) -> bool {
    !matches!(
        variant,
        UltimateVariant::Pkunk
            | UltimateVariant::Slylandro
            | UltimateVariant::Mmrnmhrm
            | UltimateVariant::Thraddash
            | UltimateVariant::Orz
            | UltimateVariant::ZoqFotPik
            | UltimateVariant::Supox
            | UltimateVariant::Vux
            | UltimateVariant::Melnorme
    )
}

/// Default Arilou blade spin (rad/s).
const ARILOU_SPIN: f32 = 14.0;

/// Arilou blade spin (rad/s). Offline it's the FX panel's choice; online
/// it's gameplay every peer must agree on, so always the default.
fn arilou_spin(online: bool) -> f32 {
    if online {
        ARILOU_SPIN
    } else {
        crate::bladefx::spin()
    }
}

// ----------------------------------------------------------------
// Trigger (sim).
// ----------------------------------------------------------------

/// Start a cinematic for the ship whose slot pressed the ultimate this
/// tick. Runs in FixedUpdate after the per-slot inputs are gathered;
/// the bit rides `SlotInputs`, so a remote player's press starts the
/// same cinematic on the same tick on every peer.
#[allow(clippy::too_many_arguments)]
pub fn hyper_trigger(
    slot_inputs: Res<crate::input::SlotInputs>,
    mut state: ResMut<UltimateState>,
    tick: Res<SimTick>,
    ships: Query<
        (Entity, &Ship, &ShipClass, &Position, &Rotation, &Transform),
        Without<PkunkClone>,
    >,
    catalog: Res<crate::ship::ShipCatalog>,
    ship_colliders: Res<crate::collider::ShipColliders>,
    assets: Res<AssetServer>,
    mut commands: Commands,
    online: Option<Res<crate::rollnet::OnlineMatch>>,
    rollback_net: Option<Res<crate::rollnet::RollChannel>>,
) {
    // Host-authoritative (snapshot) netplay can't run cinematics — the
    // guest doesn't simulate. Rollback netplay simulates everything on
    // every peer, so it can.
    if online.is_some() && rollback_net.is_none() {
        return;
    }
    if state.active() {
        return;
    }
    // The FX panel's "Test combo" button fires slot 0's ultimate. It's a
    // local button, not an input, so offline only.
    let forced = online.is_none() && crate::bladefx::take_test_request();
    // Lowest slot wins a same-tick tie (never query order).
    let Some((entity, ship, class, pos, rot, xf)) = ships
        .iter()
        .filter(|(_, s, ..)| {
            slot_inputs.just_pressed(s.player_slot, crate::input::INPUT_ULTIMATE)
                || (forced && s.player_slot == 0)
        })
        .min_by_key(|(_, s, _, p, ..)| (s.player_slot, crate::rng::ship_key(s.player_slot, p.0)))
    else {
        return;
    };
    let variant = variant_for_class(*class);
    *state = UltimateState {
        phase: UltimatePhase::DramaticZoomIn,
        variant,
        player_entity: Some(entity),
        start_tick: tick.0,
        ..default()
    };
    match variant {
        UltimateVariant::Earthling => state.orig_ship_scale = Some(xf.scale),
        UltimateVariant::Pkunk => {
            // Spawn the two clones now, at the trailing vertices of an
            // equilateral triangle whose front vertex is the player
            // ship. All three share the same `player_slot`, so
            // apply_player_input / dispatch_primary / dispatch_special
            // drive all three. Index 0 is revealed by the first pan
            // beat, index 1 by the second (`drive_camera_during_ultimate`).
            let side = PKUNK_FORMATION_SIDE;
            let local_offsets = [
                (Vec2::new(-side * 0.5, -side * 0.5 * 1.732_050_8), 0.20_f32),
                (Vec2::new(side * 0.5, -side * 0.5 * 1.732_050_8), 0.45_f32),
            ];
            let rot_angle = rot.sin.atan2(rot.cos);
            for (offset, reveal_at) in local_offsets {
                let world_offset = Vec2::new(
                    offset.x * rot.cos - offset.y * rot.sin,
                    offset.x * rot.sin + offset.y * rot.cos,
                );
                let Some(clone_entity) = crate::ship::spawn_class(
                    &mut commands,
                    &catalog,
                    &assets,
                    *class,
                    pos.0 + world_offset,
                    rot_angle,
                    ship.player_slot, // SAME slot — shares input
                    &ship_colliders,
                ) else {
                    continue;
                };
                // Half-HP clones — aggressive but fragile.
                let half = catalog
                    .ships
                    .get(class.code())
                    .map(|s| (s.crew_max / 2).max(1))
                    .unwrap_or(5);
                commands.entity(clone_entity).try_insert((
                    PkunkClone {
                        remaining_s: PKUNK_FORMATION_S,
                        total_s: PKUNK_FORMATION_S,
                        reveal_at_pan_t: reveal_at,
                        formation_offset_local: offset,
                        retreating: false,
                    },
                    Crew { current: half, max: half },
                ));
                state.pkunk_clones.push(clone_entity);
            }
        }
        UltimateVariant::Mmrnmhrm => {
            // The normal dispatch path skips the ship's primary +
            // special while this is on; the ultimate's weapons replace them.
            commands.entity(entity).try_insert(MmrxfActive);
            // The mega ship's pieces, all attached at full HP.
            state.mmrxf_piece_hp = crate::mmrxf_mega::PIECES.iter().map(|p| p.hp).collect();
            state.mmrxf_piece_lost = vec![0; crate::mmrxf_mega::PIECES.len()];
            state.mmrxf_gun_cd_s = [0.0; 3];
            state.mmrxf_volley = 0;
        }
        _ => {}
    }
    info!("ULTIMATE: P{} {} tick={}", ship.player_slot + 1, class.code(), tick.0);
}

// ----------------------------------------------------------------
// Phase machine (sim, every tick).
// ----------------------------------------------------------------

/// Advance the phase timer one tick, transition when a phase runs out,
/// and hold the pilot's ship in the cinematic's grip. Runs first in
/// `UltimateSim`, before the gate decides whether this tick is frozen.
fn advance_ultimate(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    online: Option<Res<crate::rollnet::OnlineMatch>>,
    alive: Query<(), With<Ship>>,
    mut ships: Query<(&mut AngularVelocity, Option<&mut HyperActive>, &mut Visibility), With<Ship>>,
) {
    if !state.active() {
        return;
    }
    // The pilot's ship died / was despawned mid-cinematic: tear down.
    let Some(p1) = state.player_entity.filter(|e| alive.get(*e).is_ok()) else {
        exit_cinematic(&mut state, &mut commands);
        return;
    };
    state.phase_ticks += 1;
    if state.phase_ticks >= phase_total_ticks(state.phase) {
        match next_phase(state.phase, state.variant) {
            Some(next) => {
                debug!("ultimate: {:?} → {:?} ({:?})", state.phase, next, state.variant);
                state.set_phase(next);
            }
            None => {
                exit_cinematic(&mut state, &mut commands);
                return;
            }
        }
    }
    state.phase_timer_s = state.phase_ticks as f32 * DT;

    let unleashing = state.phase == UltimatePhase::ArilouUnleashing;
    let spin = if unleashing { arilou_spin(online.is_some()) } else { 0.0 };
    let Ok((mut av, hyper, _vis)) = ships.get_mut(p1) else { return };
    if needs_lock(state.variant) {
        // Arilou spins; everyone else is pinned (Earthling locks its
        // heading so the blast goes straight).
        // The Umgah cone spins the Drone up while it fires.
        // and the Druuge spins on the spot as its wheel collapses.
        let forced = hypers::forced_spin(&state).or_else(|| druuge::forced_spin(&state));
        let spin = forced.unwrap_or(spin);
        av.0 = if state.variant == UltimateVariant::Arilou || forced.is_some() { spin } else { 0.0 };
        let want = HyperActive {
            forced_ang_vel: spin,
            beam_width_mult: if unleashing { 1.0 } else { 0.0 },
        };
        match hyper {
            Some(mut h) => {
                if h.forced_ang_vel != want.forced_ang_vel || h.beam_width_mult != want.beam_width_mult {
                    *h = want;
                }
            }
            None => {
                commands.entity(p1).try_insert(want);
            }
        }
    }
}

/// End the cinematic: release the pilot's ship, undo temporary
/// changes, remove the cinematic's sim entities, back to Idle.
fn exit_cinematic(state: &mut UltimateState, commands: &mut Commands) {
    debug!("ultimate: exit variant={:?} phase={:?}", state.variant, state.phase);
    let variant = state.variant;
    // A swallowed ship pops back out, whatever ended the combo.
    zfp::release_on_exit(state, commands);
    if let Some(p1) = state.player_entity {
        if let Ok(mut e) = commands.get_entity(p1) {
            e.try_remove::<HyperActive>();
            match variant {
                // Earthling keeps its blast velocity after the
                // cinematic; PostUltimateCoasting lets cap_velocity
                // and apply_player_input know not to snap it back.
                UltimateVariant::Earthling => {
                    e.try_insert(PostUltimateCoasting);
                }
                UltimateVariant::Mmrnmhrm => {
                    e.try_remove::<MmrxfActive>();
                }
                // The Umgah's spin dies away rather than snapping off.
                UltimateVariant::Umgah if state.phase == UltimatePhase::UmgahBlast => {
                    e.try_insert(hypers::SpinDown { w: hypers::UMGAH_SPIN_MAX });
                }
                // So does what's left of the Druuge wheel's.
                UltimateVariant::Druuge if state.phase == UltimatePhase::DruugeCollapse => {
                    e.try_insert(hypers::SpinDown { w: state.druuge_omega });
                }
                _ => {}
            }
        }
        let scale = state.orig_ship_scale;
        let speed = state.thraddash_orig_speed_max;
        let unhide = variant == UltimateVariant::Mmrnmhrm;
        commands.queue(move |w: &mut World| {
            let Ok(mut em) = w.get_entity_mut(p1) else { return };
            if let (Some(s), Some(mut xf)) = (scale, em.get_mut::<Transform>()) {
                xf.scale = s;
            }
            if let (Some(v), Some(mut d)) = (speed, em.get_mut::<crate::ship::ShipPhysicsDerived>()) {
                d.speed_max = v;
            }
            if let (true, Some(mut vis)) = (unhide, em.get_mut::<Visibility>()) {
                *vis = Visibility::Inherited;
            }
        });
    }
    for e in state.pkunk_clones.drain(..).chain(state.mycon_orbs.drain(..)) {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.sim_despawn();
        }
    }
    if let Some(opp) = state.chmmr_opponent {
        if let Ok(mut e) = commands.get_entity(opp) {
            e.try_remove::<HyperActive>();
        }
    }
    *state = UltimateState::default();
}

/// Drop any cinematic between matches (its entities are swept).
fn reset_ultimate(mut state: ResMut<UltimateState>, mut swarm: ResMut<ChmmrSwarm>) {
    *state = UltimateState::default();
    *swarm = ChmmrSwarm::default();
}

// ----------------------------------------------------------------
// Render: cinematic visuals follow the sim.
// ----------------------------------------------------------------

/// Spawn the cinematic's visuals (portrait, blade layers, glow halo,
/// Mmrnmhrm overlay) and play its stingers when the sim starts one;
/// tear them down when it ends — or when a rollback rewrites it.
#[allow(clippy::too_many_arguments)]
fn sync_ultimate_fx(
    state: Res<UltimateState>,
    mut fx: ResMut<UltimateFx>,
    mut commands: Commands,
    mut cameras: Query<(&mut Transform, &Projection), With<crate::starfield::PrimaryCamera>>,
    ships: Query<&Position, With<Ship>>,
    ultimate_meshes: Res<UltimateMeshes>,
    mut materials: ResMut<Assets<PortraitMaterial>>,
    mut glow_materials: ResMut<Assets<GlowMaterial>>,
    mut color_mats: ResMut<Assets<SoftBladeMaterial>>,
    assets: Res<AssetServer>,
    mut zoom_state: ResMut<ZoomState>,
) {
    let key = state.key();
    if fx.key == key {
        return;
    }
    let fx = &mut *fx;
    if fx.key.is_some() {
        let ents = fx
            .portrait_entity
            .take()
            .into_iter()
            .chain(fx.beam_entities.drain(..))
            .chain(fx.glow_entity.take())
            .chain(fx.mmrxf_overlay_entity.take());
        for e in ents {
            commands.entity(e).try_despawn();
        }
        if fx.orig_cam_scale > 0.0 {
            zoom_state.target_scale = fx.orig_cam_scale;
        }
    }
    let played = std::mem::take(&mut fx.played);
    *fx = UltimateFx { played, ..default() };
    let Some((entity, start)) = key else { return };
    fx.key = key;
    fx.variant = state.variant;
    let ship_p = ships.get(entity).ok().map(|p| p.0);

    if let Ok((mut cam_xf, projection)) = cameras.single_mut() {
        // Rebase the camera into the acting ship's arena cell. The
        // auto-follow camera lives in a CONTINUOUS frame that may have
        // drifted whole arenas away as the ships lapped the torus;
        // snapping it to the image nearest the ship keeps the on-screen
        // view identical while putting the dolly target next to it.
        if let Some(sp) = ship_p {
            let rebased = crate::physics::nearest_image(cam_xf.translation.truncate(), sp);
            cam_xf.translation.x = rebased.x;
            cam_xf.translation.y = rebased.y;
        }
        fx.orig_cam_pos = cam_xf.translation;
        fx.orig_cam_scale = match projection {
            Projection::Orthographic(ortho) => ortho.scale,
            _ => 1.0,
        };
    }
    let focus = Some(fx.orig_cam_pos.truncate());
    let quad_mesh = ultimate_meshes.quad.clone();

    // Portrait: Mesh2d + custom material with radial alpha fade.
    let material = materials.add(PortraitMaterial {
        image: assets.load(portrait_path(state.variant)),
        params: Vec4::ZERO,
    });
    fx.portrait_entity = Some(
        commands
            .spawn((
                UltimatePortraitTag,
                Mesh2d(quad_mesh.clone()),
                MeshMaterial2d(material.clone()),
                Transform::from_scale(Vec3::new(620.0, 930.0, 1.0))
                    .with_translation(Vec3::new(0.0, 0.0, 60.0)),
            ))
            .id(),
    );
    fx.portrait_material = Some(material);

    match state.variant {
        UltimateVariant::Arilou => {
            // Three layered blade triangles — core / mid / halo, each
            // with its own material so alphas animate independently.
            // Hidden until Unleashing.
            for layer in 0u8..3 {
                let (_w, color, z) = beam_layer_pose(layer, 0.0);
                let mat_handle = color_mats.add(SoftBladeMaterial { color: color.to_linear() });
                let id = commands
                    .spawn((
                        UltimateBeam { layer },
                        Mesh2d(ultimate_meshes.blade.clone()),
                        MeshMaterial2d(mat_handle.clone()),
                        Transform::from_translation(Vec3::new(0.0, 0.0, z)),
                        Visibility::Hidden,
                    ))
                    .id();
                fx.beam_materials.push(mat_handle);
                fx.beam_entities.push(id);
            }
        }
        UltimateVariant::Earthling => {
            // Pulsating bluish-white halo; driven by `tick_lightspeed_glow`.
            let glow_mat = glow_materials.add(GlowMaterial { params: Vec4::ZERO });
            let at = ship_p.map_or(Vec2::ZERO, |p| render_pos(p, focus));
            fx.glow_entity = Some(
                commands
                    .spawn((
                        LightspeedGlow,
                        Mesh2d(quad_mesh.clone()),
                        MeshMaterial2d(glow_mat.clone()),
                        Transform::from_scale(Vec3::new(240.0, 240.0, 1.0))
                            .with_translation(at.extend(0.40)),
                    ))
                    .id(),
            );
            fx.glow_material = Some(glow_mat);
        }
        _ => {}
    }

    // Sword-schwing + captain's voice, once per cinematic (a rollback
    // that re-simulates the trigger must not replay them).
    if !fx.played.contains(&(entity, start)) {
        fx.played.push_back((entity, start));
        while fx.played.len() > 16 {
            fx.played.pop_front();
        }
        commands.spawn((
            AudioPlayer::<AudioSource>(assets.load("ultimate/schwing.mp3")),
            PlaybackSettings::DESPAWN,
        ));
        let mut voice = commands.spawn((
            AudioPlayer::<AudioSource>(assets.load(voice_path(state.variant))),
            PlaybackSettings::DESPAWN,
            // Universal marker for the music-ducking hook in `audio.rs`.
            UltimateVoicePlayer,
        ));
        if state.variant == UltimateVariant::Arilou {
            voice.insert(ArilouVoicePlayer);
        }
    }
}

// ----------------------------------------------------------------
// Render: camera follow + portrait positioning.
// ----------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn drive_camera_during_ultimate(
    time: Res<Time<Real>>,
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut fx: ResMut<UltimateFx>,
    ships: Query<&Position, With<Ship>>,
    ship_lookup: Query<&Ship>,
    windows: Query<&Window>,
    mut cameras: Query<
        (&mut Transform, &mut Projection),
        (
            With<crate::starfield::PrimaryCamera>,
            Without<UltimatePortraitTag>,
            Without<UltimateBeam>,
            Without<BeamTrail>,
        ),
    >,
    mut portraits: Query<
        &mut Transform,
        (
            With<UltimatePortraitTag>,
            Without<Camera2d>,
            Without<UltimateBeam>,
            Without<BeamTrail>,
        ),
    >,
) {
    // Only the dramatic beats + the Pkunk reveal pan own the camera.
    // Every other phase is handed to the ordinary
    // `follow_ships_with_camera`.
    if !is_cinematic_camera_phase(state.phase) || fx.key.is_none() {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let orig = fx.orig_cam_pos.truncate();
    let image = |e: Entity| ships.get(e).ok().map(|p| crate::physics::nearest_image(p.0, orig));
    let Some(ship_pos) = image(p1) else { return };
    let t = render_phase_t(&state, &clock);

    let z = cameras.single().map(|(t, _)| t.translation.z).unwrap_or(999.0);
    let (target_pos, scale) = match state.phase {
        UltimatePhase::DramaticZoomIn => {
            let p = (t / PHASE_ZOOM_IN_S).clamp(0.0, 1.0);
            // Hard ease-out so the camera *snaps* toward the ship.
            let eased = 1.0 - (1.0 - p).powi(4);
            (
                orig.lerp(ship_pos, eased),
                fx.orig_cam_scale * (1.0 - eased) + HYPER_CAM_SCALE * eased,
            )
        }
        UltimatePhase::DramaticZoomOut => {
            let p = (t / PHASE_ZOOM_OUT_S).clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - p).powi(3);
            (
                ship_pos.lerp(orig, eased),
                HYPER_CAM_SCALE * (1.0 - eased) + fx.orig_cam_scale * eased,
            )
        }
        // Pkunk reveal: hold the close-up on the leader while the clones
        // pop in, then pan across the trio (still zoomed, still frozen).
        UltimatePhase::PkunkSummoning => (ship_pos, HYPER_CAM_SCALE),
        UltimatePhase::PkunkPan => {
            let mut positions: Vec<Vec2> = vec![ship_pos];
            positions.extend(state.pkunk_clones.iter().filter_map(|&c| image(c)));
            let centroid = positions.iter().copied().sum::<Vec2>() / positions.len() as f32;
            let leader = ship_pos;
            let c1 = positions.get(1).copied().unwrap_or(centroid);
            let c2 = positions.get(2).copied().unwrap_or(centroid);
            // Five beats across PKUNK_PAN_S: hold leader, pan to clone 1,
            // pan to clone 2, settle on the centroid, then ZOOM OUT to
            // the normal framing (the only beat that changes scale).
            let t = (t / PKUNK_PAN_S).clamp(0.0, 1.0);
            let ease = |s: f32| 1.0 - (1.0 - s.clamp(0.0, 1.0)).powi(3);
            if t < 0.18 {
                (leader, HYPER_CAM_SCALE)
            } else if t < 0.42 {
                (leader.lerp(c1, ease((t - 0.18) / 0.24)), HYPER_CAM_SCALE)
            } else if t < 0.66 {
                (c1.lerp(c2, ease((t - 0.42) / 0.24)), HYPER_CAM_SCALE)
            } else {
                let e = ease((t - 0.66) / 0.34);
                (
                    c2.lerp(centroid, e),
                    HYPER_CAM_SCALE * (1.0 - e) + fx.orig_cam_scale * e,
                )
            }
        }
        _ => return,
    };

    let Ok((mut cam_xf, mut projection)) = cameras.single_mut() else { return };
    cam_xf.translation = target_pos.extend(z);
    if let Projection::Orthographic(ref mut ortho) = *projection {
        ortho.scale = scale;
    }

    // Portrait zip animation: slide on during the zoom-in / Pkunk
    // reveal, slide off during the zoom-out.
    const ZIP_IN_S: f32 = 0.12;
    const ZIP_OUT_S: f32 = 0.18;
    let target = if matches!(
        state.phase,
        UltimatePhase::DramaticZoomIn | UltimatePhase::PkunkSummoning | UltimatePhase::PkunkPan
    ) {
        1.0
    } else {
        0.0
    };
    let rate = if target > fx.portrait_in_t { 1.0 / ZIP_IN_S } else { 1.0 / ZIP_OUT_S };
    let step = rate * time.delta_secs();
    if (target - fx.portrait_in_t).abs() <= step {
        fx.portrait_in_t = target;
    } else {
        fx.portrait_in_t += step * (target - fx.portrait_in_t).signum();
    }
    // Cubic ease-out so the slide-in lands gently.
    let eased = 1.0 - (1.0 - fx.portrait_in_t.clamp(0.0, 1.0)).powi(3);

    let Ok(mut portrait_xf) = portraits.single_mut() else { return };
    const MAX_SCREEN_DIM_PX: f32 = 320.0;
    let aspect = if fx.portrait_aspect > 0.0 { fx.portrait_aspect } else { 620.0 / 930.0 };
    let (w_px, h_px) = if aspect >= 1.0 {
        (MAX_SCREEN_DIM_PX, MAX_SCREEN_DIM_PX / aspect)
    } else {
        (MAX_SCREEN_DIM_PX * aspect, MAX_SCREEN_DIM_PX)
    };
    let (win_w, win_h) = match windows.single() {
        Ok(w) => (w.width().max(1.0), w.height().max(1.0)),
        Err(_) => (1280.0, 720.0),
    };
    let half_w_px = win_w * 0.5;
    let half_h_px = win_h * 0.5;
    const LEFT_MARGIN_PX: f32 = 12.0;
    let rest_x_world = (-half_w_px + LEFT_MARGIN_PX + w_px * 0.5) * scale;
    let off_x_world = (-half_w_px - w_px * 0.5 - LEFT_MARGIN_PX) * scale;
    let x_world = off_x_world + (rest_x_world - off_x_world) * eased;
    let slot = ship_lookup.get(p1).map(|s| s.player_slot).unwrap_or(0);
    let y_anchor_frac: f32 = 0.49;
    let y_world = if slot == 0 {
        half_h_px * y_anchor_frac * scale
    } else {
        -half_h_px * y_anchor_frac * scale
    };
    let pz = portrait_xf.translation.z;
    portrait_xf.translation = cam_xf.translation + Vec3::new(x_world, y_world, 0.0);
    portrait_xf.translation.z = pz;
    portrait_xf.scale = Vec3::new(w_px * scale, h_px * scale, 1.0);
}

/// Portrait opacity for the current beat: it only ever shows during the
/// camera-owning beats (zoom-in, zoom-out, the Pkunk reveal).
fn portrait_alpha(phase: UltimatePhase, t: f32) -> f32 {
    match phase {
        UltimatePhase::DramaticZoomIn => {
            // Fades to full over the first ~30% of the ram-in then HOLDS:
            // the rest of the window is a clear freeze-frame.
            let p = (t / PHASE_ZOOM_IN_S).clamp(0.0, 1.0);
            let fade = (p / 0.3).clamp(0.0, 1.0);
            1.0 - (1.0 - fade).powi(3)
        }
        UltimatePhase::DramaticZoomOut => 1.0 - (t / PHASE_ZOOM_OUT_S).clamp(0.0, 1.0),
        UltimatePhase::PkunkSummoning | UltimatePhase::PkunkPan => 1.0,
        _ => 0.0,
    }
}

/// Arilou blade brightness: snaps on over the first 8% of Unleashing,
/// holds, fades over the last 15%.
fn blade_alpha(state: &UltimateState, t: f32) -> f32 {
    if state.phase != UltimatePhase::ArilouUnleashing {
        return 0.0;
    }
    let p = (t / PHASE_UNLEASH_S).clamp(0.0, 1.0);
    if p < 0.08 {
        p / 0.08
    } else if p > 0.85 {
        ((1.0 - p) / 0.15).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// Portrait fade + Arilou blade layers (pose, colour, visibility).
#[allow(clippy::too_many_arguments)]
fn drive_portrait_and_beams(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    fx: Res<UltimateFx>,
    mut materials: ResMut<Assets<PortraitMaterial>>,
    mut color_mats: ResMut<Assets<SoftBladeMaterial>>,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<UltimateBeam>)>,
    mut beams: Query<(&UltimateBeam, &mut Transform, &mut Visibility)>,
) {
    if fx.key.is_none() {
        return;
    }
    let t = render_phase_t(&state, &clock);
    if let Some(mat) = fx.portrait_material.as_ref().and_then(|h| materials.get_mut(h)) {
        mat.params.x = portrait_alpha(state.phase, t) * 0.92;
    }
    let alpha = blade_alpha(&state, t);
    let owner = state.player_entity.and_then(|e| ships.get(e).ok());
    let show = alpha > 0.001 && owner.is_some();
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    for (beam, mut xf, mut vis) in &mut beams {
        let want = if show { Visibility::Visible } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        let Some((pos, rot)) = owner.filter(|_| show) else { continue };
        // Triangle mesh: apex at local (0, 0), base at (±0.5, 1). At the
        // ship with scale = (width, length) the apex sits on the hull
        // and the base reaches the tip.
        let world_dir = Vec2::new(-rot.sin, rot.cos);
        let angle = world_dir.y.atan2(world_dir.x) - std::f32::consts::FRAC_PI_2;
        let (w, color, z) = beam_layer_pose(beam.layer, alpha);
        xf.translation = render_pos(pos.0, focus).extend(z);
        xf.rotation = Quat::from_rotation_z(angle);
        xf.scale = Vec3::new(w, HYPER_BEAM_LEN, 1.0);
        if let Some(mat) = fx.beam_materials.get(beam.layer as usize).and_then(|h| color_mats.get_mut(h)) {
            mat.color = color.to_linear();
        }
    }
}

// ----------------------------------------------------------------
// Beam: pose each tick, deal damage, spawn smear trails.
// ----------------------------------------------------------------

/// Arilou blade gameplay (sim): damage what the blade touches and cut
/// asteroids / enemy shots in its sweep. The blade's look is drawn by
/// `drive_portrait_and_beams` and `crate::bladefx`.
#[allow(clippy::too_many_arguments)]
fn tick_ultimate_beams(
    time: Res<Time>,
    state: Res<UltimateState>,
    spatial: SpatialQuery,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    ship_lookup: Query<&Ship>,
    mut crews: Query<&mut Crew>,
    asteroids: Query<(Entity, &Position), With<crate::ship::Asteroid>>,
    projectiles: Query<(Entity, &Position, &crate::ship::Projectile), Without<Ship>>,
    assets: Res<AssetServer>,
    mut commands: Commands,
    online: Option<Res<crate::rollnet::OnlineMatch>>,
) {
    if state.variant != UltimateVariant::Arilou {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((pos, rot)) = ships.get(p1) else { return };
    let owner_pos = pos.0;
    // Blade only exists during Unleashing (same curve the visuals use).
    if blade_alpha(&state, state.phase_timer_s) <= 0.001 {
        return;
    }

    // Ship-local "forward" is +Y.
    let world_dir = Vec2::new(-rot.sin, rot.cos);

    // Raycast for damage. Visually the blade always extends
    // HYPER_BEAM_LEN — like a lightsaber poking through whatever
    // it touches.
    let filter = SpatialQueryFilter::default().with_excluded_entities([p1]);
    let dir = Dir2::new(world_dir).unwrap_or(Dir2::X);
    let hit = spatial.cast_ray(owner_pos, dir, HYPER_BEAM_LEN, true, &filter);

    if let Some(ref h) = hit {
        if let (Ok(target_ship), Ok(owner_ship)) = (ship_lookup.get(h.entity), ship_lookup.get(p1)) {
            if target_ship.player_slot != owner_ship.player_slot {
                if let Ok(mut crew) = crews.get_mut(h.entity) {
                    let dmg = (HYPER_DAMAGE_PER_SEC * time.delta_secs()).round() as i32;
                    if dmg > 0 {
                        crew.current = (crew.current - dmg).max(0);
                    }
                }
            }
        }
    }

    // Asteroids and other ships' shots in the blade's sweep arc are
    // destroyed. The blade spins fast (default 14 rad/s ≈ 0.22 rad per
    // 64 Hz tick); a ±0.18 rad window catches everything the sweep
    // passes through without false positives behind the ship.
    let blade_angle = world_dir.y.atan2(world_dir.x);
    // Widen the window if the blade spins faster than the default, so
    // a tick can't step over a target.
    let arilou_sweep_arc: f32 = (arilou_spin(online.is_some()) / 64.0 * 0.75).max(0.18);
    let in_sweep = |p: Vec2| -> bool {
        let v = crate::physics::min_image(p - owner_pos);
        let d2 = v.length_squared();
        if d2 > HYPER_BEAM_LEN * HYPER_BEAM_LEN || d2 < 1.0 {
            return false;
        }
        let mut delta = v.y.atan2(v.x) - blade_angle;
        while delta > std::f32::consts::PI {
            delta -= std::f32::consts::TAU;
        }
        while delta < -std::f32::consts::PI {
            delta += std::f32::consts::TAU;
        }
        // Widen the window near the hilt so small shots hugging the
        // ship are still cut (the arc is narrow in world units there).
        let slack = (14.0 / d2.sqrt()).min(0.6);
        delta.abs() <= arilou_sweep_arc + slack
    };
    for (ast_e, ast_pos) in &asteroids {
        if !in_sweep(ast_pos.0) {
            continue;
        }
        crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ast_pos.0, 24.0);
        if let Ok(mut ec) = commands.get_entity(ast_e) {
            ec.sim_despawn();
        }
    }
    for (pe, ppos, proj) in &projectiles {
        if proj.owner == p1 || !in_sweep(ppos.0) {
            continue;
        }
        crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ppos.0, 10.0);
        if let Ok(mut ec) = commands.get_entity(pe) {
            ec.sim_despawn();
        }
    }
}

/// Width / colour / z per beam layer (0 core, 1 mid, 2 halo).
/// `phase_alpha` scales overall brightness; widths are constant so
/// the layering doesn't shimmer.
fn beam_layer_pose(layer: u8, phase_alpha: f32) -> (f32, Color, f32) {
    let pa = phase_alpha.clamp(0.0, 1.0);
    match layer {
        0 => (12.0, Color::srgba(1.0, 1.0, 1.0, pa), 0.35),
        1 => (32.0, Color::srgba(0.6, 0.95, 1.0, 0.85 * pa), 0.32),
        _ => (68.0, Color::srgba(0.25, 0.55, 1.0, 0.45 * pa), 0.30),
    }
}

fn tick_beam_trails(
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut color_mats: ResMut<Assets<SoftBladeMaterial>>,
    mut q: Query<(Entity, &mut BeamTrail, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (e, mut trail, mut xf) in &mut q {
        trail.remaining_s -= dt;
        if trail.remaining_s <= 0.0 {
            commands.entity(e).try_despawn();
            continue;
        }
        let frac = (trail.remaining_s / trail.total_s).clamp(0.0, 1.0);
        let age = 1.0 - frac;

        // Alpha: gentle ease-out so the trail stays bright through
        // most of its life. Then *flickers* in the last 25% of the
        // lifetime — a low-amplitude sinusoid in `age` adds the
        // "ember sputtering out" feel.
        let mut alpha = trail.peak_alpha * frac.powf(0.6);
        if age > 0.75 {
            let flicker = (age * 60.0).sin() * 0.18;
            alpha = (alpha + alpha * flicker).max(0.0);
        }

        // Width billows outward as the smoke disperses (apex stays
        // at the ship — only the tip widens). Per-trail growth rate
        // so the puffs don't all expand uniformly. Length contracts
        // so the smear becomes a "puff" rather than a line.
        let width = trail.start_width * (1.0 + trail.width_growth * age);
        let length = trail.start_length * (1.0 - 0.30 * age);
        xf.scale = Vec3::new(width, length, 1.0);

        // Drift the ghost off the blade — wisps fling outward as
        // they age, gradually slowing (linear decel).
        let drift_factor = 1.0 - age * 0.6;
        let drift = trail.drift_vel * dt * drift_factor.max(0.0);
        xf.translation.x += drift.x;
        xf.translation.y += drift.y;

        if let Some(mat) = color_mats.get_mut(&trail.material) {
            let lin = trail.base_color.to_linear();
            mat.color = LinearRgba::new(lin.red, lin.green, lin.blue, alpha);
        }
    }
}

// ----------------------------------------------------------------
// Earthling jump-to-light-speed — glow, stretch, blast, trail.
// ----------------------------------------------------------------

/// Earthling wind-up (sim, `UltimateSim`, so it runs while frozen):
/// the ship loses all inertia and swells during the spring-load, then
/// snaps back to size on release.
fn tick_earthling_charge(
    state: Res<UltimateState>,
    mut ships: Query<(&mut Transform, &mut LinearVelocity), With<Ship>>,
) {
    if state.variant != UltimateVariant::Earthling {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((mut xf, mut lv)) = ships.get_mut(p1) else { return };
    // Uniform scale rather than a directional stretch: the ship renders
    // via pre-rotated sprite frames whose texture-Y axis is world-Y,
    // so a directional stretch would only read for the up frame.
    let stretch = match state.phase {
        UltimatePhase::EarthlingStretching => {
            // Ease-in cubic — wind-up accelerates toward release.
            let p = ((state.phase_ticks + 1) as f32 / phase_total_ticks(state.phase) as f32).clamp(0.0, 1.0);
            1.0 + (EARTH_STRETCH_PEAK - 1.0) * (p * p * p)
        }
        _ => 1.0,
    };
    if let Some(orig) = state.orig_ship_scale {
        let want = orig * stretch;
        if xf.scale != want {
            xf.scale = want;
        }
    }
    if matches!(
        state.phase,
        UltimatePhase::EarthlingCharging | UltimatePhase::EarthlingStretching
    ) {
        lv.0 = Vec2::ZERO;
    }
}

/// Pulsating glow that overlays the Earthling ship through the
/// Charging and Stretching phases (render only).
fn tick_lightspeed_glow(
    time: Res<Time<Real>>,
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    fx: Res<UltimateFx>,
    mut glow_mats: ResMut<Assets<GlowMaterial>>,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<LightspeedGlow>)>,
    mut glows: Query<&mut Transform, (With<LightspeedGlow>, Without<Ship>)>,
) {
    if fx.variant != UltimateVariant::Earthling {
        return;
    }
    let Some((pos, rot)) = state.player_entity.and_then(|e| ships.get(e).ok()) else {
        return;
    };
    let t = render_phase_t(&state, &clock);
    // Ramps up during Charging, holds during Stretching, vanishes at
    // Blasting. The high-frequency `sin` gives the breathing feel.
    let (base_intensity, halo_scale) = match state.phase {
        UltimatePhase::EarthlingCharging => {
            let p = (t / EARTH_CHARGE_S).clamp(0.0, 1.0);
            (p * p, 200.0 + 80.0 * p)
        }
        UltimatePhase::EarthlingStretching => {
            let p = (t / EARTH_STRETCH_S).clamp(0.0, 1.0);
            (1.0, 280.0 + 80.0 * (p * p))
        }
        UltimatePhase::EarthlingBlasting => {
            let p = (t / 0.12).clamp(0.0, 1.0);
            (1.0 - p, 360.0 + 200.0 * p)
        }
        _ => (0.0, 200.0),
    };
    let pulse = 0.75 + 0.25 * (time.elapsed_secs() * 14.0).sin();
    if let Some(mat) = fx.glow_material.as_ref().and_then(|h| glow_mats.get_mut(h)) {
        mat.params.x = (base_intensity * pulse).clamp(0.0, 1.0);
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    if let Some(mut xf) = fx.glow_entity.and_then(|g| glows.get_mut(g).ok()) {
        let at = render_pos(pos.0, focus);
        xf.translation.x = at.x;
        xf.translation.y = at.y;
        // Rotate the halo to match ship facing and elongate it along
        // the forward axis so the glow points where the jump will go.
        xf.rotation = Quat::from_rotation_z(rot.sin.atan2(rot.cos));
        xf.scale = Vec3::new(halo_scale * 0.7, halo_scale, 1.0);
    }
}

/// Earthling blast: ship slams forward at 4× speed_max along the
/// direction it was facing at the start of the blast, deals massive
/// contact damage to anything overlapping it each tick.
fn tick_earthling_blast(
    time: Res<Time>,
    mut state: ResMut<UltimateState>,
    spatial: SpatialQuery,
    ships: Query<(&Position, &Rotation), With<Ship>>,
    ship_lookup: Query<&Ship>,
    derived_q: Query<&crate::ship::ShipPhysicsDerived>,
    mut lin_vels: Query<&mut LinearVelocity, With<Ship>>,
    mut crews: Query<&mut Crew>,
) {
    if state.variant != UltimateVariant::Earthling
        || state.phase != UltimatePhase::EarthlingBlasting
    {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((pos, rot)) = ships.get(p1) else { return };

    // Lock the blast direction the first tick — the ship's
    // orientation at the moment of spring-release. After that the
    // ship can't be steered.
    if state.blast_dir.is_none() {
        let world_dir = Vec2::new(-rot.sin, rot.cos);
        state.blast_dir = Some(world_dir);
    }
    let dir = state.blast_dir.unwrap();

    // Override LinearVelocity each frame so cap_velocity / damping
    // can't slow us. (`cap_velocity` is also patched to skip
    // HyperActive ships as a belt-and-suspenders.)
    let speed_max = derived_q
        .get(p1)
        .map(|d| d.speed_max)
        .unwrap_or(200.0);
    let target_vel = dir * speed_max * EARTH_BLAST_SPEED_MULT;
    if let Ok(mut lv) = lin_vels.get_mut(p1) {
        lv.0 = target_vel;
    }

    // Damage everything overlapping the ship's circle this tick.
    // We use a circle shape-intersection ahead of the ship covering
    // the swept area for this frame, so a tiny enemy doesn't
    // tunnel through between physics steps.
    let frame_travel = target_vel.length() * time.delta_secs();
    // Probe radius scales with per-frame travel so a 2x-faster
    // blast still catches small enemies between physics steps.
    let probe_radius = 80.0_f32.max(frame_travel * 0.8);
    let probe_center = pos.0 + dir * frame_travel * 0.5;
    let filter = SpatialQueryFilter::default().with_excluded_entities([p1]);
    let hits = spatial.shape_intersections(
        &Collider::circle(probe_radius),
        probe_center,
        0.0,
        &filter,
    );
    let dmg = (EARTH_BLAST_DMG_PER_SEC * time.delta_secs()).round() as i32;
    if dmg > 0 {
        for hit_entity in hits {
            if let (Ok(target_ship), Ok(owner_ship)) =
                (ship_lookup.get(hit_entity), ship_lookup.get(p1))
            {
                if target_ship.player_slot != owner_ship.player_slot {
                    if let Ok(mut crew) = crews.get_mut(hit_entity) {
                        crew.current = (crew.current - dmg).max(0);
                    }
                }
            }
        }
    }

    // The smoke wake and shock-wave ripple are drawn by crate::wakefx.
}

/// Tick + fade out the jagged blast trails. Same shape as
/// `tick_beam_trails` but with a faster, more violent decay.
fn tick_blast_trails(
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut color_mats: ResMut<Assets<SoftBladeMaterial>>,
    mut q: Query<(Entity, &mut BlastTrail, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (e, mut trail, mut xf) in &mut q {
        trail.remaining_s -= dt;
        if trail.remaining_s <= 0.0 {
            commands.entity(e).try_despawn();
            continue;
        }
        let frac = (trail.remaining_s / trail.total_s).clamp(0.0, 1.0);
        let age = 1.0 - frac;
        // Width contracts as it fades — opposite of the beam smoke
        // billow; here we want the streak to thin out as it dies.
        xf.scale.x *= 0.985;
        // Length stretches slightly so the streak "leans" away.
        xf.scale.y *= 1.004;
        let alpha = trail.peak_alpha * frac.powf(0.8) * (1.0 - 0.4 * age);
        if let Some(mat) = color_mats.get_mut(&trail.material) {
            let lin = trail.base_color.to_linear();
            mat.color = LinearRgba::new(lin.red, lin.green, lin.blue, alpha.max(0.0));
        }
    }
}

// ----------------------------------------------------------------
// Yehat — battle fleet ultimate
// ----------------------------------------------------------------

/// One blue orb spawns on entry to `YehatSummoning` and traces a
/// one-stroke 5-pointed star (pentagram) around the Terminator. Runs in
/// `UltimateSim` (the summoning beat is frozen).
fn tick_yehat_summon(
    state: Res<UltimateState>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut color_mats: ResMut<Assets<ColorMaterial>>,
    ships: Query<(&Position, &Ship)>,
) {
    if state.variant != UltimateVariant::Yehat
        || state.phase != UltimatePhase::YehatSummoning
        || state.phase_ticks != 0
    {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship_pos, ship)) = ships.get(p1) else { return };
    let pos = ship_pos.0 + star_point(0.0, YEHAT_ORB_RADIUS);
    let mesh = meshes.add(Circle::new(YEHAT_ORB_SIZE * 0.5));
    let mat = color_mats.add(ColorMaterial::from(Color::srgb(0.35, 0.65, 1.0)));
    commands.spawn((
        YehatOrb {
            owner: p1,
            owner_slot: ship.player_slot,
            age_s: 0.0,
            phase: 0.0,
            absorbed_damage: 0,
        },
        Mesh2d(mesh),
        MeshMaterial2d(mat),
        Transform::from_translation(pos.extend(0.45)),
    ));
}

/// Persistent (sim): move the orb along its star path around the owner,
/// age it, and despawn at the end of its life. Runs in normal gameplay,
/// so the orb outlives the cinematic.
fn tick_yehat_orb(
    time: Res<Time>,
    mut commands: Commands,
    ships: Query<&Position, With<Ship>>,
    mut orbs: Query<(Entity, &mut YehatOrb, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (e, mut orb, mut xf) in &mut orbs {
        // Owner ship gone (died / despawned) → the orb goes with it.
        let Ok(owner_pos) = ships.get(orb.owner) else {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
            continue;
        };
        orb.age_s += dt;
        if orb.age_s >= YEHAT_ORB_LIFE_S {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
            continue;
        }
        orb.phase += YEHAT_ORB_STAR_RATE * dt;
        let world = owner_pos.0 + star_point(orb.phase, YEHAT_ORB_RADIUS);
        xf.translation.x = world.x;
        xf.translation.y = world.y;
    }
}

// ----------------------------------------------------------------
// Spathi — missile storm ultimate
// ----------------------------------------------------------------

/// Spawn `SPATHI_MISSILE_COUNT` homing missiles in every direction
/// once, at the start of the Barrage phase. They use the existing
/// projectile + Homing pipeline.
fn tick_spathi_barrage(
    state: Res<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    sim_rand: crate::rng::SimRand,
    ships: Query<(&Position, &Ship)>,
) {
    if state.variant != UltimateVariant::Spathi
        || state.phase != UltimatePhase::SpathiBarrage
        // Fire once, on the phase's first tick.
        || state.phase_ticks != 0
    {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship_pos, ship)) = ships.get(p1) else { return };
    let world = ship_pos.0;
    let speed = 110.0 * crate::ship::SC2_VEL_SCALE;
    let mut rng = sim_rand.keyed(
        crate::rng::salt("ult_spathi_barrage"),
        crate::rng::ship_key(ship.player_slot, world),
    );

    for i in 0..SPATHI_MISSILE_COUNT {
        let theta = (i as f32) * std::f32::consts::TAU / SPATHI_MISSILE_COUNT as f32;
        let jitter = rng.signed_unit() * 0.1;
        let dir = Vec2::new((theta + jitter).cos(), (theta + jitter).sin());
        let init_angle = dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2;
        commands.spawn((
            crate::ship::Projectile {
                owner: p1,
                damage: 5,
                lifetime: 3.5,
            },
            crate::ship::Homing {
                target: None,
                turn_rate: crate::ship::sc2_turning(2.5),
            },
            Sprite {
                image: assets.load("ships/spael/sprites/shot_a01.png"),
                color: Color::srgb(1.0, 0.7, 0.85),
                custom_size: Some(Vec2::splat(10.0)),
                ..default()
            },
            Transform::from_translation(world.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle(6.0),
            Sensor,
            Mass(0.5),
            Position(world + dir * 30.0),
            Rotation::radians(init_angle),
            LinearVelocity(dir * speed),
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ));
    }
}

// ----------------------------------------------------------------
// Chenjesu — crystal tempest ultimate
// ----------------------------------------------------------------

/// Every CHEBR_RING_INTERVAL_S (in whole ticks) during ChenjesuTempest,
/// emit a ring of CHEBR_RING_SIZE crystal shards radiating outward.
fn tick_chenjesu_tempest(
    state: Res<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    sim_rand: crate::rng::SimRand,
    ships: Query<(&Position, &Ship)>,
) {
    if state.variant != UltimateVariant::Chenjesu
        || state.phase != UltimatePhase::ChenjesuTempest
    {
        return;
    }
    // One ring every CHEBR_RING_INTERVAL_S, counted in whole ticks.
    let interval = secs_to_ticks(CHEBR_RING_INTERVAL_S);
    if (state.phase_ticks + 1) % interval != 0 {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship_pos, ship)) = ships.get(p1) else { return };

    let world = ship_pos.0;
    let speed = 80.0 * crate::ship::SC2_VEL_SCALE;
    let mut rng = sim_rand.keyed(
        crate::rng::salt("ult_chenjesu_tempest"),
        crate::rng::ship_key(ship.player_slot, world),
    );
    let theta_offset = rng.f32() * std::f32::consts::TAU;
    for i in 0..CHEBR_RING_SIZE {
        let theta = theta_offset + (i as f32) * std::f32::consts::TAU / CHEBR_RING_SIZE as f32;
        let dir = Vec2::new(theta.cos(), theta.sin());
        let init_angle = dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2;
        let speed_mult = 0.7 + rng.f32() * 0.6;
        let mut verts = [Vec2::ZERO; 3];
        for (j, v) in verts.iter_mut().enumerate() {
            let base_a = j as f32 * std::f32::consts::TAU / 3.0;
            let a = base_a + rng.signed_unit() * 0.30;
            let r = 4.0 + rng.f32() * 5.0;
            *v = Vec2::new(a.cos() * r, a.sin() * r);
        }
        let ang_v = rng.signed_unit() * 6.0;
        commands.spawn((
            crate::ship::Projectile {
                owner: p1,
                damage: 2,
                lifetime: 2.4,
            },
            // Canon Chenjesu crystal shard art (chebr spriteExtra,
            // shot_e: 64 rotation frames).
            crate::ship::rot_shot_from(
                (0..64)
                    .map(|i| assets.load(format!("ships/chebr/sprites/shot_e_{i:02}_tga.png")))
                    .collect(),
            ),
            Transform::from_translation((world + dir * 24.0).extend(0.5)),
            RigidBody::Dynamic,
            Collider::triangle(verts[0], verts[1], verts[2]),
            Sensor,
            Mass(0.6),
            Position(world + dir * 24.0),
            Rotation::radians(init_angle),
            LinearVelocity(dir * speed * speed_mult),
            AngularVelocity(ang_v),
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ));
    }
}

// The Shofixti combo (Glory comet) lives in `shofixti`.

// ----------------------------------------------------------------
// Pkunk — clone-formation ultimate
// ----------------------------------------------------------------

/// Tick PkunkClone lifetimes during PkunkFormation; despawn when
/// the timer expires. The clones share the player's input by
/// virtue of having the same player_slot, so no input plumbing is
/// needed here — they just fly with the same controls until the
/// timer runs out.
fn tick_pkunk_clones(
    time: Res<Time>,
    state: Res<UltimateState>,
    mut commands: Commands,
    mut clones: Query<(Entity, &mut PkunkClone)>,
) {
    // Only count down while the formation is active. During earlier
    // frozen phases the clones exist but their timer doesn't run.
    if state.phase != UltimatePhase::PkunkFormation {
        return;
    }
    let dt = time.delta_secs();
    for (e, mut clone) in &mut clones {
        clone.remaining_s -= dt;
        if clone.remaining_s <= 0.0 {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
        }
    }
}

/// How far a clone has warped into view (0 hidden → 1 solid): it pops
/// in over 0.15 s once the reveal pan reaches its spot. Derived from
/// the phase clock, so a rollback can't leave it half-way.
fn clone_warp(state: &UltimateState, t: f32, reveal_at: f32) -> f32 {
    match state.phase {
        UltimatePhase::PkunkPan => ((t - reveal_at * PKUNK_PAN_S) / 0.15).clamp(0.0, 1.0),
        UltimatePhase::PkunkFormation => 1.0,
        // Clones outlive the cinematic (until their timer ends).
        UltimatePhase::Idle => 1.0,
        _ => {
            if state.variant == UltimateVariant::Pkunk {
                0.0
            } else {
                1.0
            }
        }
    }
}

/// Ghostly aura behind each clone so the player can tell clones from
/// the real Pkunk (render only: auras are spawned here, keyed by
/// clone, and removed when their clone is gone).
#[allow(clippy::too_many_arguments)]
fn tick_pkunk_auras(
    time: Res<Time<Real>>,
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    meshes: Res<UltimateMeshes>,
    mut commands: Commands,
    mut by_clone: Local<std::collections::HashMap<Entity, Entity>>,
    clone_pose: Query<(Entity, &Position, &PkunkClone), With<crate::ship::Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<PkunkAura>)>,
    mut auras: Query<(&mut Transform, &MeshMaterial2d<GlowMaterial>), With<PkunkAura>>,
    mut glow_mats: ResMut<Assets<GlowMaterial>>,
) {
    let t = time.elapsed_secs();
    let pt = render_phase_t(&state, &clock);
    let cinematic_active = matches!(
        state.phase,
        UltimatePhase::PkunkSummoning | UltimatePhase::PkunkPan | UltimatePhase::PkunkFormation
    );
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    // Clone gone → aura gone.
    by_clone.retain(|clone, aura| {
        let keep = clone_pose.get(*clone).is_ok();
        if !keep {
            commands.entity(*aura).try_despawn();
        }
        keep
    });
    for (clone_e, pos, clone) in &clone_pose {
        let at = render_pos(pos.0, focus);
        let aura_e = *by_clone.entry(clone_e).or_insert_with(|| {
            let mat = glow_mats.add(GlowMaterial { params: Vec4::new(1.0, 0.0, 0.0, 0.0) });
            commands
                .spawn((
                    PkunkAura { clone: clone_e },
                    Mesh2d(meshes.quad.clone()),
                    MeshMaterial2d(mat),
                    // Soft halo ~2× ship footprint.
                    Transform::from_scale(Vec3::new(180.0, 180.0, 1.0)).with_translation(at.extend(0.10)),
                ))
                .id()
        });
        let Ok((mut xf, mat_handle)) = auras.get_mut(aura_e) else { continue };
        xf.translation.x = at.x;
        xf.translation.y = at.y;
        let base = if clone.retreating { 1.4 } else { 1.0 };
        let pulse = 0.7 + 0.3 * (t * 5.0).sin();
        let life = (clone.remaining_s / clone.total_s).clamp(0.0, 1.0);
        let visible = if cinematic_active {
            clone_warp(&state, pt, clone.reveal_at_pan_t) * life
        } else {
            0.0
        };
        if let Some(mat) = glow_mats.get_mut(mat_handle.id()) {
            mat.params.x = base * pulse * visible;
        }
    }
}

/// Pulsing magenta-cyan tint on PkunkClone sprites so the player can
/// tell the ephemeral copies from the real ship; alpha follows the
/// warp-in and wears thin as the clone's timer runs out (render only).
fn tick_pkunk_clone_visual(
    time: Res<Time<Real>>,
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut clones: Query<(&PkunkClone, &mut Sprite)>,
) {
    let t = time.elapsed_secs();
    let pt = render_phase_t(&state, &clock);
    for (clone, mut sprite) in &mut clones {
        let warp = clone_warp(&state, pt, clone.reveal_at_pan_t);
        let phase = (t * 4.0).sin() * 0.5 + 0.5;
        let g = 0.45 + 0.4 * phase;
        let b = 0.85 + 0.15 * (1.0 - phase);
        let life = (clone.remaining_s / clone.total_s).clamp(0.0, 1.0);
        let alpha = (0.45 + 0.45 * life) * warp;
        sprite.color = Color::srgba(1.0, g, b, alpha);
    }
}

/// Each frame while the cinematic is active, check whether the
/// portrait image has finished decoding; if so, snapshot its
/// width/height ratio so `drive_camera_during_ultimate` can scale
/// the portrait without stretching. The probe is cheap (a couple
/// of asset lookups) and stops the moment the aspect is known.
fn detect_portrait_aspect(
    mut fx: ResMut<UltimateFx>,
    images: Res<Assets<Image>>,
    materials: Res<Assets<PortraitMaterial>>,
) {
    if fx.portrait_aspect > 0.0 || fx.key.is_none() {
        return;
    }
    let Some(mat) = fx.portrait_material.as_ref().and_then(|h| materials.get(h)) else { return };
    let Some(image) = images.get(&mat.image) else { return };
    let size = image.size();
    if size.x > 0 && size.y > 0 {
        fx.portrait_aspect = size.x as f32 / size.y as f32;
    }
}

// ----------------------------------------------------------------
// Slylandro — asteroid storm ultimate
// ----------------------------------------------------------------

/// Slylandro flow split across two phases:
///   - On entry to SlylandroCharging: zero every Asteroid's
///     linear + angular velocity ("dead stop") and stamp the
///     SlylandroLaunched marker so they immediately start
///     glowing. No impulse yet — the rocks just freeze + light up.
///   - On entry to SlylandroStorm: pick the nearest enemy ship,
///     compute a *predictive* intercept for each asteroid using
///     the target's current velocity, and write that intercept
///     velocity as a one-shot impulse. Speeds are randomised in
///     [SLYP_LAUNCH_SPEED_MIN, _MAX], aim is jittered by at most
///     SLYP_AIM_JITTER_RAD on either side.
fn tick_slylandro_storm(
    state: Res<UltimateState>,
    mut commands: Commands,
    rand: crate::rng::SimRand,
    ships: Query<(Entity, &crate::ship::Ship, &Position, &LinearVelocity)>,
    mut asteroids: Query<
        (
            Entity,
            &mut LinearVelocity,
            &mut AngularVelocity,
            &Position,
            Option<&SlylandroLaunched>,
        ),
        (With<crate::ship::Asteroid>, Without<crate::ship::Ship>),
    >,
) {
    if state.variant != UltimateVariant::Slylandro || state.phase_ticks != 0 {
        return;
    }
    let Some(firer) = state.player_entity else { return };

    // Phase 1: freeze + arm. Once, on entry to Charging.
    if state.phase == UltimatePhase::SlylandroCharging {
        let mut stopped = 0;
        for (asteroid, mut lin, mut ang, _pos, marker) in &mut asteroids {
            if marker.is_some() {
                continue;
            }
            lin.0 = Vec2::ZERO;
            ang.0 = 0.0;
            commands.entity(asteroid).try_insert(SlylandroLaunched {
                owner: firer,
                damage: SLYP_ASTEROID_DAMAGE,
                remaining_s: SLYP_ARMED_LIFE_S,
                total_s: SLYP_ARMED_LIFE_S,
                hit_flash_remaining_s: 0.0,
            });
            stopped += 1;
        }
        debug!("Slylandro storm: froze {} asteroids", stopped);
        return;
    }

    // Phase 2: launch impulse. Once, on entry to Storm.
    if state.phase != UltimatePhase::SlylandroStorm {
        return;
    }
    let Ok((_, firer_ship, firer_pos, _)) = ships.get(firer) else { return };
    let firer_slot = firer_ship.player_slot;

    // Aim the swarm at the nearest non-friendly ship (wrap-aware; ties
    // go to the lowest slot / ship key, never query order).
    let target_state = ships
        .iter()
        .filter(|(e, s, ..)| *e != firer && s.player_slot != firer_slot)
        .map(|(_, s, p, v)| {
            let d2 = crate::physics::min_image(p.0 - firer_pos.0).length_squared();
            (d2, s.player_slot, crate::rng::ship_key(s.player_slot, p.0), p.0, v.0)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
        .map(|(_, _, _, p, v)| (p, v));
    // No enemy → aim toward the world centre.
    let (target_pos, target_vel) = target_state.unwrap_or((Vec2::ZERO, Vec2::ZERO));

    // Draws are keyed per asteroid (see `SimRand`), so iteration order
    // doesn't matter.
    let mut count = 0;
    for (_asteroid, mut vel, _ang, pos, marker) in &mut asteroids {
        if marker.is_none() {
            // Asteroid wasn't armed during charging — skip.
            continue;
        }
        let mut rng = rand.keyed(crate::rng::salt("slylandro_storm"), crate::rng::pos_key(pos.0));
        let speed = SLYP_LAUNCH_SPEED_MIN + rng.f32() * (SLYP_LAUNCH_SPEED_MAX - SLYP_LAUNCH_SPEED_MIN);
        // Predictive aim at the target's nearest image: solve for the
        // time τ at which a rock launched at `speed` meets it; fall
        // back to a direct aim if there's no positive root.
        let delta = crate::physics::min_image(target_pos - pos.0);
        let intercept_dir = match intercept_time(delta, target_vel, speed) {
            Some(tau) => {
                let aim = delta + target_vel * tau;
                if aim.length_squared() > 1.0 {
                    aim.normalize()
                } else {
                    delta.normalize_or_zero()
                }
            }
            None => delta.normalize_or_zero(),
        };
        // Small random jitter so the swarm doesn't read as lines
        // converging to a point.
        let jitter = rng.signed_unit() * SLYP_AIM_JITTER_RAD;
        let (cj, sj) = (jitter.cos(), jitter.sin());
        let dir = Vec2::new(
            intercept_dir.x * cj - intercept_dir.y * sj,
            intercept_dir.x * sj + intercept_dir.y * cj,
        );
        vel.0 = dir * speed;
        count += 1;
    }
    debug!("Slylandro storm: launched {} asteroids", count);
}

/// Classic intercept-time solver for a projectile launching from
/// the origin at speed `s` toward a target moving with velocity
/// `tv` and current relative position `d`. Returns the smaller
/// positive root of `(tv·tv - s²)·t² + 2(d·tv)·t + d·d = 0`, or
/// `None` if no positive intercept exists (target outrunning a
/// slow projectile is the typical failure case).
fn intercept_time(d: Vec2, tv: Vec2, s: f32) -> Option<f32> {
    let a = tv.length_squared() - s * s;
    let b = 2.0 * d.dot(tv);
    let c = d.length_squared();
    if a.abs() < 1e-6 {
        if b.abs() < 1e-6 {
            return None;
        }
        let t = -c / b;
        return (t > 0.0).then_some(t);
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return None;
    }
    let sd = disc.sqrt();
    let t1 = (-b + sd) / (2.0 * a);
    let t2 = (-b - sd) / (2.0 * a);
    // Smallest positive root (= soonest intercept).
    let candidates = [t1, t2];
    candidates
        .iter()
        .copied()
        .filter(|t| t.is_finite() && *t > 0.0)
        .fold(None, |acc: Option<f32>, t| match acc {
            None => Some(t),
            Some(prev) => Some(prev.min(t)),
        })
}

/// Count down each armed asteroid's glow timer and hit flash (sim);
/// expiry removes the marker so it's a benign drifting rock again.
fn tick_slylandro_launched(
    time: Res<Time>,
    mut commands: Commands,
    mut q: Query<(Entity, &mut SlylandroLaunched)>,
) {
    let dt = time.delta_secs();
    for (e, mut launched) in &mut q {
        launched.remaining_s -= dt;
        launched.hit_flash_remaining_s = (launched.hit_flash_remaining_s - dt).max(0.0);
        if launched.remaining_s <= 0.0 {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.try_remove::<SlylandroLaunched>();
            }
        }
    }
}

/// Render side of the storm: hot cyan-white tint on armed rocks (white
/// flash after a hit) plus a fading ghost trail; rocks that stop being
/// armed get their normal tint back.
fn tick_slylandro_glow(
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut tinted: Local<std::collections::HashSet<Entity>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<SlylandroLaunched>)>,
    mut armed: Query<(Entity, &SlylandroLaunched, &mut Sprite, &Position, &Transform)>,
    mut sprites: Query<&mut Sprite, Without<SlylandroLaunched>>,
) {
    let t = time.elapsed_secs();
    // Done glowing (or rolled back to before the storm) — restore the
    // native colour.
    tinted.retain(|e| {
        if armed.contains(*e) {
            return true;
        }
        if let Ok(mut s) = sprites.get_mut(*e) {
            s.color = Color::WHITE;
        }
        false
    });
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    for (e, launched, mut sprite, pos, xf) in &mut armed {
        tinted.insert(e);
        let life_frac = (launched.remaining_s / launched.total_s).clamp(0.0, 1.0);
        let flash = (launched.hit_flash_remaining_s / SLYP_HIT_FLASH_S).clamp(0.0, 1.0);
        if flash > 0.0 {
            sprite.color = Color::WHITE;
        } else {
            let pulse = (t * 18.0).sin() * 0.5 + 0.5;
            let r = 0.65 + 0.35 * pulse * life_frac;
            let g = 0.85 + 0.15 * pulse;
            let a = 0.6 + 0.4 * pulse * life_frac;
            sprite.color = Color::srgba(r, g, 1.0, a);
        }
        // One fading ghost copy per asteroid per frame — the "comet
        // trail" look, reusing the rock's current sprite image.
        let trail_color = Color::srgba(0.55, 0.85, 1.0, 0.55 * life_frac);
        commands.spawn((
            AsteroidGhost {
                remaining_s: 0.40,
                total_s: 0.40,
                base_color: trail_color,
            },
            Sprite {
                image: sprite.image.clone(),
                color: trail_color,
                custom_size: sprite.custom_size,
                ..default()
            },
            Transform {
                translation: render_pos(pos.0, focus).extend(0.05),
                rotation: xf.rotation,
                scale: xf.scale,
            },
        ));
    }
}

/// Decay each AsteroidGhost's alpha + slight scale over its life and
/// despawn at zero (render only).
fn tick_asteroid_ghosts(
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut q: Query<(Entity, &mut AsteroidGhost, &mut Sprite, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (e, mut ghost, mut sprite, mut xf) in &mut q {
        ghost.remaining_s -= dt;
        if ghost.remaining_s <= 0.0 {
            commands.entity(e).try_despawn();
            continue;
        }
        let frac = (ghost.remaining_s / ghost.total_s).clamp(0.0, 1.0);
        let lin = ghost.base_color.to_linear();
        let alpha = lin.alpha * frac.powf(0.6);
        sprite.color = Color::srgba(lin.red, lin.green, lin.blue, alpha);
        xf.scale *= 0.985;
    }
}

/// CollisionStart handler for launched asteroids. On any contact
/// between a SlylandroLaunched asteroid and a Ship that isn't the
/// firer, deduct `damage` crew (shield-multiplied). The asteroid
/// itself isn't despawned — it keeps bouncing through the field
/// for the rest of its glow timer, potentially hitting the same
/// target multiple times.
fn handle_slylandro_asteroid_hits(
    mut commands: Commands,
    mut reader: MessageReader<CollisionStart>,
    launched: Query<&SlylandroLaunched>,
    positions: Query<&Position>,
    ships: Query<&crate::ship::Ship>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
    assets: Res<AssetServer>,
) {
    for event in reader.read() {
        let (asteroid, ship_e) = if launched.get(event.collider1).is_ok() {
            (event.collider1, event.collider2)
        } else if launched.get(event.collider2).is_ok() {
            (event.collider2, event.collider1)
        } else {
            continue;
        };
        let damage_amt = {
            let Ok(launch) = launched.get(asteroid) else { continue };
            if launch.owner == ship_e {
                continue;
            }
            launch.damage
        };
        // Only damage ships — bounces off other asteroids or
        // projectiles are physics-only.
        if ships.get(ship_e).is_err() {
            continue;
        }
        let factor = shields.get(ship_e).map(|s| s.damage_factor).unwrap_or(1.0);
        let dmg = ((damage_amt as f32 * factor).round() as i32).max(0);
        if dmg <= 0 {
            continue;
        }
        if let Ok(mut crew) = crews.get_mut(ship_e) {
            crew.current = (crew.current - dmg).max(0);
        }
        // Asteroid explodes on contact. `replenish_asteroids` spawns a
        // new (non-attacking) rock off-screen shortly after.
        if let Ok(ast_pos) = positions.get(asteroid) {
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, ast_pos.0, 24.0);
        }
        if let Ok(mut ec) = commands.get_entity(asteroid) {
            ec.sim_despawn();
        }
    }
}

/// Spawn the Arilou stinger SFX the instant the cinematic enters
/// `ArilouUnleashing` (i.e. exactly when the blade swings start)
/// and tag it with `ArilouStinger` carrying the attack duration.
/// `tick_arilou_stinger` then fades the AudioSink volume linearly
/// over that window so the SFX matches the attack's lifetime.
fn spawn_arilou_stinger_on_unleash(
    state: Res<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut played: Local<Option<(Entity, u64)>>,
) {
    if state.variant != UltimateVariant::Arilou || state.phase != UltimatePhase::ArilouUnleashing {
        return;
    }
    // Once per cinematic, keyed by (ship, start tick), so a rollback
    // that replays the unleash doesn't play it twice.
    let key = state.key();
    if key.is_none() || *played == key {
        return;
    }
    *played = key;
    let remaining = (PHASE_UNLEASH_S - state.phase_timer_s).max(0.05);
    commands.spawn((
        AudioPlayer::<AudioSource>(assets.load("ultimate/arisk_stinger.mp3")),
        PlaybackSettings::DESPAWN,
        ArilouStinger {
            total_s: PHASE_UNLEASH_S,
            remaining_s: remaining,
        },
    ));
}

/// Fade the Arilou stinger SFX volume linearly from 1.0 → 0.0 over
/// its attack window; despawn the entity at zero so the cinematic
/// finishes clean. AudioSink is added by bevy_audio once playback
/// actually starts, so we look it up via the Option<&AudioSink>
/// query and only call .set_volume() once it's present.
fn tick_arilou_stinger(
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut q: Query<(Entity, &mut ArilouStinger, Option<&mut AudioSink>)>,
) {
    let dt = time.delta_secs();
    for (e, mut stinger, sink) in &mut q {
        stinger.remaining_s -= dt;
        if stinger.remaining_s <= 0.0 {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.try_despawn();
            }
            continue;
        }
        if let Some(mut sink) = sink {
            let frac = (stinger.remaining_s / stinger.total_s).clamp(0.0, 1.0);
            sink.set_volume(bevy::audio::Volume::Linear(frac));
        }
    }
}

/// Builds the quad and triangle meshes at Startup, inserts them
/// into the Mesh asset registry, and stashes STRONG handles in
/// `UltimateMeshes` so they survive asset GC. The cinematic code
/// then hands out clones of those strong handles instead of
/// relying on the (now-deprecated) `uuid_handle!` consts, which
/// were `Handle::Uuid` and didn't keep their referent alive.
pub fn build_ultimate_meshes(
    mut meshes: ResMut<Assets<Mesh>>,
    mut ultimate_meshes: ResMut<UltimateMeshes>,
) {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};

    // 1×1 quad for the portrait + glow halo. Width/height come
    // from `Transform.scale`.
    ultimate_meshes.quad = meshes.add(Rectangle::new(1.0, 1.0));

    // Isosceles triangle with apex at local (0, 0), base at
    // (±0.5, 1). Custom UVs encode the per-vertex barycentric
    // weights for the soft-edge shader to read.
    let mut tri = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    tri.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0.0, 0.0, 0.0], [-0.5, 1.0, 0.0], [0.5, 1.0, 0.0]],
    );
    tri.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![[1.0_f32, 0.0_f32], [0.0_f32, 0.0_f32], [0.0_f32, 1.0_f32]],
    );
    tri.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        vec![[0.0_f32, 0.0, 1.0]; 3],
    );
    tri.insert_indices(Indices::U32(vec![0, 1, 2]));
    ultimate_meshes.blade = meshes.add(tri);
}

/// Spawn one guest-side mirror of a host's fire-and-forget
/// cinematic visual (`CinematicSpawn`). The guest's already-
/// existing local Update ticks (`tick_beam_trails`,
/// `tick_blast_trails`, `tick_asteroid_ghosts`,
/// `tick_mmrxf_laser_segments`) drive the fade + despawn — we
/// just need to attach the right marker so they fire on the
/// mirror.
///
/// The host's spawn sites use `Mesh2d + SoftBladeMaterial` for the
/// mesh-based trails (BeamTrail, BlastTrail) and bare `Sprite`s
/// for the rest. On the guest we render every flavour as a plain
/// `Sprite` — the soft-edge fade is a minor visual loss vs. the
/// effort of plumbing `Assets<SoftBladeMaterial>` through the
/// netcode plugin, and the wisps fade fast enough that the
/// difference reads as "smudge vs. smudge" rather than a missing
/// effect. The BeamTrail material handle held by the marker
/// component is a dummy on the guest — the local tick system
/// looks it up in `Assets<SoftBladeMaterial>` to fade the alpha,
/// so we need a real handle to satisfy that lookup; we use a
/// shared "guest cinematic placeholder" material added to the
/// asset registry once per spawn.
pub fn spawn_guest_cinematic(
    commands: &mut Commands,
    assets: &AssetServer,
    sp: &crate::netcode::CinematicSpawn,
) {
    use crate::netcode::CinematicKind;
    let color = Color::linear_rgba(sp.color[0], sp.color[1], sp.color[2], sp.color[3]);
    let custom_size = Vec2::new(sp.width.max(1.0), sp.length.max(1.0));
    match sp.kind {
        CinematicKind::BeamTrail => {
            // Render as a triangular smear via a colored sprite.
            // tick_beam_trails reads `material` to fade alpha — we
            // can't construct a SoftBladeMaterial handle without the
            // asset registry mutable borrow, so the guest gets a
            // dedicated `GuestTrailFade` marker that's also handled
            // by tick_beam_trails (via a separate Option<&> branch).
            // Simplest path: spawn with the sprite + a fade-only
            // marker, and rely on `tick_guest_cinematic_fade` (new
            // system) instead. See below.
            commands.spawn((
                GuestCinematicFade {
                    remaining_s: sp.lifetime_s,
                    total_s: sp.lifetime_s,
                    peak_alpha: sp.color[3],
                    base_rgb: [sp.color[0], sp.color[1], sp.color[2]],
                    width_growth: sp.width_growth,
                    drift: Vec2::new(sp.drift_x, sp.drift_y),
                    start_width: sp.width.max(1.0),
                    start_length: sp.length.max(1.0),
                    shape: GuestCinematicShape::BeamTrail,
                },
                Sprite::from_color(color, custom_size),
                Transform {
                    translation: Vec3::new(sp.pos_x, sp.pos_y, 0.30),
                    rotation: Quat::from_rotation_z(sp.angle),
                    scale: Vec3::ONE,
                },
            ));
        }
        CinematicKind::BlastTrail => {
            commands.spawn((
                GuestCinematicFade {
                    remaining_s: sp.lifetime_s,
                    total_s: sp.lifetime_s,
                    peak_alpha: sp.color[3],
                    base_rgb: [sp.color[0], sp.color[1], sp.color[2]],
                    width_growth: 0.0,
                    drift: Vec2::ZERO,
                    start_width: sp.width.max(1.0),
                    start_length: sp.length.max(1.0),
                    shape: GuestCinematicShape::BlastTrail,
                },
                Sprite::from_color(color, custom_size),
                Transform {
                    translation: Vec3::new(sp.pos_x, sp.pos_y, 0.28),
                    rotation: Quat::from_rotation_z(sp.angle),
                    scale: Vec3::ONE,
                },
            ));
        }
        CinematicKind::AsteroidGhost => {
            let sprite = if sp.sprite_path.is_empty() {
                Sprite::from_color(color, custom_size)
            } else {
                Sprite {
                    image: assets.load(sp.sprite_path.clone()),
                    color,
                    custom_size: Some(custom_size),
                    ..default()
                }
            };
            commands.spawn((
                GuestCinematicFade {
                    remaining_s: sp.lifetime_s,
                    total_s: sp.lifetime_s,
                    peak_alpha: sp.color[3],
                    base_rgb: [sp.color[0], sp.color[1], sp.color[2]],
                    width_growth: 0.0,
                    drift: Vec2::ZERO,
                    start_width: sp.width.max(1.0),
                    start_length: sp.length.max(1.0),
                    shape: GuestCinematicShape::AsteroidGhost,
                },
                sprite,
                Transform {
                    translation: Vec3::new(sp.pos_x, sp.pos_y, 0.05),
                    rotation: Quat::from_rotation_z(sp.angle),
                    scale: Vec3::ONE,
                },
            ));
        }
        CinematicKind::MmrxfLaserSegment => {
            commands.spawn((
                GuestCinematicFade {
                    remaining_s: sp.lifetime_s,
                    total_s: sp.lifetime_s,
                    peak_alpha: sp.color[3],
                    base_rgb: [sp.color[0], sp.color[1], sp.color[2]],
                    width_growth: 0.0,
                    drift: Vec2::ZERO,
                    start_width: sp.width.max(1.0),
                    start_length: sp.length.max(1.0),
                    shape: GuestCinematicShape::LaserSegment,
                },
                Sprite::from_color(color, custom_size),
                Transform {
                    translation: Vec3::new(sp.pos_x, sp.pos_y, 0.32),
                    rotation: Quat::from_rotation_z(sp.angle),
                    scale: Vec3::ONE,
                },
            ));
        }
        // Persistent visuals don't arrive via CinematicSpawn; the
        // catch-all is here so the match stays exhaustive should
        // a future enum variant land.
        _ => {
            warn!("ultimate: unexpected CinematicSpawn kind {:?}", sp.kind);
        }
    }
}

/// Guest-side trail shape — drives how the fade tick animates the
/// sprite each frame (BeamTrail wisps puff out + drift, BlastTrails
/// shrink, AsteroidGhosts just fade, LaserSegments just fade).
/// Kept here next to `GuestCinematicFade` so the per-shape behaviour
/// is co-located.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestCinematicShape {
    BeamTrail,
    BlastTrail,
    AsteroidGhost,
    LaserSegment,
}

/// Guest-side fade driver for fire-and-forget cinematic visuals.
/// Mirrors the host's `BeamTrail` / `BlastTrail` / `AsteroidGhost` /
/// `MmrxfLaserSegment` tick behaviour with one combined system, so
/// the netcode plugin doesn't need to drag the full set of
/// per-flavour markers across module boundaries. The system runs on
/// every peer unconditionally — solo never spawns these (they're
/// only created via `spawn_guest_cinematic` from the snapshot
/// drainer, which is itself NetSocket-gated).
#[derive(Component, Debug, Clone)]
pub struct GuestCinematicFade {
    pub remaining_s: f32,
    pub total_s: f32,
    pub peak_alpha: f32,
    pub base_rgb: [f32; 3],
    pub width_growth: f32,
    pub drift: Vec2,
    pub start_width: f32,
    pub start_length: f32,
    pub shape: GuestCinematicShape,
}

/// Drive `GuestCinematicFade`-tagged sprites: ramp alpha down with
/// remaining-life, optionally widen / shrink the sprite based on
/// the shape, and despawn when the timer hits zero. Same fade
/// curves as the host's per-kind tick systems so the visuals
/// match on both screens.
pub fn tick_guest_cinematic_fades(
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut q: Query<(Entity, &mut GuestCinematicFade, &mut Sprite, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (e, mut fade, mut sprite, mut xf) in &mut q {
        fade.remaining_s -= dt;
        if fade.remaining_s <= 0.0 {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.try_despawn();
            }
            continue;
        }
        let frac = (fade.remaining_s / fade.total_s).clamp(0.0, 1.0);
        let age = 1.0 - frac;
        let mut alpha = fade.peak_alpha * frac.powf(0.6);
        match fade.shape {
            GuestCinematicShape::BeamTrail => {
                // Wisp: widens + drifts off the blade, alpha flickers
                // in the dying tail.
                let width = fade.start_width * (1.0 + fade.width_growth * age);
                let length = fade.start_length * (1.0 - 0.30 * age);
                sprite.custom_size = Some(Vec2::new(width, length));
                let drift_factor = (1.0 - age * 0.6).max(0.0);
                let d = fade.drift * dt * drift_factor;
                xf.translation.x += d.x;
                xf.translation.y += d.y;
                if age > 0.75 {
                    let flicker = (age * 60.0).sin() * 0.18;
                    alpha = (alpha + alpha * flicker).max(0.0);
                }
            }
            GuestCinematicShape::BlastTrail => {
                // Streak: thins + slightly elongates as it dies.
                let cur = sprite.custom_size.unwrap_or(Vec2::new(
                    fade.start_width,
                    fade.start_length,
                ));
                sprite.custom_size = Some(Vec2::new(cur.x * 0.985, cur.y * 1.004));
                alpha *= 1.0 - 0.4 * age;
            }
            GuestCinematicShape::AsteroidGhost => {
                xf.scale *= 0.985;
            }
            GuestCinematicShape::LaserSegment => {
                // Plain linear fade — alpha already computed.
            }
        }
        sprite.color = Color::srgba(
            fade.base_rgb[0],
            fade.base_rgb[1],
            fade.base_rgb[2],
            alpha.max(0.0),
        );
    }
}

/// Host-only enqueue: every `Added<BeamTrail>` / `Added<BlastTrail>` /
/// `Added<AsteroidGhost>` / `Added<MmrxfLaserSegment>` since the
/// last frame gets pushed into the cinematic spawn queue, which
/// `send_ship_snapshot` drains into the outgoing snapshot. Same
/// `Added<>` contract as the explosion / zap enqueues — exactly
/// one push per spawn, regardless of which host system spawned it.
pub fn enqueue_cinematic_spawns(
    beam_trails: Query<(&BeamTrail, &Transform), Added<BeamTrail>>,
    blast_trails: Query<(&BlastTrail, &Transform), Added<BlastTrail>>,
    ghosts: Query<(&AsteroidGhost, &Transform, &Sprite), Added<AsteroidGhost>>,
    segments: Query<(&MmrxfLaserSegment, &Transform, &Sprite), Added<MmrxfLaserSegment>>,
    mut queue: ResMut<crate::netcode::VisualEventQueue>,
) {
    use crate::netcode::{CinematicKind, CinematicSpawn};
    for (trail, xf) in &beam_trails {
        let (_, _, angle) = xf.rotation.to_euler(bevy::math::EulerRot::XYZ);
        let lin = trail.base_color.to_linear();
        queue.cinematics.push(CinematicSpawn {
            kind: CinematicKind::BeamTrail,
            pos_x: xf.translation.x,
            pos_y: xf.translation.y,
            angle,
            width: trail.start_width,
            length: trail.start_length,
            color: [lin.red, lin.green, lin.blue, trail.peak_alpha],
            lifetime_s: trail.total_s,
            sprite_path: String::new(),
            drift_x: trail.drift_vel.x,
            drift_y: trail.drift_vel.y,
            width_growth: trail.width_growth,
        });
    }
    for (trail, xf) in &blast_trails {
        let (_, _, angle) = xf.rotation.to_euler(bevy::math::EulerRot::XYZ);
        let lin = trail.base_color.to_linear();
        // Host spawns BlastTrail with mesh-scale-based dimensions;
        // for the guest we read back from Transform.scale set on
        // spawn.
        queue.cinematics.push(CinematicSpawn {
            kind: CinematicKind::BlastTrail,
            pos_x: xf.translation.x,
            pos_y: xf.translation.y,
            angle,
            width: xf.scale.x,
            length: xf.scale.y,
            color: [lin.red, lin.green, lin.blue, trail.peak_alpha],
            lifetime_s: trail.total_s,
            sprite_path: String::new(),
            drift_x: 0.0,
            drift_y: 0.0,
            width_growth: 0.0,
        });
    }
    for (ghost, xf, sprite) in &ghosts {
        let (_, _, angle) = xf.rotation.to_euler(bevy::math::EulerRot::XYZ);
        let lin = ghost.base_color.to_linear();
        let size = sprite.custom_size.unwrap_or(Vec2::splat(40.0));
        let sprite_path = sprite
            .image
            .path()
            .map(|p| p.to_string())
            .unwrap_or_default();
        queue.cinematics.push(CinematicSpawn {
            kind: CinematicKind::AsteroidGhost,
            pos_x: xf.translation.x,
            pos_y: xf.translation.y,
            angle,
            width: size.x,
            length: size.y,
            color: [lin.red, lin.green, lin.blue, lin.alpha],
            lifetime_s: ghost.total_s,
            sprite_path,
            drift_x: 0.0,
            drift_y: 0.0,
            width_growth: 0.0,
        });
    }
    for (seg, xf, sprite) in &segments {
        let (_, _, angle) = xf.rotation.to_euler(bevy::math::EulerRot::XYZ);
        let lin = seg.base_color.to_linear();
        let size = sprite.custom_size.unwrap_or(Vec2::splat(4.0));
        queue.cinematics.push(CinematicSpawn {
            kind: CinematicKind::MmrxfLaserSegment,
            pos_x: xf.translation.x,
            pos_y: xf.translation.y,
            angle,
            width: size.x,
            length: size.y,
            color: [lin.red, lin.green, lin.blue, lin.alpha],
            lifetime_s: seg.total_s,
            sprite_path: String::new(),
            drift_x: 0.0,
            drift_y: 0.0,
            width_growth: 0.0,
        });
    }
}

/// Aggressive Pkunk clone AI with charge/retreat hysteresis.
///
/// State machine:
///   - CHARGING (default): steer toward the nearest enemy, thrust
///     in, whirl through the kill. `dispatch_primary` force-fires
///     the lightning each tick, so the clone shoots non-stop.
///   - RETREATING: triggered when battery drops below
///     `RETREAT_BATT_LOW`. Turn 180° from the enemy, thrust away,
///     and `dispatch_special` force-presses the Pkunk's
///     RefillBattery special. Held until battery climbs back to
///     `RESUME_BATT_HIGH`, then back to CHARGING.
///
/// Hysteresis prevents thrash near the threshold. The two
/// thresholds also give the clone enough battery in reserve to
/// actually USE the special (special_drain costs 2 — if we let
/// battery hit zero we'd lock ourselves out of recharging).
///
/// Runs `.after(apply_player_input)` so its overrides win over
/// the leader's input on the shared slot.
pub fn tick_pkunk_aggressive_clones(
    state: Res<crate::ultimate::UltimateState>,
    enemies: Query<(Entity, &crate::ship::Ship, &Position), With<crate::ship::Ship>>,
    mut clones: Query<
        (
            Entity,
            &crate::ship::Ship,
            &mut PkunkClone,
            &Position,
            &Rotation,
            &crate::ship::Battery,
            &crate::ship::ShipPhysicsDerived,
            &mut crate::ship::ThrustForce,
            &mut AngularVelocity,
        ),
        With<crate::ship::Ship>,
    >,
) {
    if state.variant != UltimateVariant::Pkunk
        || state.phase != UltimatePhase::PkunkFormation
    {
        return;
    }

    use std::f32::consts::{FRAC_PI_2, PI, TAU};

    for (clone_e, clone_ship, mut clone, pos, rot, _batt, derived, mut thrust, mut ang_vel)
        in &mut clones
    {
        // Pin the legacy `retreating` flag to false — the clones
        // never need to retreat now that `dispatch_special` is
        // always holding the RefillBattery special on them
        // every cooldown. The field is kept on PkunkClone so
        // the aura-pulse visual code (which reads it) keeps
        // compiling; no other behaviour depends on it.
        clone.retreating = false;

        // Pick the nearest non-friendly ship across the wrap (ties go to
        // the lower slot / ship key, never query order). `target_pos` is
        // its image nearest this clone.
        let best = enemies
            .iter()
            .filter(|(e, s, _)| *e != clone_e && s.player_slot != clone_ship.player_slot)
            .map(|(_, s, p)| {
                let d = crate::physics::min_image(p.0 - pos.0);
                (d.length_squared(), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), pos.0 + d)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        let Some((.., target_pos)) = best else { continue };

        // Steer toward the target. Pure pursuit — no whirl
        // overlay (the previous death-spiral was throwing the
        // clones off course; the user wants them charging in
        // and hitting, not pinwheeling).
        let cur_heading = rot.sin.atan2(rot.cos);
        let to_target = target_pos - pos.0;
        let bearing = to_target.y.atan2(to_target.x) - FRAC_PI_2;
        let mut steer_err = bearing - cur_heading;
        while steer_err > PI {
            steer_err -= TAU;
        }
        while steer_err < -PI {
            steer_err += TAU;
        }
        // Snap rotation toward target — classic angular control.
        ang_vel.0 = if steer_err.abs() < 1e-3 {
            0.0
        } else {
            steer_err.signum() * derived.target_omega
        };
        // Thrust forward only once roughly on-bearing so the
        // clone commits to the chase instead of cruising
        // sideways. Same heuristic as `tick_ai_pilots`.
        thrust.0 = if steer_err.abs() < FRAC_PI_2 * 0.85 {
            Vec2::new(0.0, derived.thrust_force)
        } else {
            Vec2::ZERO
        };
    }
}

// ----------------------------------------------------------------
// Mmrnmhrm — transform ultimate
// ----------------------------------------------------------------

// The hammerhead mega ship (art and numbers from the artgen session,
// `assets/ships_hd/mmrxf/mega/README.md`): 15 pieces fly in, tumbling,
// and slam onto the Mmrnmhrm. In the sim each piece has HP and can be
// shot off; the guns on it go with it.

use crate::mmrxf_mega::{to_world, MegaGun, PIECES};

/// Index of the piece called `name` in `PIECES`.
fn mega_index(name: &str) -> usize {
    PIECES.iter().position(|p| p.name == name).unwrap_or(0)
}

/// Is piece `i` still on the ship?
fn mega_alive(state: &UltimateState, i: usize) -> bool {
    state.mmrxf_piece_hp.get(i).is_some_and(|hp| *hp > 0)
}

/// Pieces, top layer first (shots hit the outermost piece).
fn mega_hit_order() -> Vec<usize> {
    let mut v: Vec<usize> = (0..PIECES.len()).collect();
    v.sort_by_key(|&i| std::cmp::Reverse(PIECES[i].layer));
    v
}

/// Enemy shots that reach an attached piece hit it instead of the hull:
/// the piece takes the damage and the shot is spent. A piece at 0 HP is
/// shot off (its guns stop firing).
pub fn tick_mmrxf_piece_hits(
    tick: Res<SimTick>,
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(&Position, &Rotation), With<crate::ship::Ship>>,
    shots: Query<(Entity, &crate::ship::Projectile, &Position), Without<crate::ship::Ship>>,
) {
    if state.variant != UltimateVariant::Mmrnmhrm || state.phase != UltimatePhase::MmrxfUnleashing {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((pos, rot)) = ships.get(p1) else { return };
    let mut list: Vec<(Entity, i32, Vec2)> = shots
        .iter()
        .filter(|(_, p, _)| p.owner != p1)
        .map(|(e, p, at)| (e, p.damage, at.0))
        .collect();
    if list.is_empty() {
        return;
    }
    // Query order differs between peers; position order doesn't.
    list.sort_by(|a, b| a.2.x.total_cmp(&b.2.x).then(a.2.y.total_cmp(&b.2.y)));
    let order = mega_hit_order();
    for (e, dmg, at) in list {
        for &i in &order {
            if !mega_alive(&state, i) {
                continue;
            }
            let piece = &PIECES[i];
            let w = to_world(pos.0, rot.cos, rot.sin, piece.attach);
            if crate::physics::min_image(at - w).length() > piece.hit_radius {
                continue;
            }
            let d = dmg.clamp(1, 100) as i8;
            state.mmrxf_piece_hp[i] = state.mmrxf_piece_hp[i].saturating_sub(d);
            if state.mmrxf_piece_hp[i] <= 0 {
                state.mmrxf_piece_lost[i] = tick.0.max(1);
            }
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.sim_despawn();
            }
            let r = (5.0 + 4.0 * dmg.max(0) as f32).clamp(7.0, 44.0);
            crate::ship::spawn_asteroid_explosion(&mut commands, &assets, at, r);
            break;
        }
    }
}

/// One of the mega ship's guns: the sprite its shells use (reused from
/// the SC2 roster, frame 01 = pointing north), size, speed and dressing.
struct MegaShell {
    image: &'static str,
    size: f32,
    speed: f32,
    life: f32,
    damage: i32,
    fx: crate::fxlab::ShotFx,
}

/// Bow and hammerhead guns: rapid fusion-flame tracers.
const TRACER: MegaShell = MegaShell {
    image: "ships/kzedr/sprites/shot_a01.png",
    size: 12.0,
    speed: 130.0 * crate::ship::SC2_VEL_SCALE,
    life: 0.8,
    damage: 1,
    fx: crate::fxlab::ShotFx { color: Vec3::new(1.0, 0.7, 0.25), flash: 9.0, tracer: 7.0, smoke: false },
};
/// Broadside batteries: red cannon shells.
const BROADSIDE: MegaShell = MegaShell {
    image: "ships/druma/sprites/shot_a01.png",
    size: 13.0,
    speed: 105.0 * crate::ship::SC2_VEL_SCALE,
    life: 0.9,
    damage: 1,
    fx: crate::fxlab::ShotFx { color: Vec3::new(1.0, 0.45, 0.2), flash: 12.0, tracer: 0.0, smoke: false },
};
/// Main turret: heavy shells.
const MAIN_SHELL: MegaShell = MegaShell {
    image: "ships/kzedr/sprites/shot_c01.png",
    size: 20.0,
    speed: 115.0 * crate::ship::SC2_VEL_SCALE,
    life: 1.0,
    damage: 2,
    fx: crate::fxlab::ShotFx { color: Vec3::new(1.0, 0.35, 0.2), flash: 18.0, tracer: 9.0, smoke: false },
};
/// Missile cells: homing mini-nukes with smoke trails.
const VLS_MISSILE: MegaShell = MegaShell {
    image: "ships/earcr/sprites/shot_a01.png",
    size: 15.0,
    speed: 75.0 * crate::ship::SC2_VEL_SCALE,
    life: 2.4,
    damage: 2,
    fx: crate::fxlab::ShotFx { color: Vec3::new(1.0, 0.8, 0.5), flash: 8.0, tracer: 0.0, smoke: true },
};

/// Gun cooldowns (s): bow + hammerhead guns, broadsides, main turret.
const MEGA_GUN_INTERVAL_S: [f32; 3] = [0.12, 0.4, 0.16];

fn spawn_mega_shell(commands: &mut Commands, assets: &AssetServer, owner: Entity, shell: &MegaShell, at: Vec2, dir: Vec2, base_vel: Vec2, homing: bool) -> Entity {
    let angle = dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2;
    let mut ec = commands.spawn((
        (
            crate::ship::Projectile { owner, damage: shell.damage, lifetime: shell.life },
            shell.fx,
            Sprite { image: assets.load(shell.image), custom_size: Some(Vec2::splat(shell.size)), ..default() },
            Transform::from_translation(at.extend(0.5)).with_rotation(Quat::from_rotation_z(angle)),
        ),
        (
            RigidBody::Dynamic,
            Collider::circle(shell.size * 0.3),
            Sensor,
            Mass(0.3),
            Position(at),
            Rotation::radians(angle),
            LinearVelocity(base_vel + dir * shell.speed),
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ),
    ));
    if homing {
        ec.insert(crate::ship::Homing { target: None, turn_rate: crate::ship::sc2_turning(0.6) });
    }
    ec.id()
}

/// FIRE during the unleash: every gun still attached fires.
/// - Bow and hammerhead guns: fusion tracers, walking across their three
///   barrels.
/// - Broadside batteries: four-gun ripples straight out each side.
/// - Main turret: heavy shells at the nearest enemy, one barrel at a time.
/// - Rear turret: the twin laser (`tick_mmrxf_tangled_laser`).
/// Missile cells are on SPECIAL (`tick_mmrxf_split_launcher`).
#[allow(clippy::too_many_arguments)]
pub fn tick_mmrxf_mega_guns(
    time: Res<Time>,
    mut state: ResMut<UltimateState>,
    slot_inputs: Res<crate::input::SlotInputs>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(&crate::ship::Ship, &Position, &Rotation, &LinearVelocity)>,
    targets: Query<(Entity, &crate::ship::Ship, &Position), Without<crate::ship::Invisible>>,
) {
    if state.variant != UltimateVariant::Mmrnmhrm || state.phase != UltimatePhase::MmrxfUnleashing {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((ship, pos, rot, vel)) = ships.get(p1) else { return };
    let dt = time.delta_secs();
    for cd in state.mmrxf_gun_cd_s.iter_mut() {
        *cd = (*cd - dt).max(0.0);
    }
    if !slot_inputs.pressed(ship.player_slot, crate::input::INPUT_FIRE) {
        return;
    }
    let fwd = Vec2::new(-rot.sin, rot.cos);
    let right = Vec2::new(rot.cos, rot.sin);
    let at = |local: [f32; 2]| to_world(pos.0, rot.cos, rot.sin, local);
    if state.mmrxf_gun_cd_s[0] <= 0.0 {
        state.mmrxf_gun_cd_s[0] = MEGA_GUN_INTERVAL_S[0];
        state.mmrxf_volley = state.mmrxf_volley.wrapping_add(1);
        let bx = [-7.0, 0.0, 7.0][(state.mmrxf_volley % 3) as usize];
        for (i, piece) in PIECES.iter().enumerate() {
            if matches!(piece.gun, Some(MegaGun::Bow | MegaGun::Forward)) && mega_alive(&state, i) {
                let m = at([piece.attach[0] + bx, piece.attach[1] + 18.0]);
                spawn_mega_shell(&mut commands, &assets, p1, &TRACER, m, fwd, vel.0, false);
            }
        }
    }
    if state.mmrxf_gun_cd_s[1] <= 0.0 {
        state.mmrxf_gun_cd_s[1] = MEGA_GUN_INTERVAL_S[1];
        for (i, piece) in PIECES.iter().enumerate() {
            if piece.gun == Some(MegaGun::Broadside) && mega_alive(&state, i) {
                let side = piece.attach[0].signum();
                for k in [-10.5, -3.5, 3.5, 10.5] {
                    let m = at([piece.attach[0] + side * 14.0, piece.attach[1] + k]);
                    spawn_mega_shell(&mut commands, &assets, p1, &BROADSIDE, m, right * side, vel.0, false);
                }
            }
        }
    }
    let main = mega_index("turret_f");
    if state.mmrxf_gun_cd_s[2] <= 0.0 && mega_alive(&state, main) {
        state.mmrxf_gun_cd_s[2] = MEGA_GUN_INTERVAL_S[2];
        let m = at(PIECES[main].attach);
        // Nearest enemy (wrap-aware; ties by slot, then ship key).
        let aim = targets
            .iter()
            .filter(|(e, s, _)| *e != p1 && s.player_slot != ship.player_slot)
            .map(|(_, s, p)| {
                let d = crate::physics::min_image(p.0 - m);
                (d.length_squared(), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), d)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
            .map(|t| t.3.normalize_or(fwd))
            .unwrap_or(fwd);
        // Three barrels side by side, fired in turn.
        let barrel = (state.mmrxf_volley % 3) as f32 - 1.0;
        let side = Vec2::new(-aim.y, aim.x);
        spawn_mega_shell(&mut commands, &assets, p1, &MAIN_SHELL, m + aim * 20.0 + side * barrel * 6.0, aim, vel.0, false);
    }
}

/// The mega ship's art: landed frames, fly-in tumbles and the impact
/// flash, loaded as soon as a Mmrnmhrm is in the match (so the first
/// assembly doesn't show blanks).
#[derive(Resource, Default)]
pub struct MegaArt {
    loaded: bool,
    rot: Vec<Vec<Handle<Image>>>,
    fly: Vec<Vec<Handle<Image>>>,
    flash: Vec<Handle<Image>>,
}

fn preload_mega_art(mut art: ResMut<MegaArt>, assets: Res<AssetServer>, ships: Query<&ShipClass, Added<ShipClass>>) {
    if art.loaded || !ships.iter().any(|c| *c == ShipClass::Mmrxf) {
        return;
    }
    let dir = "ships_hd/mmrxf/mega";
    art.rot = PIECES
        .iter()
        .map(|p| (0..64).map(|i| assets.load(format!("{dir}/{}/r{i:02}.png", p.name))).collect())
        .collect();
    art.fly = PIECES
        .iter()
        .map(|p| (0..p.fly.len()).map(|i| assets.load(format!("{dir}/{}/fly/f{i:02}.png", p.name))).collect())
        .collect();
    art.flash = (0..6).map(|i| assets.load(format!("{dir}/flash/f{i}.png"))).collect();
    art.loaded = true;
}

/// A piece flying off: shot off, or the whole ship bursting apart when
/// the unleash ends.
struct Fling {
    pos: Vec2,
    vel: Vec2,
    angle: f32,
    spin: f32,
    age: f32,
}

/// Render-side state of the mega ship (sprites per piece, flashes,
/// debris). Never read by the sim.
#[derive(Resource, Default)]
pub struct MegaView {
    key: Option<(Entity, u64)>,
    sprites: Vec<Entity>,
    flashed: Vec<bool>,
    flings: Vec<Option<Fling>>,
    /// Last drawn pose of each piece (for flinging it from there).
    last: Vec<(Vec2, f32)>,
    flashes: Vec<(Entity, f32)>,
    /// Pieces still flying off after the mega ship is gone.
    debris: Vec<(Entity, Fling)>,
}

const MEGA_FLING_S: f32 = 1.0;

fn fling_from(pose: (Vec2, f32), ship_at: Vec2, seed: usize) -> Fling {
    let out = (pose.0 - ship_at).normalize_or(Vec2::Y);
    let h = crate::rng::mix64(seed as u64 * 7919 + 13);
    let u = |k: u32| ((h >> k) & 0xffff) as f32 / 65535.0;
    Fling {
        pos: pose.0,
        vel: Vec2::from_angle((u(0) - 0.5) * 0.8).rotate(out) * (160.0 + 120.0 * u(16)),
        angle: pose.1,
        spin: (u(32) - 0.5) * 9.0,
        age: 0.0,
    }
}

/// Draw the mega ship (render only): each piece tumbles in along its
/// fly-in path, slams on with a flash, then rides the ship on its
/// rotation frames (like a hull) with the impact recoil; pieces the sim
/// has shot off fly away and fade.
#[allow(clippy::too_many_arguments)]
fn draw_mmrxf_mega(
    mut commands: Commands,
    time: Res<Time<Real>>,
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    art: Res<MegaArt>,
    mut view: ResMut<MegaView>,
    ships: Query<(&Position, &Rotation), With<crate::ship::Ship>>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<MegaPieceSprite>)>,
    mut sprites: Query<(&mut Sprite, &mut Transform, &mut Visibility), With<MegaPieceSprite>>,
) {
    let dt = time.delta_secs().min(0.05);
    let view = &mut *view;
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let active = state.variant == UltimateVariant::Mmrnmhrm
        && matches!(state.phase, UltimatePhase::MmrxfTransform | UltimatePhase::MmrxfUnleashing);
    let key = if active { state.key() } else { None };
    if view.key != key {
        // Ended (or a rollback rewrote it): what's still on the ship
        // bursts outward as debris.
        let ship_at = view.last.iter().fold(Vec2::ZERO, |a, p| a + p.0) / view.last.len().max(1) as f32;
        for (i, e) in std::mem::take(&mut view.sprites).into_iter().enumerate() {
            let attached = view.flings.get(i).is_some_and(|f| f.is_none());
            let visible = sprites.get(e).is_ok_and(|s| *s.2 != Visibility::Hidden);
            match (attached && visible, view.last.get(i)) {
                (true, Some(&pose)) => view.debris.push((e, fling_from(pose, ship_at, i))),
                _ => commands.entity(e).try_despawn(),
            }
        }
        view.flings.clear();
        view.flashed.clear();
        view.last.clear();
        view.key = key;
        if key.is_some() {
            for _ in PIECES {
                let e = commands.spawn((MegaPieceSprite, Sprite::default(), Transform::default(), Visibility::Hidden)).id();
                view.sprites.push(e);
                view.flings.push(None);
                view.flashed.push(false);
                view.last.push((Vec2::ZERO, 0.0));
            }
        }
    }
    // Debris from earlier ends.
    view.debris.retain_mut(|(e, f)| {
        f.age += dt;
        f.pos += f.vel * dt;
        f.angle += f.spin * dt;
        let Ok((mut sp, mut tf, _)) = sprites.get_mut(*e) else { return false };
        if f.age > MEGA_FLING_S {
            commands.entity(*e).try_despawn();
            return false;
        }
        tf.translation.x = f.pos.x;
        tf.translation.y = f.pos.y;
        tf.rotation = Quat::from_rotation_z(f.angle);
        sp.color = Color::srgba(1.0, 1.0, 1.0, 1.0 - f.age / MEGA_FLING_S);
        true
    });
    // Impact flashes (100 ms, six frames).
    view.flashes.retain_mut(|(e, age)| {
        *age += dt;
        let Ok((mut sp, ..)) = sprites.get_mut(*e) else { return false };
        let k = (*age / 0.1 * 6.0) as usize;
        if k >= 6 || art.flash.len() < 6 {
            commands.entity(*e).try_despawn();
            return false;
        }
        sp.image = art.flash[k].clone();
        true
    });
    let Some((p1, _)) = key else { return };
    let Ok((pos, rot)) = ships.get(p1) else { return };
    if !art.loaded {
        return;
    }
    let ship_at = render_pos(pos.0, focus);
    // Seconds since the assembly began.
    let t = match state.phase {
        UltimatePhase::MmrxfTransform => state.phase_ticks as f32 * DT + clock.since,
        _ => MMRXF_TRANSFORM_S + state.phase_ticks as f32 * DT + clock.since,
    };
    // Impact recoil: ship-local offset plus a little yaw (visual only).
    let k = (t * 60.0) as usize;
    let [rdx, rdy, ryaw] = crate::mmrxf_mega::RECOIL.get(k).copied().unwrap_or([0.0; 3]);
    let heading = rot.sin.atan2(rot.cos) - ryaw.to_radians();
    let (hs, hc) = heading.sin_cos();
    let step = std::f32::consts::TAU / 64.0;
    for (i, piece) in PIECES.iter().enumerate() {
        let e = view.sprites[i];
        let Ok((mut sp, mut tf, mut vis)) = sprites.get_mut(e) else { continue };
        // Shot off: fly away from where it was and fade.
        let lost = state.mmrxf_piece_lost.get(i).is_some_and(|t| *t != 0);
        if lost && view.flings[i].is_none() {
            view.flings[i] = Some(fling_from(view.last[i], ship_at, i));
        }
        if let Some(f) = view.flings[i].as_mut() {
            f.age += dt;
            f.pos += f.vel * dt;
            f.angle += f.spin * dt;
            let fade = 1.0 - f.age / MEGA_FLING_S;
            if fade <= 0.0 {
                *vis = Visibility::Hidden;
                continue;
            }
            tf.translation.x = f.pos.x;
            tf.translation.y = f.pos.y;
            tf.rotation = Quat::from_rotation_z(f.angle);
            sp.color = Color::srgba(1.0, 1.0, 1.0, fade);
            continue;
        }
        if t < piece.t_start {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Inherited;
        sp.color = Color::WHITE;
        if t < piece.t_impact {
            // Tumbling in: frame and path at 60 Hz from t_start.
            let f = (((t - piece.t_start) * 60.0) as usize).min(piece.fly.len() - 1);
            let [x, y, z] = piece.fly[f];
            let at = to_world(ship_at, hc, hs, [x + rdx, y + rdy]);
            sp.image = art.fly[i][f.min(art.fly[i].len() - 1)].clone();
            sp.custom_size = Some(Vec2::splat(piece.fly_px / crate::hdart::HD_SCALE * (1.0 + z / 500.0)));
            tf.translation = at.extend(0.62 + piece.layer as f32 * 0.002);
            tf.rotation = Quat::from_rotation_z(heading);
            view.last[i] = (at, heading);
            continue;
        }
        if !view.flashed[i] && art.flash.len() == 6 {
            view.flashed[i] = true;
            let fa = to_world(ship_at, hc, hs, piece.flash_at);
            let fe = commands
                .spawn((
                    MegaPieceSprite,
                    Sprite { image: art.flash[0].clone(), custom_size: Some(Vec2::splat(56.0)), ..default() },
                    Transform::from_translation(fa.extend(0.7)),
                ))
                .id();
            view.flashes.push((fe, 0.0));
        }
        // Landed: rotation frame by heading (like a hull), residual turn
        // on the transform.
        let raw = ((-heading) / std::f32::consts::TAU * 64.0).rem_euclid(64.0);
        let idx = (raw.round() as usize) % 64;
        let residual = heading + idx as f32 * step;
        let at = to_world(ship_at, hc, hs, [piece.attach[0] + rdx, piece.attach[1] + rdy]);
        sp.image = art.rot[i][idx].clone();
        sp.custom_size = Some(Vec2::splat(piece.rot_px / crate::hdart::HD_SCALE));
        tf.translation = at.extend(0.46 + piece.layer as f32 * 0.002);
        tf.rotation = Quat::from_rotation_z(residual);
        view.last[i] = (at, heading);
    }
}

/// A mega-ship piece, flash or debris sprite (render only).
#[derive(Component)]
pub struct MegaPieceSprite;

/// Lightning bolts the sim fired this tick, for `draw_mmrxf_bolts` to
/// draw: (firer, sim tick, start, end). The bolts' jagged shape is pure
/// decoration, so it's drawn on the render side with a local RNG.
#[derive(Resource, Default)]
pub struct MmrxfBolts(pub Vec<(Entity, u64, Vec2, Vec2)>);

/// While MmrxfUnleashing is active and the player holds FIRE, zap
/// the nearest enemy in range every MMRXF_LASER_FIRE_INTERVAL_S
/// (sim). With nobody in range the bolts still fire, along the
/// ship's forward direction.
#[allow(clippy::too_many_arguments)]
pub fn tick_mmrxf_tangled_laser(
    time: Res<Time>,
    tick: Res<SimTick>,
    mut state: ResMut<UltimateState>,
    slot_inputs: Res<crate::input::SlotInputs>,
    ships: Query<(Entity, &crate::ship::Ship, &Position, &Rotation)>,
    target_ships: Query<(Entity, &crate::ship::Ship, &Position), Without<crate::ship::Invisible>>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
    mut bolts: ResMut<MmrxfBolts>,
) {
    if state.variant != UltimateVariant::Mmrnmhrm || state.phase != UltimatePhase::MmrxfUnleashing {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, firer_ship, firer_pos, firer_rot)) = ships.get(p1) else { return };
    let fire_held = slot_inputs.pressed(firer_ship.player_slot, crate::input::INPUT_FIRE);
    let dt = time.delta_secs();
    state.mmrxf_laser_cooldown_s = (state.mmrxf_laser_cooldown_s - dt).max(0.0);
    // The twin laser rides the rear turret: shot off, it's gone.
    let turret = mega_index("turret_a");
    if !fire_held || state.mmrxf_laser_cooldown_s > 0.0 || !mega_alive(&state, turret) {
        return;
    }
    let muzzle = to_world(firer_pos.0, firer_rot.cos, firer_rot.sin, PIECES[turret].attach);
    state.mmrxf_laser_cooldown_s = MMRXF_LASER_FIRE_INTERVAL_S;

    // Nearest non-friendly visible ship within range (wrap-aware; ties
    // go to the lower slot / ship key, never query order).
    let firer_slot = firer_ship.player_slot;
    let best = target_ships
        .iter()
        .filter(|(e, s, _)| *e != p1 && s.player_slot != firer_slot)
        .filter_map(|(e, s, p)| {
            let d = crate::physics::min_image(p.0 - muzzle);
            let d2 = d.length_squared();
            (d2 <= MMRXF_LASER_RANGE * MMRXF_LASER_RANGE)
                .then(|| (d2, s.player_slot, crate::rng::ship_key(s.player_slot, p.0), e, d))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));

    if let Some((_, _, _, target_e, _)) = best {
        let factor = shields.get(target_e).map(|s| s.damage_factor).unwrap_or(1.0);
        let dmg = ((MMRXF_LASER_DAMAGE as f32 * factor).round() as i32).max(0);
        if dmg > 0 {
            if let Ok(mut crew) = crews.get_mut(target_e) {
                crew.current = (crew.current - dmg).max(0);
            }
        }
    }
    let start = muzzle;
    let end = match best {
        Some((.., d)) => start + d,
        None => start + Vec2::new(-firer_rot.sin, firer_rot.cos) * MMRXF_LASER_RANGE,
    };
    bolts.0.push((p1, tick.0, start, end));
    // Never let an unrendered backlog grow (headless runs).
    if bolts.0.len() > 64 {
        bolts.0.drain(..32);
    }
}

/// Draw the mega ship's rear twin laser (render only): two parallel
/// beams, a soft glow under a hot core, from the turret to the target.
/// Deduped by (firer, tick) so a rollback that re-fires a tick doesn't
/// draw it twice.
fn draw_mmrxf_bolts(
    mut bolts: ResMut<MmrxfBolts>,
    mut drawn: Local<std::collections::VecDeque<(Entity, u64)>>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
    mut commands: Commands,
) {
    if bolts.0.is_empty() {
        return;
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    for (e, t, start_w, end_w) in bolts.0.drain(..) {
        if drawn.contains(&(e, t)) {
            continue;
        }
        drawn.push_back((e, t));
        while drawn.len() > 256 {
            drawn.pop_front();
        }
        let start = render_pos(start_w, focus);
        let end = start + (end_w - start_w);
        let dir = (end - start).normalize_or(Vec2::Y);
        let side = Vec2::new(-dir.y, dir.x);
        for k in [-4.0, 4.0] {
            let (a, b) = (start + side * k + dir * 6.0, end + side * k * 0.4);
            spawn_lightning_segment(&mut commands, a, b, Color::srgba(1.0, 0.15, 0.3, 0.35), 8.0, 0.09);
            spawn_lightning_segment(&mut commands, a, b, Color::srgba(1.0, 0.55, 0.65, 0.9), 3.0, 0.09);
            spawn_lightning_segment(&mut commands, a, b, Color::srgba(1.0, 0.95, 0.95, 1.0), 1.2, 0.07);
        }
    }
}

/// Spawn one short bright line segment that fades alpha → 0 over
/// `lifetime_s` via `tick_mmrxf_laser_segments`.
fn spawn_lightning_segment(commands: &mut Commands, from: Vec2, to: Vec2, color: Color, width: f32, lifetime_s: f32) {
    let mid = (from + to) * 0.5;
    let seg = to - from;
    let seg_len = seg.length().max(1.0);
    let angle = seg.y.atan2(seg.x) - std::f32::consts::FRAC_PI_2;
    commands.spawn((
        MmrxfLaserSegment {
            remaining_s: lifetime_s,
            total_s: lifetime_s,
            base_color: color,
        },
        Sprite::from_color(color, Vec2::new(width, seg_len)),
        Transform {
            translation: mid.extend(0.32),
            rotation: Quat::from_rotation_z(angle),
            scale: Vec3::ONE,
        },
    ));
}

/// Fade laser-segment alpha out over their short lifetime.
fn tick_mmrxf_laser_segments(
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut q: Query<(Entity, &mut MmrxfLaserSegment, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (e, mut seg, mut sprite) in &mut q {
        seg.remaining_s -= dt;
        if seg.remaining_s <= 0.0 {
            commands.entity(e).try_despawn();
            continue;
        }
        let frac = (seg.remaining_s / seg.total_s).clamp(0.0, 1.0);
        let lin = seg.base_color.to_linear();
        sprite.color = Color::srgba(lin.red, lin.green, lin.blue, lin.alpha * frac);
    }
}

/// While MmrxfUnleashing is active and the player taps SPECIAL,
/// spawn one Owa-style guided missile (Homing) that after
/// `MMRXF_MISSILE_SPLIT_AT_S` despawns + spawns 5 smaller homing
/// children radially outward — each child is also Homing toward
/// the nearest enemy, so the cluster scatters then re-aims.
pub fn tick_mmrxf_split_launcher(
    time: Res<Time>,
    mut state: ResMut<UltimateState>,
    slot_inputs: Res<crate::input::SlotInputs>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<(&crate::ship::Ship, &Position, &Rotation, &LinearVelocity), With<crate::ship::Ship>>,
) {
    if state.variant != UltimateVariant::Mmrnmhrm
        || state.phase != UltimatePhase::MmrxfUnleashing
    {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((firer_ship, firer_pos, firer_rot, firer_vel)) = ships.get(p1) else { return };
    let special_held =
        slot_inputs.pressed(firer_ship.player_slot, crate::input::INPUT_SPECIAL);
    let dt = time.delta_secs();
    state.mmrxf_missile_cooldown_s = (state.mmrxf_missile_cooldown_s - dt).max(0.0);
    if !special_held || state.mmrxf_missile_cooldown_s > 0.0 {
        return;
    }
    // Missiles leave from the wing missile cells, alternating; with
    // both cells shot off there are none.
    let cells: Vec<usize> = PIECES
        .iter()
        .enumerate()
        .filter(|(i, p)| p.gun == Some(MegaGun::Missiles) && mega_alive(&state, *i))
        .map(|(i, _)| i)
        .collect();
    if cells.is_empty() {
        return;
    }
    state.mmrxf_missile_cooldown_s = MMRXF_MISSILE_COOLDOWN_S;
    let cell = cells[(state.mmrxf_volley as usize / 2) % cells.len()];
    state.mmrxf_volley = state.mmrxf_volley.wrapping_add(2);

    // A salvo of four from the cell block: the missiles pop out of their
    // vertical tubes sideways, away from the hull, then the homing
    // swings them round onto the nearest enemy.
    let forward = Vec2::new(-firer_rot.sin, firer_rot.cos);
    let right = Vec2::new(firer_rot.cos, firer_rot.sin);
    let piece = &PIECES[cell];
    let side = piece.attach[0].signum();
    for (k, (cx, cy)) in [(-3.0, 6.0), (3.0, 2.0), (-3.0, -2.0), (3.0, -6.0)].into_iter().enumerate() {
        let tube = to_world(firer_pos.0, firer_rot.cos, firer_rot.sin, [piece.attach[0] + cx, piece.attach[1] + cy]);
        let dir = (right * side * 0.9 + forward * (0.45 - 0.15 * k as f32)).normalize();
        spawn_mega_shell(&mut commands, &assets, p1, &VLS_MISSILE, tube, dir, firer_vel.0, true);
    }
}

/// Each FixedUpdate, tick every MmrxfSplitMissile; when its
/// `timer_s` exceeds `split_at_s`, despawn the parent and spawn
/// `child_count` smaller Homing projectiles radially around the
/// parent's last known position.
pub fn tick_mmrxf_split_missiles(
    time: Res<Time>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    rand: crate::rng::SimRand,
    mut parents: Query<(
        Entity,
        &mut MmrxfSplitMissile,
        &Position,
        &LinearVelocity,
    )>,
) {
    let dt = time.delta_secs();
    // Draws are keyed per missile (see `SimRand`), so iteration order
    // doesn't matter.
    for (e, mut split, pos, vel) in &mut parents {
        let mut rng = rand.keyed(crate::rng::salt("mmrxf_split"), crate::rng::pos_key(pos.0));
        split.timer_s += dt;
        if split.timer_s < split.split_at_s {
            continue;
        }
        // SPLIT. Spawn child_count smaller homing projectiles
        // outward from the parent.
        let world = pos.0;
        let base_vel = vel.0;
        let base_speed = base_vel.length().max(50.0 * crate::ship::SC2_VEL_SCALE);
        let owner = split.owner;
        let count = split.child_count;
        for i in 0..count {
            let theta = (i as f32) * std::f32::consts::TAU / count as f32;
            let dir = Vec2::new(theta.cos(), theta.sin());
            // Determinism-critical: child speed drives where
            // they end up under homing curves.
            let speed_jitter = 0.7 + rng.f32() * 0.5;
            let child_vel = dir * base_speed * speed_jitter;
            let init_angle = dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2;
            commands.spawn((
                crate::ship::Projectile {
                    owner,
                    damage: 3,
                    lifetime: 2.5,
                },
                crate::ship::Homing {
                    target: None,
                    turn_rate: crate::ship::sc2_turning(2.0),
                },
                Sprite {
                    image: assets.load("ships/mmrxf/sprites/shot_a01.png"),
                    color: Color::srgb(0.7, 0.85, 1.0),
                    custom_size: Some(Vec2::splat(9.0)),
                    ..default()
                },
                Transform::from_translation((world + dir * 14.0).extend(0.5)),
                RigidBody::Dynamic,
                Collider::circle(4.5),
                Sensor,
                Mass(0.5),
                Position(world + dir * 14.0),
                Rotation::radians(init_angle),
                LinearVelocity(child_vel),
                AngularVelocity::ZERO,
                LinearDamping(0.0),
                AngularDamping(0.0),
                CollisionEventsEnabled,
            ));
        }
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.sim_despawn();
        }
    }
}


// The Druuge combo (Catherine wheel) lives in `druuge`.

// ----------------------------------------------------------------
// Kohr-Ah — Sanctified Slaughter
// ----------------------------------------------------------------

// The Kohr-Ah combo (blade sweep + launch) lives in `hypers`.

// ----------------------------------------------------------------
// Mycon — Plasma Hurricane
// ----------------------------------------------------------------

/// MyconGathering (sim, `UltimateSim` — the gather is frozen): on the
/// first tick spawn MYCON_ORB_COUNT orbs around the ship at a wide
/// radius, then spiral them in to MYCON_ORBIT_R. On the move to
/// MyconHurricane the orbs become homing projectiles
/// (`tick_mycon_release`).
fn tick_mycon_gather(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    ships: Query<&Position, With<crate::ship::Ship>>,
    mut orbs: Query<(&mut MyconOrbit, &mut Transform), Without<crate::ship::Ship>>,
) {
    if state.variant != UltimateVariant::Mycon || state.phase != UltimatePhase::MyconGathering {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok(pos) = ships.get(p1) else { return };
    let world = pos.0;
    let start_r = MYCON_ORBIT_R * 2.4;

    // First tick of the gather: spawn the orbs.
    if state.phase_ticks == 0 {
        for i in 0..MYCON_ORB_COUNT {
            let theta = (i as f32) * std::f32::consts::TAU / MYCON_ORB_COUNT as f32;
            let p = world + Vec2::new(theta.cos(), theta.sin()) * start_r;
            let id = commands
                .spawn((
                    MyconOrbit {
                        owner: p1,
                        theta,
                        // Counter-clockwise sweep at a brisk rate.
                        omega: 3.0,
                        pos: p,
                    },
                    Sprite {
                        image: assets.load("ships/mycpo/sprites/shot_a01.png"),
                        color: Color::srgba(0.85, 0.45, 1.0, 1.0),
                        custom_size: Some(Vec2::splat(28.0)),
                        ..default()
                    },
                    Transform::from_translation(p.extend(0.4)),
                ))
                .id();
            state.mycon_orbs.push(id);
        }
        return;
    }

    // Spiral in: advance each orb's angle and tighten the radius from
    // 2.4× down to MYCON_ORBIT_R by the end of the gather. The ship is
    // the orbit centre.
    let tighten = ((state.phase_ticks + 1) as f32 / phase_total_ticks(state.phase) as f32).clamp(0.0, 1.0);
    let r = start_r * (1.0 - tighten) + MYCON_ORBIT_R * tighten;
    for &e in &state.mycon_orbs {
        let Ok((mut orb, mut xf)) = orbs.get_mut(e) else { continue };
        orb.theta += orb.omega * DT;
        orb.pos = world + Vec2::new(orb.theta.cos(), orb.theta.sin()) * r;
        xf.translation = orb.pos.extend(0.4);
    }
}

/// On the first tick of MyconHurricane, convert each orb entity
/// into a homing projectile. We rebuild the entity rather than
/// patch components because the orbs were spawned as visuals (no
/// Projectile / Homing / collider). Despawn the visual and spawn
/// a new one with the full projectile bundle at the same place.
fn tick_mycon_release(
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    orbs: Query<&MyconOrbit>,
) {
    if state.variant != UltimateVariant::Mycon
        || state.phase != UltimatePhase::MyconHurricane
        || state.phase_ticks != 0
    {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let speed = 110.0 * crate::ship::SC2_VEL_SCALE;
    for e in std::mem::take(&mut state.mycon_orbs) {
        let Ok(orb) = orbs.get(e) else { continue };
        if orb.owner != p1 {
            continue;
        }
        let pos2 = orb.pos;
        // Initial velocity: tangent to the orbit (perpendicular
        // to the radial direction), giving the swarm a brief
        // outward spiral before the homing kicks in.
        let radial = Vec2::new(orb.theta.cos(), orb.theta.sin());
        let tangent = Vec2::new(-radial.y, radial.x);
        let init_dir = (tangent + radial * 0.5).normalize_or_zero();
        let init_angle = init_dir.y.atan2(init_dir.x) - std::f32::consts::FRAC_PI_2;
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.sim_despawn();
        }
        commands.spawn((
            crate::ship::Projectile {
                owner: p1,
                damage: 5,
                lifetime: 4.0,
            },
            crate::ship::Homing {
                target: None,
                turn_rate: crate::ship::sc2_turning(3.0),
            },
            Sprite {
                image: assets.load("ships/mycpo/sprites/shot_a01.png"),
                color: Color::srgba(0.95, 0.50, 1.0, 1.0),
                custom_size: Some(Vec2::splat(32.0)),
                ..default()
            },
            Transform::from_translation(pos2.extend(0.5)),
            RigidBody::Dynamic,
            Collider::circle(14.0),
            Sensor,
            Mass(0.5),
            Position(pos2),
            Rotation::radians(init_angle),
            LinearVelocity(init_dir * speed),
            AngularVelocity::ZERO,
            LinearDamping(0.0),
            AngularDamping(0.0),
            CollisionEventsEnabled,
        ));
    }
}

// ----------------------------------------------------------------
// Thraddash — Afterburner Inferno
// ----------------------------------------------------------------

/// While ThraddashBurning:
///   - Bump the ship's `derived.speed_max` to 5× its pre-ultimate
///     value; the original is snapshotted so `exit_cinematic` can put
///     it back.
///   - Every THRADDASH_FLAME_INTERVAL_S, spawn a lethal damage
///     zone just behind the engine nozzle, turning the trail behind
///     the Torch into a kill streak painted with its flight path.
fn tick_thraddash_burn(
    time: Res<Time>,
    mut state: ResMut<UltimateState>,
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut ships: Query<(&Position, &Rotation, &mut crate::ship::ShipPhysicsDerived), With<crate::ship::Ship>>,
) {
    if state.variant != UltimateVariant::Thraddash || state.phase != UltimatePhase::ThraddashBurning {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((pos, rot, mut derived)) = ships.get_mut(p1) else { return };
    // `exit_cinematic` puts the original back.
    if state.thraddash_orig_speed_max.is_none() {
        state.thraddash_orig_speed_max = Some(derived.speed_max);
    }
    if let Some(orig) = state.thraddash_orig_speed_max {
        derived.speed_max = orig * THRADDASH_SPEED_MULT;
    }
    let dt = time.delta_secs();
    state.thraddash_flame_timer_s += dt;
    if state.thraddash_flame_timer_s < THRADDASH_FLAME_INTERVAL_S {
        return;
    }
    state.thraddash_flame_timer_s = 0.0;
    let back = -Vec2::new(-rot.sin, rot.cos);
    // Spawn point: behind the engine nozzle by ~24 wu so the
    // puff sits in the visible exhaust plume.
    let spawn = pos.0 + back * 24.0;
    crate::ship::spawn_damage_zone(
        &mut commands,
        Some(p1),
        spawn,
        THRADDASH_FLAME_RADIUS,
        THRADDASH_FLAME_DPS,
        THRADDASH_FLAME_LIFE_S,
        // Canon Thraddash afterburner flame (thrto spriteSpecial);
        // `attach_shot_anims` plays its frames 02..40 at 0.1 s, once.
        Color::WHITE,
        Some(assets.load("ships/thrto/sprites/shot_b02.png")),
    );
}

// ----------------------------------------------------------------
// Chmmr — bump-set-spike-laser ultimate
// ----------------------------------------------------------------

/// Full-screen white flash spawned on each volley contact. Fades
/// out alpha → 0 over `total_s` and self-despawns. Drawn as a
/// UI Node so it sits over the gameplay layer regardless of
/// camera scale.
#[derive(Component, Debug, Clone)]
pub struct ChmmrFlash {
    pub remaining_s: f32,
    pub total_s: f32,
    /// Starting alpha; the fade scales down from here. Blending is in
    /// linear light, so a small alpha already reads as a bright flash.
    pub peak: f32,
}

// The Chmmr hyper combo: a satellite swarm wired into spanning trees.
//
// Charging (time frozen): 26 extra satellites burst out of the Chmmr and
// settle into a golden-angle "sunflower" spread covering the enemy.
// Volley (still frozen): the swarm plus the Chmmr form a Gabriel graph
// (a connected subgraph of the Delaunay triangulation); four spanning
// trees rooted at the Chmmr (breadth-first, minimum, depth-first and
// a random-weight one) light up one after another as a laser pulse
// races out along each. A tree whose pulse crosses the enemy hits it
// hard, once per tree.

const SWARM_N: usize = 26;
const SWARM_PULSE_SPEED: f32 = 2300.0;
/// Each tree's pulse finishes within this, however long its paths.
const SWARM_TREE_MAX_S: f32 = 1.0;
const SWARM_TREE_STAGGER_S: f32 = 0.6;
const SWARM_FADE_S: f32 = 0.5;
const SWARM_HIT_DAMAGE: i32 = 5;
/// An edge this close to the enemy's centre counts as crossing it.
const SWARM_HIT_RADIUS: f32 = 42.0;
const SWARM_COLORS: [[f32; 3]; 4] = [
    [0.35, 0.9, 1.0],
    [1.0, 0.35, 0.85],
    [1.0, 0.85, 0.3],
    [0.5, 1.0, 0.45],
];

#[derive(Debug, Clone)]
struct SwarmEdge {
    a: usize,
    b: usize,
    t0: f32,
    t1: f32,
    hit_checked: bool,
}

/// The swarm's sim state (rolled back). Positions are in the arena
/// frame unwrapped around `origin` (the Chmmr's position when the move
/// started); node 0 is the Chmmr. The look is drawn by `drive_chmmr_fx`.
#[derive(Resource, Default, Clone)]
pub struct ChmmrSwarm {
    /// The cinematic this swarm belongs to.
    key: Option<(Entity, u64)>,
    origin: Vec2,
    enemy: Option<Entity>,
    targets: Vec<Vec2>,
    trees: Vec<Vec<SwarmEdge>>,
    /// Where each tree's pulse hit the enemy (each tree hits once).
    tree_hit: [Option<Vec2>; 4],
    /// Planets (centre, radius): satellites stay out of them and no
    /// laser edge crosses one.
    planets: Vec<(Vec2, f32)>,
    built: bool,
}

fn sunflower(center: Vec2, radius: f32, n: usize, phase: f32) -> Vec<Vec2> {
    let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    (1..=n)
        .map(|i| {
            let r = radius * ((i as f32 - 0.5) / n as f32).sqrt();
            let a = i as f32 * golden + phase;
            center + Vec2::new(a.cos(), a.sin()) * r
        })
        .collect()
}

/// Gabriel graph: i-j is an edge if no other point lies inside the
/// circle with diameter i-j.
fn gabriel_graph(p: &[Vec2]) -> Vec<Vec<usize>> {
    let n = p.len();
    let mut adj = vec![Vec::new(); n];
    for i in 0..n {
        for j in i + 1..n {
            let m = (p[i] + p[j]) * 0.5;
            let r2 = p[i].distance_squared(p[j]) * 0.25;
            if (0..n).all(|k| k == i || k == j || p[k].distance_squared(m) >= r2) {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }
    adj
}

fn seg_hits_disc(a: Vec2, b: Vec2, c: Vec2, r: f32) -> bool {
    seg_dist(c, a, b).0 < r
}

/// Drop graph edges that cross a planet, then reconnect any node the
/// cut stranded with its shortest planet-free link to the root's
/// component, so every spanning tree still reaches the whole swarm.
fn connect_around(p: &[Vec2], adj: Vec<Vec<usize>>, planets: &[(Vec2, f32)]) -> Vec<Vec<usize>> {
    let clear = |i: usize, j: usize| planets.iter().all(|(c, r)| !seg_hits_disc(p[i], p[j], *c, r + 6.0));
    let mut adj: Vec<Vec<usize>> = adj
        .iter()
        .enumerate()
        .map(|(i, nb)| nb.iter().copied().filter(|&j| clear(i, j)).collect())
        .collect();
    loop {
        let mut seen = vec![false; p.len()];
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(u) = stack.pop() {
            for &v in &adj[u] {
                if !seen[v] {
                    seen[v] = true;
                    stack.push(v);
                }
            }
        }
        let mut best: Option<(usize, usize, f32)> = None;
        for i in (0..p.len()).filter(|&i| seen[i]) {
            for j in (0..p.len()).filter(|&j| !seen[j]) {
                let d = p[i].distance_squared(p[j]);
                if best.is_none_or(|b| d < b.2) && clear(i, j) {
                    best = Some((i, j, d));
                }
            }
        }
        match best {
            Some((i, j, _)) => {
                adj[i].push(j);
                adj[j].push(i);
            }
            None => return adj, // all reached, or the rest is walled off
        }
    }
}

/// Parent array of a spanning tree rooted at 0 (`usize::MAX` = root).
fn tree_bfs(adj: &[Vec<usize>]) -> Vec<usize> {
    let mut parent = vec![usize::MAX; adj.len()];
    let mut seen = vec![false; adj.len()];
    let mut q = std::collections::VecDeque::from([0usize]);
    seen[0] = true;
    while let Some(u) = q.pop_front() {
        for &v in &adj[u] {
            if !seen[v] {
                seen[v] = true;
                parent[v] = u;
                q.push_back(v);
            }
        }
    }
    parent
}

fn tree_dfs(adj: &[Vec<usize>], p: &[Vec2]) -> Vec<usize> {
    let mut parent = vec![usize::MAX; adj.len()];
    let mut seen = vec![false; adj.len()];
    let mut stack = vec![(0usize, usize::MAX)];
    while let Some((u, from)) = stack.pop() {
        if seen[u] {
            continue;
        }
        seen[u] = true;
        parent[u] = from;
        // Push far neighbours first so the nearest is explored next:
        // long snaking paths.
        let mut nb: Vec<usize> = adj[u].iter().copied().filter(|v| !seen[*v]).collect();
        nb.sort_by(|a, b| p[*b].distance_squared(p[u]).total_cmp(&p[*a].distance_squared(p[u])));
        for v in nb {
            stack.push((v, u));
        }
    }
    parent
}

/// Prim's algorithm over the graph with edge weights `w`.
fn tree_prim(adj: &[Vec<usize>], w: impl Fn(usize, usize) -> f32) -> Vec<usize> {
    let n = adj.len();
    let mut parent = vec![usize::MAX; n];
    let mut best = vec![f32::INFINITY; n];
    let mut done = vec![false; n];
    best[0] = 0.0;
    for _ in 0..n {
        let Some(u) = (0..n).filter(|i| !done[*i] && best[*i].is_finite()).min_by(|a, b| best[*a].total_cmp(&best[*b])) else {
            break;
        };
        done[u] = true;
        for &v in &adj[u] {
            let c = w(u, v);
            if !done[v] && c < best[v] {
                best[v] = c;
                parent[v] = u;
            }
        }
    }
    parent
}

/// Pulse timing along a tree: edges (parent, child, t0, t1).
fn tree_edges(parent: &[usize], p: &[Vec2]) -> Vec<(usize, usize, f32, f32)> {
    let n = parent.len();
    let mut dist = vec![f32::NAN; n];
    dist[0] = 0.0;
    fn depth(i: usize, parent: &[usize], p: &[Vec2], dist: &mut [f32]) -> f32 {
        if !dist[i].is_nan() {
            return dist[i];
        }
        let par = parent[i];
        let d = if par == usize::MAX { 0.0 } else { depth(par, parent, p, dist) + p[i].distance(p[par]) };
        dist[i] = d;
        d
    }
    for i in 0..n {
        depth(i, parent, p, &mut dist);
    }
    let far = dist.iter().copied().fold(1.0f32, f32::max);
    let speed = SWARM_PULSE_SPEED.max(far / SWARM_TREE_MAX_S);
    (1..n)
        .filter(|&i| parent[i] != usize::MAX)
        .map(|i| (parent[i], i, dist[parent[i]] / speed, dist[i] / speed))
        .collect()
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> (f32, Vec2) {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    let q = a + ab * t;
    (p.distance(q), q)
}

/// Drives the swarm through ChmmrCharging / ChmmrVolley (sim). Runs in
/// `UltimateSim`, as both phases hold the world still.
#[allow(clippy::too_many_arguments)]
fn tick_chmmr_swarm(
    mut state: ResMut<UltimateState>,
    mut swarm: ResMut<ChmmrSwarm>,
    ships: Query<(Entity, &crate::ship::Ship, &Position)>,
    shields: Query<&crate::ship::ShieldActive>,
    mut crews: Query<&mut crate::ship::Crew>,
    planets_q: Query<(&crate::ship::Planet, &Position)>,
) {
    let running = state.variant == UltimateVariant::Chmmr
        && matches!(state.phase, UltimatePhase::ChmmrCharging | UltimatePhase::ChmmrVolley);
    if !running {
        if swarm.key.is_some() {
            *swarm = ChmmrSwarm::default();
        }
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((_, chmmr_ship, chmmr_pos)) = ships.get(p1) else { return };

    // ---- Start: pick the enemy, lay out the swarm. ----
    if swarm.key != state.key() {
        let origin = chmmr_pos.0;
        // Nearest enemy across the wrap; ties go to the lower slot /
        // ship key, never query order.
        let enemy = ships
            .iter()
            .filter(|(e, s, _)| *e != p1 && s.player_slot != chmmr_ship.player_slot)
            .map(|(e, s, p)| {
                let ep = origin + crate::physics::min_image(p.0 - origin);
                (ep.distance_squared(origin), s.player_slot, crate::rng::ship_key(s.player_slot, p.0), e, ep)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)))
            .map(|(.., e, ep)| (e, ep));
        state.chmmr_opponent = enemy.map(|(e, _)| e);
        let (center, radius) = match enemy {
            Some((_, ep)) => {
                let d = ep.distance(origin);
                (origin + (ep - origin) * 0.55, (d * 0.5 + 150.0).max(330.0))
            }
            None => (origin, 330.0),
        };
        let phase = (origin.x * 0.013 + origin.y * 0.007).fract() * std::f32::consts::TAU;
        let planets: Vec<(Vec2, f32)> = planets_q
            .iter()
            .map(|(pl, p)| (origin + crate::physics::min_image(p.0 - origin), pl.radius))
            .collect();
        // Spread over a slightly larger disc and drop spots inside a
        // planet (with a margin), keeping the swarm size.
        let blocked = |q: Vec2| planets.iter().any(|(c, r)| q.distance(*c) < r + 34.0);
        let mut targets = Vec::new();
        let mut m = SWARM_N;
        while targets.len() < SWARM_N && m < SWARM_N * 3 {
            targets = sunflower(center, radius * (m as f32 / SWARM_N as f32).sqrt(), m, phase)
                .into_iter()
                .filter(|q| !blocked(*q))
                .collect();
            m += 2;
        }
        targets.truncate(SWARM_N);
        *swarm = ChmmrSwarm {
            key: state.key(),
            origin,
            enemy: enemy.map(|(e, _)| e),
            targets,
            planets,
            ..default()
        };
    }
    if state.phase != UltimatePhase::ChmmrVolley {
        return;
    }

    // ---- Volley start: graph + trees. ----
    let mut pts = vec![swarm.origin];
    pts.extend(swarm.targets.iter().copied());
    if !swarm.built {
        swarm.built = true;
        let adj = connect_around(&pts, gabriel_graph(&pts), &swarm.planets);
        let h = |a: usize, b: usize| {
            let (a, b) = (a.min(b) as u64, a.max(b) as u64);
            (crate::rng::mix64(a * 1009 + b * 7919 + 13) % 10_000) as f32
        };
        let parents = [
            tree_bfs(&adj),
            tree_prim(&adj, |a, b| pts[a].distance(pts[b])),
            tree_dfs(&adj, &pts),
            tree_prim(&adj, h),
        ];
        swarm.trees = parents
            .iter()
            .enumerate()
            .map(|(k, par)| {
                let start = k as f32 * SWARM_TREE_STAGGER_S;
                tree_edges(par, &pts)
                    .into_iter()
                    .map(|(a, b, t0, t1)| SwarmEdge { a, b, t0: start + t0, t1: start + t1, hit_checked: false })
                    .collect()
            })
            .collect();
    }

    // ---- Damage as each pulse passes the enemy. ----
    let t = state.phase_timer_s;
    let origin = swarm.origin;
    let enemy = swarm.enemy.and_then(|e| ships.get(e).ok()).map(|(e, _, p)| (e, origin + crate::physics::min_image(p.0 - origin)));
    let mut hits: Vec<(usize, Vec2)> = Vec::new();
    for (k, tree) in swarm.trees.iter_mut().enumerate() {
        for e in tree.iter_mut() {
            if e.hit_checked || t < e.t1 {
                continue;
            }
            e.hit_checked = true;
            if let Some((_, ep)) = enemy {
                let (d, q) = seg_dist(ep, pts[e.a], pts[e.b]);
                if d <= SWARM_HIT_RADIUS {
                    hits.push((k, q));
                }
            }
        }
    }
    for (k, q) in hits {
        if swarm.tree_hit[k].is_some() {
            continue;
        }
        swarm.tree_hit[k] = Some(q);
        let Some((enemy_e, _)) = enemy else { continue };
        let factor = shields.get(enemy_e).map_or(1.0, |s| s.damage_factor);
        let dmg = ((SWARM_HIT_DAMAGE as f32 * factor).round() as i32).max(0);
        if let Ok(mut crew) = crews.get_mut(enemy_e) {
            crew.current = (crew.current - dmg).max(0);
        }
        debug!("chmmr swarm: tree {k} pulse hits for {dmg}");
    }
}

/// Render-only pieces of the Chmmr swarm (satellites, lasers, pulse heads).
#[derive(Component)]
pub struct ChmmrSwarmFx;

/// What `drive_chmmr_fx` has on screen for the current swarm.
#[derive(Default)]
struct ChmmrFxState {
    key: Option<(Entity, u64)>,
    sats: Vec<Entity>,
    /// Per tree, per edge: (glow, core, head).
    edges: Vec<Vec<[Entity; 3]>>,
    /// Hit bursts: (entity, start time on `clock`).
    bursts: Vec<(Entity, f32)>,
    shown_hits: [bool; 4],
    /// Volley time at the previous frame (edge launches are detected
    /// as t0 crossing (prev_t, t]) and of the last zap sound.
    prev_t: f32,
    last_zap: f32,
    /// Real seconds since this swarm appeared (spin, bursts).
    clock: f32,
    /// Swarms whose start sound already played.
    played: std::collections::VecDeque<(Entity, u64)>,
}

/// Draw the swarm from `ChmmrSwarm` (render only): satellites fly out
/// during Charging, laser pulses race along the trees during Volley,
/// with zaps, bursts, booms and a flash on each hit.
#[allow(clippy::too_many_arguments)]
fn drive_chmmr_fx(
    time: Res<Time<Real>>,
    mut commands: Commands,
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    swarm: Res<ChmmrSwarm>,
    assets: Res<AssetServer>,
    mut st: Local<ChmmrFxState>,
    camera: Query<&Transform, (With<crate::starfield::PrimaryCamera>, Without<ChmmrSwarmFx>)>,
    mut fx: Query<(&mut Transform, &mut Sprite, &mut Visibility), With<ChmmrSwarmFx>>,
) {
    let st = &mut *st;
    let running = swarm.key.is_some() && swarm.key == state.key();
    let key = if running { swarm.key } else { None };
    if st.key != key {
        let ents: Vec<Entity> = st
            .sats
            .drain(..)
            .chain(st.bursts.drain(..).map(|(e, _)| e))
            .chain(st.edges.drain(..).flatten().flatten())
            .collect();
        for e in ents {
            commands.entity(e).try_despawn();
        }
        let played = std::mem::take(&mut st.played);
        *st = ChmmrFxState { key, played, prev_t: -1.0, last_zap: -1.0, ..default() };
        if let Some(k) = key {
            let image: Handle<Image> = assets.load("ships/chmav/sprites/shot_b01.png");
            st.sats = swarm
                .targets
                .iter()
                .map(|_| {
                    commands
                        .spawn((
                            ChmmrSwarmFx,
                            Sprite { image: image.clone(), custom_size: Some(Vec2::splat(24.0)), ..default() },
                            Transform::from_translation(Vec3::new(0.0, 0.0, 0.31)),
                            Visibility::Hidden,
                        ))
                        .id()
                })
                .collect();
            if !st.played.contains(&k) {
                st.played.push_back(k);
                while st.played.len() > 8 {
                    st.played.pop_front();
                }
                commands.spawn((
                    AudioPlayer::<AudioSource>(assets.load("ships/chmav/sounds/wave_b01.wav")),
                    PlaybackSettings::DESPAWN,
                ));
            }
        }
    }
    if key.is_none() {
        return;
    }
    st.clock += time.delta_secs();
    let now = st.clock;
    // Draw the swarm around the image of its origin nearest the camera.
    let focus = camera.single().map_or(swarm.origin, |t| t.translation.truncate());
    let shift = crate::physics::nearest_image(swarm.origin, focus) - swarm.origin;
    let origin = swarm.origin + shift;
    let pt = render_phase_t(&state, &clock);

    // ---- Satellites fly out (staggered ease-out) and hold. ----
    let deploy_t = if state.phase == UltimatePhase::ChmmrCharging { pt } else { 99.0 };
    for (i, (&e, &tgt)) in st.sats.iter().zip(swarm.targets.iter()).enumerate() {
        let start = i as f32 / SWARM_N as f32 * (CHMMR_CHARGE_S * 0.45);
        let k = ((deploy_t - start) / (CHMMR_CHARGE_S * 0.5)).clamp(0.0, 1.0);
        let k = 1.0 - (1.0 - k).powi(3);
        if let Ok((mut xf, _, mut vis)) = fx.get_mut(e) {
            xf.translation = origin.lerp(tgt + shift, k).extend(0.31);
            xf.rotation = Quat::from_rotation_z(now * 3.0 + i as f32);
            *vis = Visibility::Inherited;
        }
    }
    if state.phase != UltimatePhase::ChmmrVolley || !swarm.built {
        return;
    }

    // ---- Volley: laser sprites, once. ----
    if st.edges.is_empty() {
        let mut edges = Vec::new();
        for (k, tree) in swarm.trees.iter().enumerate() {
            let c = SWARM_COLORS[k];
            let mut row = Vec::new();
            for _ in tree {
                let mut sp = |w: f32, col: Color, z: f32| {
                    commands
                        .spawn((
                            ChmmrSwarmFx,
                            Sprite::from_color(col, Vec2::new(w, 0.0)),
                            Transform::from_translation(origin.extend(z)),
                            Visibility::Hidden,
                        ))
                        .id()
                };
                let glow = sp(12.0, Color::srgba(c[0], c[1], c[2], 0.35), 0.32);
                let core = sp(3.0, Color::srgb(0.6 + c[0] * 0.4, 0.6 + c[1] * 0.4, 0.6 + c[2] * 0.4), 0.33);
                let head = commands
                    .spawn((
                        ChmmrSwarmFx,
                        Sprite {
                            image: assets.load("ui/glow_dot.png"),
                            color: Color::srgb(0.75 + c[0] * 0.25, 0.75 + c[1] * 0.25, 0.75 + c[2] * 0.25),
                            custom_size: Some(Vec2::splat(30.0)),
                            ..default()
                        },
                        Transform::from_translation(origin.extend(0.34)),
                        Visibility::Hidden,
                    ))
                    .id();
                row.push([glow, core, head]);
            }
            edges.push(row);
        }
        st.edges = edges;
    }

    // ---- Pulses race along the trees. ----
    let t = pt;
    let mut pts = vec![origin];
    pts.extend(swarm.targets.iter().map(|p| *p + shift));
    let prev_t = st.prev_t;
    st.prev_t = t;
    let mut launched: Option<usize> = None;
    for (k, (tree, sprites)) in swarm.trees.iter().zip(st.edges.iter()).enumerate() {
        for (e, &[glow, core, head]) in tree.iter().zip(sprites.iter()) {
            if e.t0 > prev_t && e.t0 <= t {
                launched.get_or_insert(k);
            }
            let (a, b) = (pts[e.a], pts[e.b]);
            let span = (e.t1 - e.t0).max(1e-3);
            let prog = ((t - e.t0) / span).clamp(0.0, 1.0);
            let fade = if t > e.t1 { (1.0 - (t - e.t1) / SWARM_FADE_S).max(0.0) } else { 1.0 };
            let visible = t >= e.t0 && fade > 0.0;
            let tip = a.lerp(b, prog);
            let dir = b - a;
            let ang = dir.y.atan2(dir.x) - std::f32::consts::FRAC_PI_2;
            for (ent, w) in [(glow, 12.0), (core, 3.0)] {
                if let Ok((mut xf, mut sp, mut vis)) = fx.get_mut(ent) {
                    xf.translation = ((a + tip) * 0.5).extend(xf.translation.z);
                    xf.rotation = Quat::from_rotation_z(ang);
                    sp.custom_size = Some(Vec2::new(w * (0.6 + 0.4 * fade), a.distance(tip)));
                    sp.color.set_alpha(if w > 5.0 { 0.35 * fade } else { fade });
                    *vis = if visible { Visibility::Visible } else { Visibility::Hidden };
                }
            }
            if let Ok((mut xf, mut sp, mut vis)) = fx.get_mut(head) {
                xf.translation = tip.extend(0.34);
                sp.custom_size = Some(Vec2::splat(30.0));
                let live = t >= e.t0 && t <= e.t1;
                *vis = if live { Visibility::Visible } else { Visibility::Hidden };
            }
        }
    }
    // Zap as pulses leap onto new edges: the Chmmr's own laser sample,
    // pitched per tree, at most every 60 ms so a burst of launches reads
    // as a crackle rather than one smeared tone.
    if let Some(k) = launched {
        if t - st.last_zap >= 0.06 || st.last_zap > t {
            st.last_zap = t;
            let jitter = ((t * 977.0).sin() * 0.5 + 0.5) * 0.12;
            commands.spawn((
                AudioPlayer::<AudioSource>(assets.load("ships/chmav/sounds/wave_a01.wav")),
                PlaybackSettings::DESPAWN
                    .with_speed(0.95 + 0.14 * k as f32 + jitter)
                    .with_volume(bevy::audio::Volume::Linear(0.55)),
            ));
        }
    }
    for &(e, t0) in &st.bursts {
        let k = ((now - t0) / 0.45).clamp(0.0, 1.0);
        if let Ok((mut xf, mut sp, _)) = fx.get_mut(e) {
            sp.custom_size = Some(Vec2::splat(40.0 + 200.0 * (1.0 - (1.0 - k).powi(2))));
            sp.color.set_alpha((1.0 - k).powf(1.5));
            xf.rotation = Quat::IDENTITY;
        }
    }
    // A burst, a boom and a faint full-screen flash for each tree's hit.
    for k in 0..4 {
        let Some(q) = swarm.tree_hit[k] else { continue };
        if st.shown_hits[k] {
            continue;
        }
        st.shown_hits[k] = true;
        let c = SWARM_COLORS[k];
        let burst = commands
            .spawn((
                ChmmrSwarmFx,
                Sprite {
                    image: assets.load("ui/glow_dot.png"),
                    color: Color::srgb(0.7 + c[0] * 0.3, 0.7 + c[1] * 0.3, 0.7 + c[2] * 0.3),
                    custom_size: Some(Vec2::splat(40.0)),
                    ..default()
                },
                Transform::from_translation((q + shift).extend(0.35)),
                Visibility::Inherited,
            ))
            .id();
        st.bursts.push((burst, now));
        commands.spawn((
            AudioPlayer::<AudioSource>(assets.load("sfx/boom_pl03.wav")),
            PlaybackSettings::DESPAWN,
        ));
        commands.spawn((
            ChmmrFlash { remaining_s: CHMMR_FLASH_S, total_s: CHMMR_FLASH_S, peak: 0.02 },
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(0.0),
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.02)),
        ));
    }
}

/// Fade ChmmrFlash UI overlays toward alpha 0 over their
/// lifetime, then despawn.
fn tick_chmmr_flashes(
    time: Res<Time<Real>>,
    mut commands: Commands,
    mut q: Query<(Entity, &mut ChmmrFlash, &mut BackgroundColor)>,
) {
    let dt = time.delta_secs();
    for (e, mut flash, mut bg) in &mut q {
        flash.remaining_s -= dt;
        if flash.remaining_s <= 0.0 {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.try_despawn();
            }
            continue;
        }
        let frac = (flash.remaining_s / flash.total_s).clamp(0.0, 1.0);
        let lin = bg.0.to_linear();
        bg.0 = Color::srgba(lin.red, lin.green, lin.blue, frac * flash.peak);
    }
}

// ----------------------------------------------------------------
// Alary Battle Cruiser — "double in size" ultimate
// ----------------------------------------------------------------

/// During AlaryGrowing (sim, `UltimateSim` — the phase is frozen): ease
/// the cruiser's Transform.scale from 1× to ALARY_GROW_FACTOR. On the
/// phase's last tick, stamp `AlaryDoubled` (so the ultimate can't grow
/// it again) and swap in a collider of double the radius. The scale is
/// PERMANENT — never restored on exit.
pub fn tick_alary_grow(
    state: Res<UltimateState>,
    mut commands: Commands,
    mut ships: Query<(&mut Transform, Option<&AlaryDoubled>), With<crate::ship::Ship>>,
) {
    if state.variant != UltimateVariant::Alary || state.phase != UltimatePhase::AlaryGrowing {
        return;
    }
    let Some(p1) = state.player_entity else { return };
    let Ok((mut xf, already)) = ships.get_mut(p1) else { return };

    // Already doubled on a previous ultimate — the cinematic
    // still plays, but the ship doesn't grow further.
    if already.is_some() {
        return;
    }

    // Ease scale 1 → ALARY_GROW_FACTOR across the phase, reaching the
    // full size on its last tick.
    let p = ((state.phase_ticks + 1) as f32 / phase_total_ticks(state.phase) as f32).clamp(0.0, 1.0);
    let factor = 1.0 + (ALARY_GROW_FACTOR - 1.0) * p;
    xf.scale = Vec3::new(factor, factor, 1.0);

    // On the final tick: lock in the permanent state — stamp the
    // marker + double the collider radius so the hitbox matches.
    if p >= 1.0 {
        if let Ok(mut ec) = commands.get_entity(p1) {
            ec.try_insert(AlaryDoubled);
            // Alary's spawn collider is circle(40); double it.
            ec.try_insert(avian2d::prelude::Collider::circle(80.0));
        }
        info!("Alary doubled in size (permanent)");
    }
}

#[cfg(test)]
mod split_conflict_tests {
    use super::*;
    // B0001 probes for the cinematic systems that touch the camera and
    // ships. See starfield::split_conflict_tests.
    #[test]
    fn ultimate_systems_have_no_query_conflict() {
        let mut world = World::new();
        let mut sched = Schedule::default();
        sched.add_systems((hyper_trigger, sync_ultimate_fx, drive_camera_during_ultimate, advance_ultimate));
        let _ = sched.initialize(&mut world);
    }
}


/// Rollback registration for this module's simulation state (see
/// `crate::rollback`). Render-only markers (portrait, blades, glows,
/// trails, ghosts, auras, overlay, flashes, voice players) are left out:
/// they live outside the sim and never carry `SimEntity`.
pub(crate) fn register_rollback(app: &mut App) {
    use crate::rollback::RollbackAppExt;
    shofixti::register_rollback(app);
    zfp::register_rollback(app);
    syreen::register_rollback(app);
    vux::register_rollback(app);
    app
        .rollback_resource::<UltimateState>()
        .rollback_resource::<ChmmrSwarm>()
        .rollback_component::<AlaryDoubled>()
        .rollback_component::<MmrxfActive>()
        .rollback_component::<MmrxfSplitMissile>()
        .rollback_component::<PkunkClone>()
        .rollback_component::<SlylandroLaunched>()
        .rollback_component::<YehatOrb>()
        .rollback_component::<MyconOrbit>()
        .rollback_component::<KohrAhBlade>()
        .rollback_component::<hypers::SpinDown>()
        .rollback_component::<HyperActive>()
        .rollback_component::<PostUltimateCoasting>();
}

#[cfg(test)]
mod swarm_tests {
    use super::*;

    #[test]
    fn gabriel_trees_span_the_swarm() {
        let planet = (Vec2::new(150.0, 20.0), 90.0);
        let mut pts = vec![Vec2::new(-300.0, 40.0)];
        pts.extend(
            sunflower(Vec2::new(200.0, 0.0), 560.0, SWARM_N + 6, 1.3)
                .into_iter()
                .filter(|q| q.distance(planet.0) > planet.1 + 34.0),
        );
        let adj = connect_around(&pts, gabriel_graph(&pts), &[planet]);
        for (i, nb) in adj.iter().enumerate() {
            for &j in nb {
                assert!(!seg_hits_disc(pts[i], pts[j], planet.0, planet.1), "edge crosses the planet");
            }
        }
        let h = |a: usize, b: usize| (crate::rng::mix64((a.min(b) * 1009 + a.max(b) * 7919) as u64) % 10_000) as f32;
        for par in [
            tree_bfs(&adj),
            tree_prim(&adj, |a, b| pts[a].distance(pts[b])),
            tree_dfs(&adj, &pts),
            tree_prim(&adj, h),
        ] {
            let edges = tree_edges(&par, &pts);
            assert_eq!(edges.len(), pts.len() - 1, "tree must reach every node");
            for (a, b, t0, t1) in edges {
                assert!(adj[a].contains(&b), "tree edge must be a graph edge");
                assert!(t1 > t0 && t1 <= SWARM_TREE_MAX_S + 1e-3);
            }
        }
    }
}
