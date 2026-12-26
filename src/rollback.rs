//! Rollback core: snapshot / restore of the whole simulation, plus
//! re-simulation of fixed ticks.
//!
//! The simulation (every `FixedMain` tick) is deterministic for a given
//! seed + input stream (verified by `detcheck`). Rollback netcode then
//! needs three things, all provided here:
//!
//! 1. **Snapshot / restore.** Every component or resource that carries
//!    simulation state is registered with [`RollbackAppExt`]; a snapshot
//!    stores a clone of each, keyed by entity. Restoring writes the
//!    values back WITHOUT change detection, removes components that were
//!    added after the snapshot and re-inserts ones removed since.
//! 2. **Stable entities.** Entities spawned inside the simulation get a
//!    [`SimEntity`] marker. Simulation code despawns them with
//!    [`SimDespawnExt::sim_despawn`], which (while rollback is active)
//!    only *disables* the entity and stamps the tick, so a rewind can
//!    bring it back with the same `Entity` id — nothing referencing it
//!    goes stale. Dead entities are really despawned once the tick that
//!    killed them can no longer be rolled back. Entities spawned after a
//!    snapshot are simply despawned on restore; the re-simulation spawns
//!    them again (the sim doesn't depend on `Entity` index values —
//!    verified by `detcheck` across instances with different ids).
//! 3. **Re-simulation.** [`run_sim_tick`] advances `Time<Fixed>` by one
//!    timestep and runs `FixedMain` directly, so a driver can replay any
//!    number of ticks inside one frame.
//!
//! A SyncTest mode (`detcheck` + `detrollback=K`) rolls back K ticks
//! every tick and checks the re-simulated state hash matches the
//! original — any unregistered state shows up as a mismatch.

use std::any::Any;
use std::collections::VecDeque;
use std::marker::PhantomData;

use bevy::ecs::component::Mutable;
use bevy::ecs::entity::EntityHashSet;
use bevy::ecs::entity_disabling::Disabled;
use bevy::ecs::query::Allow;
use bevy::prelude::*;

/// Simulation tick length: Bevy's default fixed timestep (1/64 s). Online
/// and offline must agree on it.
pub const SIM_DT: std::time::Duration = std::time::Duration::from_micros(15_625);

/// Marks an entity as part of the simulation (rolled back).
#[derive(Component, Clone, Copy, Default)]
pub struct SimEntity;

/// A simulation entity that was despawned at this tick but kept
/// (disabled) so a rollback can revive it.
#[derive(Component, Clone, Copy)]
pub struct SimDead(pub u64);

/// The simulation tick counter. Incremented at the start of every
/// `FixedMain` run while in a match; rolled back with everything else.
#[derive(Resource, Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct SimTick(pub u64);

/// True while `FixedMain` (or match setup) is running: entities given a
/// `Transform` in this window are tagged [`SimEntity`].
#[derive(Resource, Default)]
pub struct SimSpawnScope(pub bool);

/// Present while rollback is active (netplay session or SyncTest).
/// Switches `sim_despawn` from despawning to disabling.
#[derive(Resource, Default)]
pub struct RollbackActive;

trait RollbackType: Send + Sync + 'static {
    fn save(&self, world: &mut World) -> Box<dyn Any + Send + Sync>;
    fn load(&self, world: &mut World, data: &(dyn Any + Send + Sync));
}

struct CompRb<T>(PhantomData<fn() -> T>);
struct ResRb<R>(PhantomData<fn() -> R>);

impl<T: Component<Mutability = Mutable> + Clone> RollbackType for CompRb<T> {
    fn save(&self, world: &mut World) -> Box<dyn Any + Send + Sync> {
        let mut q = world.query_filtered::<(Entity, &T), With<SimEntity>>();
        let v: Vec<(Entity, T)> = q.iter(world).map(|(e, c)| (e, c.clone())).collect();
        Box::new(v)
    }
    fn load(&self, world: &mut World, data: &(dyn Any + Send + Sync)) {
        let data = data.downcast_ref::<Vec<(Entity, T)>>().expect("snapshot type");
        let keep: EntityHashSet = data.iter().map(|(e, _)| *e).collect();
        let mut q = world.query_filtered::<Entity, (With<T>, With<SimEntity>)>();
        let extra: Vec<Entity> = q.iter(world).filter(|e| !keep.contains(e)).collect();
        for e in extra {
            world.entity_mut(e).remove::<T>();
        }
        for (e, v) in data {
            let Ok(mut em) = world.get_entity_mut(*e) else { continue };
            if let Some(mut c) = em.get_mut::<T>() {
                *c.bypass_change_detection() = v.clone();
            } else {
                em.insert(v.clone());
            }
        }
    }
}

impl<R: Resource + Clone> RollbackType for ResRb<R> {
    fn save(&self, world: &mut World) -> Box<dyn Any + Send + Sync> {
        Box::new(world.get_resource::<R>().cloned())
    }
    fn load(&self, world: &mut World, data: &(dyn Any + Send + Sync)) {
        let data = data.downcast_ref::<Option<R>>().expect("snapshot type");
        match data {
            Some(v) => {
                if let Some(mut r) = world.get_resource_mut::<R>() {
                    *r.bypass_change_detection() = v.clone();
                } else {
                    world.insert_resource(v.clone());
                }
            }
            None => {
                world.remove_resource::<R>();
            }
        }
    }
}

/// Registered rollback types, in registration order.
#[derive(Resource, Default)]
pub struct RollbackRegistry {
    types: Vec<(&'static str, Box<dyn RollbackType>)>,
}

pub trait RollbackAppExt {
    fn rollback_component<T: Component<Mutability = Mutable> + Clone>(&mut self) -> &mut Self;
    fn rollback_resource<R: Resource + Clone>(&mut self) -> &mut Self;
}

impl RollbackAppExt for App {
    fn rollback_component<T: Component<Mutability = Mutable> + Clone>(&mut self) -> &mut Self {
        self.init_resource::<RollbackRegistry>();
        self.world_mut()
            .resource_mut::<RollbackRegistry>()
            .types
            .push((std::any::type_name::<T>(), Box::new(CompRb::<T>(PhantomData))));
        self
    }
    fn rollback_resource<R: Resource + Clone>(&mut self) -> &mut Self {
        self.init_resource::<RollbackRegistry>();
        self.world_mut()
            .resource_mut::<RollbackRegistry>()
            .types
            .push((std::any::type_name::<R>(), Box::new(ResRb::<R>(PhantomData))));
        self
    }
}

pub struct Snapshot {
    pub tick: u64,
    /// Live (not dead) sim entities at snapshot time.
    alive: Vec<Entity>,
    data: Vec<Box<dyn Any + Send + Sync>>,
    /// Bodies whose position, rotation or velocity the game changed after the
    /// last physics step (see `moved_by_hand`).
    moved: Vec<(Entity, [bool; 4])>,
}

/// Avian refreshes the bounding box of a body that "was changed since the last
/// step", going by change ticks, which a restore doesn't bring back. Without
/// this, a body the game had just moved (slowed time, portals, teleports)
/// could meet another one a tick earlier or later in the re-simulation.
fn moved_by_hand(world: &mut World) -> Vec<(Entity, [bool; 4])> {
    use avian2d::prelude::*;
    let Some(last) = world.get_resource::<avian2d::schedule::LastPhysicsTick>().map(|t| t.0) else {
        return Vec::new();
    };
    let now = world.change_tick();
    let mut q = world.query_filtered::<(Entity, Ref<Position>, Ref<Rotation>, Option<Ref<LinearVelocity>>, Option<Ref<AngularVelocity>>), With<SimEntity>>();
    q.iter(world)
        .map(|(e, p, r, v, w)| {
            let new = |t: bevy::ecs::change_detection::Tick| t.is_newer_than(last, now);
            let flags = [
                new(p.last_changed()),
                new(r.last_changed()),
                v.is_some_and(|v| new(v.last_changed())),
                w.is_some_and(|w| new(w.last_changed())),
            ];
            (e, flags)
        })
        .filter(|(_, f)| f.contains(&true))
        .collect()
}

fn restore_moved(world: &mut World, moved: &[(Entity, [bool; 4])]) {
    use avian2d::prelude::*;
    world.increment_change_tick();
    // Everything counts as unchanged from here on, except these.
    let now = world.change_tick();
    if let Some(mut last) = world.get_resource_mut::<avian2d::schedule::LastPhysicsTick>() {
        last.0 = now;
    }
    world.increment_change_tick();
    for &(e, f) in moved {
        let Ok(mut em) = world.get_entity_mut(e) else { continue };
        if let Some(mut p) = em.get_mut::<Position>().filter(|_| f[0]) {
            p.set_changed();
        }
        if let Some(mut r) = em.get_mut::<Rotation>().filter(|_| f[1]) {
            r.set_changed();
        }
        if let Some(mut v) = em.get_mut::<LinearVelocity>().filter(|_| f[2]) {
            v.set_changed();
        }
        if let Some(mut w) = em.get_mut::<AngularVelocity>().filter(|_| f[3]) {
            w.set_changed();
        }
    }
    world.increment_change_tick();
}

pub fn save_snapshot(world: &mut World) -> Snapshot {
    let tick = world.resource::<SimTick>().0;
    let mut q = world.query_filtered::<Entity, With<SimEntity>>();
    let alive: Vec<Entity> = q.iter(world).collect();
    let data = world.resource_scope(|world, reg: Mut<RollbackRegistry>| {
        reg.types.iter().map(|(_, t)| t.save(world)).collect()
    });
    let moved = moved_by_hand(world);
    Snapshot { tick, alive, data, moved }
}

pub fn load_snapshot(world: &mut World, snap: &Snapshot) {
    let alive: EntityHashSet = snap.alive.iter().copied().collect();
    // 1. Entities that exist now but weren't alive at the snapshot:
    //    spawned later (or already dead then) — remove for good.
    let mut q = world.query_filtered::<Entity, (With<SimEntity>, Allow<Disabled>)>();
    let all: Vec<Entity> = q.iter(world).collect();
    for e in all {
        if !alive.contains(&e) {
            if let Ok(em) = world.get_entity_mut(e) {
                em.despawn();
            }
        }
    }
    world.flush();
    // 2. Revive entities killed after the snapshot.
    for &e in &snap.alive {
        if let Ok(mut em) = world.get_entity_mut(e) {
            if em.contains::<SimDead>() {
                em.remove::<(Disabled, SimDead)>();
            }
        }
    }
    // Engine observers react to the despawns / re-enables above by
    // QUEUEING commands (e.g. Avian resets a revived body's island link).
    // Apply them now so they can't land on top of the restored state.
    world.flush();
    // 3. Restore every registered component + resource. Twice: inserting
    //    or removing components in the first pass can fire hooks and
    //    observers that mutate other state (Avian's island bookkeeping);
    //    flush those, then the second pass — which no longer changes any
    //    component set, so fires nothing — makes the snapshot win.
    for _ in 0..2 {
        world.resource_scope(|world, reg: Mut<RollbackRegistry>| {
            for ((_, t), d) in reg.types.iter().zip(snap.data.iter()) {
                t.load(world, d.as_ref());
            }
        });
        world.flush();
    }
    restore_moved(world, &snap.moved);
}

/// The simulation's resources as they were before any match.
#[derive(Resource)]
struct Pristine(Snapshot);

fn keep_pristine(world: &mut World) {
    if !world.contains_resource::<Pristine>() {
        let snap = save_snapshot(world);
        world.insert_resource(Pristine(snap));
    }
}

/// Forget everything earlier matches left behind in the simulation's
/// resources. Players who join a running battle come from different
/// histories; they must all start it from the same state. Call with the
/// field already cleared.
pub(crate) fn restore_pristine(world: &mut World) {
    if let Some(p) = world.remove_resource::<Pristine>() {
        load_snapshot(world, &p.0);
        world.insert_resource(p);
    }
}

/// Despawn sim entities whose death tick is at or before `tick` — they
/// can no longer be revived by a rollback.
pub fn finalize_dead(world: &mut World, tick: u64) {
    let mut q = world.query_filtered::<(Entity, &SimDead), Allow<Disabled>>();
    let gone: Vec<Entity> = q.iter(world).filter(|(_, d)| d.0 <= tick).map(|(e, _)| e).collect();
    for e in gone {
        if let Ok(em) = world.get_entity_mut(e) {
            em.despawn();
        }
    }
}

/// Advance `Time<Fixed>` one timestep and run one simulation tick.
pub fn run_sim_tick(world: &mut World) {
    // Constant step (not `timestep()`): online, Bevy's own fixed loop is
    // parked with a huge timestep while the session driver runs ticks.
    world
        .resource_mut::<Time<Fixed>>()
        .advance_by(SIM_DT);
    let generic = world.resource::<Time<Fixed>>().as_generic();
    *world.resource_mut::<Time>() = generic;
    world.run_schedule(bevy::app::FixedMain);
}

/// Restore the frame-level generic `Time` after manual ticks.
pub fn restore_virtual_time(world: &mut World) {
    let generic = world.resource::<Time<Virtual>>().as_generic();
    *world.resource_mut::<Time>() = generic;
}

/// Despawn that a rollback can undo. Use for every entity the
/// simulation removes during a match.
pub trait SimDespawnExt {
    fn sim_despawn(&mut self);
}

impl SimDespawnExt for EntityCommands<'_> {
    fn sim_despawn(&mut self) {
        self.queue_silenced(|em: EntityWorldMut| sim_despawn_now(em));
    }
}

fn sim_despawn_now(em: EntityWorldMut) {
    let active = em.world().contains_resource::<RollbackActive>();
    if !active || !em.contains::<SimEntity>() {
        em.despawn();
        return;
    }
    let tick = em.world().resource::<SimTick>().0;
    let root = em.id();
    let world = em.into_world_mut();
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        let Ok(mut em) = world.get_entity_mut(e) else { continue };
        if let Some(children) = em.get::<Children>() {
            stack.extend(children.iter());
        }
        if em.contains::<SimEntity>() {
            em.insert((Disabled, SimDead(tick)));
        } else {
            em.despawn();
        }
    }
}

/// Ring buffer of recent snapshots, newest last.
#[derive(Resource, Default)]
pub struct SnapshotRing {
    pub snaps: VecDeque<Snapshot>,
    pub cap: usize,
}

impl SnapshotRing {
    pub fn push(&mut self, s: Snapshot) {
        // Re-simulated ticks replace their older snapshot.
        while self.snaps.back().is_some_and(|b| b.tick >= s.tick) {
            self.snaps.pop_back();
        }
        self.snaps.push_back(s);
        while self.snaps.len() > self.cap.max(1) {
            self.snaps.pop_front();
        }
    }
    pub fn oldest_tick(&self) -> Option<u64> {
        self.snaps.front().map(|s| s.tick)
    }
    /// Remove and return the snapshot for `tick`.
    pub fn take(&mut self, tick: u64) -> Option<Snapshot> {
        let i = self.snaps.iter().position(|s| s.tick == tick)?;
        self.snaps.remove(i)
    }
    pub fn get(&self, tick: u64) -> Option<&Snapshot> {
        self.snaps.iter().find(|s| s.tick == tick)
    }
}

pub struct RollbackPlugin;

impl Plugin for RollbackPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RollbackRegistry>()
            .init_resource::<SimTick>()
            .init_resource::<SimSpawnScope>()
            .init_resource::<SnapshotRing>()
            .add_observer(tag_sim_entity)
            .add_systems(
                FixedFirst,
                begin_tick.run_if(in_state(crate::AppState::InMatch)),
            )
            .add_systems(FixedLast, end_tick)
            .add_systems(
                OnEnter(crate::AppState::InMatch),
                (
                    scope_on
                        .before(crate::ship::spawn_match)
                        .before(crate::ship::spawn_capital_ship),
                    scope_off
                        .after(crate::ship::spawn_match)
                        .after(crate::ship::spawn_capital_ship),
                ),
            )
            .add_systems(OnExit(crate::AppState::InMatch), purge_dead)
            .add_systems(OnEnter(crate::AppState::MainMenu), keep_pristine)
            .rollback_resource::<SimTick>()
            .rollback_resource::<Time<Fixed>>()
            .rollback_resource::<crate::rng::GameRng>()
            .rollback_resource::<crate::input::SlotInputs>();
        register_engine_state(app);
        crate::ship::register_rollback(app);
        crate::sc3::register_rollback(app);
        crate::twl::register_rollback(app);
        crate::ultimate::register_rollback(app);
        crate::ability::register_rollback(app);
        crate::ai::register_rollback(app);
        crate::timeflow::register_rollback(app);
        crate::hud::register_rollback(app);
        crate::netcode::register_rollback(app);
        crate::hypermeter::register_rollback(app);
        crate::melee::register_rollback(app);
        crate::heist::register_rollback(app);
    }
}

/// Bevy + Avian state that persists across ticks.
fn register_engine_state(app: &mut App) {
    use avian2d::collider_tree::{ColliderTreeProxyKey, ColliderTrees, MovedProxies};
    use avian2d::dynamics::solver::{
        constraint_graph::ConstraintGraph, islands::BodyIslandNode, islands::PhysicsIslands,
        solver_body::{SolverBody, SolverBodyInertia}, ContactConstraints,
    };
    use avian2d::prelude::*;
    app.rollback_component::<Transform>()
        .rollback_component::<GlobalTransform>()
        .rollback_component::<Visibility>()
        .rollback_component::<Position>()
        .rollback_component::<Rotation>()
        .rollback_component::<LinearVelocity>()
        .rollback_component::<AngularVelocity>()
        .rollback_component::<ColliderAabb>()
        .rollback_component::<avian2d::collision::collider::EnlargedAabb>()
        .rollback_component::<ColliderTreeProxyKey>()
        .rollback_component::<BodyIslandNode>()
        .rollback_component::<CollidingEntities>()
        .rollback_component::<SleepTimer>()
        .rollback_component::<Sleeping>()
        .rollback_component::<avian2d::physics_transform::PreSolveDeltaPosition>()
        .rollback_component::<avian2d::physics_transform::PreSolveDeltaRotation>()
        .rollback_component::<SolverBody>()
        .rollback_component::<SolverBodyInertia>()
        .rollback_component::<ColliderTransform>()
        .rollback_component::<ComputedMass>()
        .rollback_component::<ComputedAngularInertia>()
        .rollback_component::<ComputedCenterOfMass>()
        .rollback_component::<Mass>()
        .rollback_component::<RigidBodyDisabled>()
        .rollback_component::<ColliderDisabled>()
        .rollback_component::<Sensor>()
        .rollback_component::<avian2d::dynamics::rigid_body::forces::ConstantForce>()
        .rollback_component::<avian2d::dynamics::rigid_body::forces::ConstantTorque>()
        .rollback_component::<crate::ship::ThrustForce>()
        .rollback_component::<crate::ship::TurnStep>()
        .rollback_component::<avian2d::dynamics::rigid_body::forces::ConstantLinearAcceleration>()
        .rollback_component::<avian2d::dynamics::rigid_body::forces::ConstantAngularAcceleration>()
        .rollback_component::<avian2d::dynamics::rigid_body::forces::ConstantLocalLinearAcceleration>()
        .rollback_component::<avian2d::dynamics::rigid_body::forces::AccumulatedLocalAcceleration>()
        .rollback_component::<avian2d::dynamics::integrator::VelocityIntegrationData>()
        .rollback_component::<LinearDamping>()
        .rollback_component::<AngularDamping>()
        .rollback_component::<MaxLinearSpeed>()
        .rollback_component::<MaxAngularSpeed>()
        .rollback_component::<LockedAxes>()
        .rollback_component::<GravityScale>()
        .rollback_component::<Restitution>()
        .rollback_component::<Friction>()
        .rollback_resource::<ContactGraph>()
        .rollback_resource::<ConstraintGraph>()
        .rollback_resource::<PhysicsIslands>()
        .rollback_resource::<ColliderTrees>()
        .rollback_resource::<MovedProxies>()
        .rollback_resource::<ContactConstraints>()
        .rollback_resource::<Time<Physics>>()
        .rollback_resource::<Time<Substeps>>();
}

fn tag_sim_entity(add: On<Add, Transform>, scope: Res<SimSpawnScope>, mut commands: Commands) {
    if scope.0 {
        commands.entity(add.entity).try_insert(SimEntity);
    }
}

pub(crate) fn scope_on(mut scope: ResMut<SimSpawnScope>, mut tick: ResMut<SimTick>) {
    scope.0 = true;
    tick.0 = 0;
}

pub(crate) fn scope_off(mut scope: ResMut<SimSpawnScope>) {
    scope.0 = false;
}

fn begin_tick(mut scope: ResMut<SimSpawnScope>, mut tick: ResMut<SimTick>) {
    scope.0 = true;
    tick.0 += 1;
}

fn end_tick(mut scope: ResMut<SimSpawnScope>) {
    scope.0 = false;
}

/// Leaving a match: every simulation entity goes, alive or dead — not
/// just the kinds `teardown_match` lists — so nothing the sim spawned
/// can leak into the next match (a leftover would differ between
/// peers that left the match at different ticks).
fn purge_dead(world: &mut World) {
    let all: Vec<Entity> = world
        .query_filtered::<Entity, (With<SimEntity>, Allow<Disabled>)>()
        .iter(world)
        .collect();
    for e in all {
        if let Ok(em) = world.get_entity_mut(e) {
            em.despawn();
        }
    }
    world.flush();
    world.resource_mut::<SnapshotRing>().snaps.clear();
}
