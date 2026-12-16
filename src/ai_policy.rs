//! Trained AI: ships flown by a reinforcement-learning policy.
//!
//! Policies are trained with `tools/train/` and exported by
//! `tools/train/export_policy.py` to `assets/ai/<ship>_vs_<opp>.pol`
//! (e.g. `spael_vs_kzedr.pol`: Spathi trained against the Ur-Quan).
//! `build.rs` embeds every `.pol` file into the binary, so all targets
//! and all peers start with the same bank and nothing loads async.
//!
//! The network is the actor of `tools/train/policy_np.py`: features
//! `obs[:-2]` normalised as `(x - mean) / std` clipped to +-10, then the
//! own / enemy class embeddings, then tanh -> tanh -> linear = 5 logits
//! in the training env's button order (left, right, thrust, fire,
//! special); a button is held when its logit is > 0. Plain f32 loops in
//! a fixed order, so every peer running the same build gets the same
//! buttons.
//!
//! In a match, an AI ship uses a policy when its effective difficulty is
//! `AiDifficulty::Trained` and the bank has one for its class (the one
//! trained against the current enemy class if there is one, else any
//! for that class); otherwise the scripted AI flies it on Hard. The
//! policy decides every `ticks_per_step` sim ticks and holds its buttons
//! in between; the held buttons and countdown live in the rolled-back
//! `AiBrain`.

use bevy::prelude::*;

use crate::ai::{AiBrain, AiControlled, AiDifficulty, AiSlotDifficulty};
use crate::input::{SlotInputs, INPUT_FIRE, INPUT_LEFT, INPUT_RIGHT, INPUT_SPECIAL, INPUT_THRUST};
use crate::ship::{Ship, ShipClass, ALL_CLASSES};

include!(concat!(env!("OUT_DIR"), "/ai_policies.rs"));

/// Button bit for each logit, in the training env's action order.
const ACTION_BITS: [u8; 5] = [INPUT_LEFT, INPUT_RIGHT, INPUT_THRUST, INPUT_FIRE, INPUT_SPECIAL];
const MAGIC: &[u8; 4] = b"SCPL";
const VERSION: u32 = 1;

/// One exported actor network.
pub struct Policy {
    pub name: String,
    pub ship: ShipClass,
    /// Opponent class it was trained against (None = unknown / any).
    pub opp: Option<ShipClass>,
    pub ticks_per_step: u32,
    pub max_ticks: u32,
    n_classes: usize,
    hidden: usize,
    emb_dim: usize,
    mean: Vec<f32>,
    std: Vec<f32>,
    emb: Vec<f32>,
    w0: Vec<f32>,
    b0: Vec<f32>,
    w1: Vec<f32>,
    b1: Vec<f32>,
    w2: Vec<f32>,
    b2: Vec<f32>,
}

fn class_from_code(code: &str) -> Option<ShipClass> {
    ALL_CLASSES.iter().copied().find(|c| c.code().eq_ignore_ascii_case(code))
}

impl Policy {
    /// Parse an exported `.pol` file. Layout (little endian): b"SCPL",
    /// then u32 version, obs_dim, n_classes, hidden, emb_dim,
    /// ticks_per_step, max_ticks; then f32 arrays obs_mean[F], obs_std[F],
    /// emb[C*E], W0[(F+2E)*H], b0[H], W1[H*H], b1[H], W2[H*5], b2[5]
    /// with F = obs_dim - 2 and W stored [in, out] (row-major).
    pub fn parse(name: &str, bytes: &[u8]) -> Result<Policy, String> {
        if bytes.len() < 32 || &bytes[..4] != MAGIC {
            return Err("not a policy file".into());
        }
        let u = |i: usize| u32::from_le_bytes(bytes[4 + 4 * i..8 + 4 * i].try_into().unwrap()) as usize;
        let (version, obs_dim, n_classes, hidden, emb_dim, tps, max_ticks) = (u(0), u(1), u(2), u(3), u(4), u(5), u(6));
        if version != VERSION as usize {
            return Err(format!("version {version}, want {VERSION}"));
        }
        if obs_dim != crate::ai_obs::OBS_DIM || n_classes < ALL_CLASSES.len() {
            return Err(format!(
                "obs_dim {obs_dim} / n_classes {n_classes}, game needs {} / at least {}",
                crate::ai_obs::OBS_DIM,
                ALL_CLASSES.len()
            ));
        }
        let f = obs_dim - 2;
        let inp = f + 2 * emb_dim;
        let sizes = [f, f, n_classes * emb_dim, inp * hidden, hidden, hidden * hidden, hidden, hidden * 5, 5];
        let floats: Vec<f32> =
            bytes[32..].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        if floats.len() != sizes.iter().sum::<usize>() || (bytes.len() - 32) % 4 != 0 {
            return Err(format!("size mismatch: {} floats", floats.len()));
        }
        let mut it = floats.into_iter();
        let mut take = |n: usize| -> Vec<f32> { it.by_ref().take(n).collect() };
        let (ship, opp) = match name.split_once("_vs_") {
            Some((a, b)) => (class_from_code(a), class_from_code(b)),
            None => (class_from_code(name), None),
        };
        let ship = ship.ok_or_else(|| format!("no ship class in name {name:?} (want <ship>_vs_<opp>)"))?;
        Ok(Policy {
            name: name.to_string(),
            ship,
            opp,
            ticks_per_step: (tps as u32).max(1),
            max_ticks: if max_ticks == 0 { crate::ai_obs::TRAIN_MAX_TICKS as u32 } else { max_ticks as u32 },
            n_classes,
            hidden,
            emb_dim,
            mean: take(sizes[0]),
            std: take(sizes[1]),
            emb: take(sizes[2]),
            w0: take(sizes[3]),
            b0: take(sizes[4]),
            w1: take(sizes[5]),
            b1: take(sizes[6]),
            w2: take(sizes[7]),
            b2: take(sizes[8]),
        })
    }

    /// The 5 actor logits for an `OBS_DIM` observation.
    pub fn logits(&self, obs: &[f32]) -> [f32; 5] {
        let f = self.mean.len();
        let e = self.emb_dim;
        let h = self.hidden;
        let mut x = Vec::with_capacity(f + 2 * e);
        for i in 0..f {
            let v = (obs[i] - self.mean[i]) / self.std[i];
            x.push(if v.is_nan() { 0.0 } else { v.clamp(-10.0, 10.0) });
        }
        for k in 0..2 {
            let c = (obs[f + k].max(0.0) as usize).min(self.n_classes - 1);
            x.extend_from_slice(&self.emb[c * e..(c + 1) * e]);
        }
        let dense = |x: &[f32], w: &[f32], b: &[f32], out: usize, act: bool| -> Vec<f32> {
            let mut y = b.to_vec();
            for (i, &xi) in x.iter().enumerate() {
                let row = &w[i * out..(i + 1) * out];
                for j in 0..out {
                    y[j] += xi * row[j];
                }
            }
            if act {
                for v in &mut y {
                    *v = v.tanh();
                }
            }
            y
        };
        let h0 = dense(&x, &self.w0, &self.b0, h, true);
        let h1 = dense(&h0, &self.w1, &self.b1, h, true);
        let y = dense(&h1, &self.w2, &self.b2, 5, false);
        [y[0], y[1], y[2], y[3], y[4]]
    }

    /// Greedy buttons (INPUT_* bits) for an observation.
    pub fn act(&self, obs: &[f32]) -> u8 {
        let l = self.logits(obs);
        (0..5).filter(|&i| l[i] > 0.0).fold(0u8, |m, i| m | ACTION_BITS[i])
    }
}

/// Every embedded policy, sorted by file name.
#[derive(Resource, Default)]
pub struct PolicyBank(pub Vec<Policy>);

impl PolicyBank {
    pub fn load_embedded() -> Self {
        let mut v = Vec::new();
        for (name, bytes) in EMBEDDED_POLICIES {
            match Policy::parse(name, bytes) {
                Ok(p) => v.push(p),
                Err(e) => warn!("ai policy {name}: {e}; skipped"),
            }
        }
        if !v.is_empty() {
            info!("trained AI: {} policies ({})", v.len(), v.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", "));
        }
        PolicyBank(v)
    }

    pub fn has(&self, ship: ShipClass) -> bool {
        self.0.iter().any(|p| p.ship == ship)
    }

    /// The policy trained against `opp`, else the first for `ship`.
    pub fn lookup(&self, ship: ShipClass, opp: ShipClass) -> Option<&Policy> {
        self.0
            .iter()
            .find(|p| p.ship == ship && p.opp == Some(opp))
            .or_else(|| self.0.iter().find(|p| p.ship == ship))
    }
}

pub struct AiPolicyPlugin;

impl Plugin for AiPolicyPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(PolicyBank::load_embedded()).add_systems(
            FixedUpdate,
            tick_trained_pilots
                .after(crate::ai::tick_ai_pilots)
                .after(crate::input::SlotInputProducerSet)
                .before(crate::ship::apply_player_input)
                .before(crate::twl::TwlSimSet)
                .run_if(in_state(crate::AppState::InMatch))
                .run_if(crate::netcode::role_is_authoritative),
        );
    }
}

/// Sets `SlotInputs` for every AI ship flown by a policy (see module docs).
pub(crate) fn tick_trained_pilots(world: &mut World) {
    let global = *world.resource::<AiDifficulty>();
    let per_slot = *world.resource::<AiSlotDifficulty>();
    if world.resource::<PolicyBank>().0.is_empty()
        || (global != AiDifficulty::Trained && !per_slot.0.contains(&Some(AiDifficulty::Trained)))
    {
        return;
    }
    world.resource_scope::<PolicyBank, _>(|world, bank| {
        let mut q = world.query_filtered::<(Entity, &Ship, &ShipClass), With<AiControlled>>();
        let mut pilots: Vec<(usize, Entity, ShipClass)> = q
            .iter(world)
            .map(|(e, s, c)| (s.player_slot, e, *c))
            .filter(|&(slot, _, class)| slot < 4 && crate::ai::flies_policy(global, &per_slot, slot, &bank, class))
            .collect();
        pilots.sort_by_key(|&(slot, e, _)| (slot, e));
        if pilots.is_empty() {
            return;
        }
        let tick = world.resource::<crate::rollback::SimTick>().0;
        let snaps = crate::ai_obs::ships(world);
        for (slot, e, class) in pilots {
            let Some(mut brain) = world.get::<AiBrain>(e).cloned() else { continue };
            if brain.policy_wait == 0 {
                // Nearest ship of another slot (ties to the lower slot).
                let me = snaps[slot].map_or(Vec2::ZERO, |s| s.pos);
                let mut enemy: Option<(f32, usize)> = None;
                for (s, snap) in snaps.iter().enumerate() {
                    let Some(snap) = snap else { continue };
                    if s == slot {
                        continue;
                    }
                    let d2 = crate::physics::min_image(snap.pos - me).length_squared();
                    if enemy.is_none_or(|(b, _)| d2 < b) {
                        enemy = Some((d2, s));
                    }
                }
                let enemy = enemy.map(|(_, s)| s);
                let enemy_class = enemy.and_then(|s| snaps[s]).map_or(class, |s| s.class);
                let Some(policy) = bank.lookup(class, enemy_class) else { continue };
                let frac = (tick as f32 / policy.max_ticks as f32).min(1.0);
                let obs = crate::ai_obs::observe(world, slot, enemy, frac, [class, enemy_class]);
                brain.policy_buttons = policy.act(&obs);
                brain.policy_wait = (policy.ticks_per_step - 1).min(255) as u8;
            } else {
                brain.policy_wait -= 1;
            }
            let bits = brain.policy_buttons;
            crate::ai::write_input(&mut world.resource_mut::<SlotInputs>(), slot, &mut brain, bits);
            if let Some(mut b) = world.get_mut::<AiBrain>(e) {
                *b = brain;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every policy dropped into assets/ai must parse for this build.
    #[test]
    fn embedded_policies_parse() {
        for (name, bytes) in EMBEDDED_POLICIES {
            let p = Policy::parse(name, bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            let obs = vec![0.0; crate::ai_obs::OBS_DIM];
            assert!(p.logits(&obs).iter().all(|l| l.is_finite()), "{name}");
        }
    }
}
