//! Hand-written per-ship game plans for the scripted AI (Hard).
//!
//! Every SC1 / SC2 ship gets a profile: the range it wants to fight at,
//! how it moves relative to its target (kite, hold, rush) and a rule for
//! its special that knows what the special actually does. The tactic
//! chain from the ship's `.ini` `[AI3_Default]` block still runs for
//! ships whose rule is `Ini`.
//!
//! All numbers are defaults that `assets/ai/tuning.ini` (or the file
//! named by `STARCON_AI_TUNING`) can override at startup, for tuning the
//! opponents for fun without a rebuild:
//!
//! ```ini
//! [all]
//! aggression = 1.0        ; >1 fights closer and chases harder, <1 hangs back
//! special_eagerness = 1.5 ; >1 uses specials more often (Hard default)
//! aim_jitter = 0.0        ; radians of deliberate aim wobble
//! dodge = 1.0             ; 0 = never dodges, 1 = dodges whenever it can
//! retreat_threshold = 0.2 ; crew fraction where it starts breaking off
//!
//! [kzedr]                 ; ship code, see `ShipClass::code`
//! range = 700             ; world units it tries to keep
//! style = kite            ; kite | hold | rush
//! special = ini           ; see `SpecialRule::parse`
//! special_range = 1100
//! ```

use std::collections::HashMap;

use bevy::prelude::*;

use crate::ship::{ShipClass, SC2_RANGE_SCALE, SC2_VEL_SCALE};

/// How a ship moves relative to its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Keep `range`; when the target gets inside its own weapon reach,
    /// turn and open the gap, then turn back and shoot.
    Kite,
    /// Close to `range` and hold there.
    Hold,
    /// Always close in, whatever the target carries.
    Rush,
}

/// What the special does and when to use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialRule {
    /// Use the `.ini` `[AI3_Default]` tactic chain.
    Ini,
    /// Shield / point defence / teleport: on a shot inbound or the
    /// target inside `special_range`.
    Defend,
    /// Fire it whenever the target is inside `special_range`.
    InRange,
    /// Fire it when the target is OUTSIDE `special_range` (tractor beam).
    OutOfRange,
    /// Fire it at the target's back-arc only (rear launchers).
    Rear,
    /// Recharge trade: use when the battery is low (Druuge furnace,
    /// Pkunk insults) and the target isn't on top of us.
    Recharge,
    /// Crew regeneration (Mycon): crew down, battery full.
    Heal,
    /// Afterburner (Thraddash): while backing off or chasing at range.
    Burn,
    /// Strafe (Supox): sidestep shots and back-pedal while kiting.
    Strafe,
    /// Never use it.
    Never,
}

impl SpecialRule {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "ini" => Self::Ini,
            "defend" => Self::Defend,
            "in_range" => Self::InRange,
            "out_of_range" => Self::OutOfRange,
            "rear" => Self::Rear,
            "recharge" => Self::Recharge,
            "heal" => Self::Heal,
            "burn" => Self::Burn,
            "strafe" => Self::Strafe,
            "never" => Self::Never,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ShipPlan {
    /// World units to hold from the target.
    pub range: f32,
    pub style: Style,
    pub special: SpecialRule,
    /// World units; meaning depends on `special`.
    pub special_range: f32,
    /// Primary projectile speed (world units / s) for leading shots;
    /// 0 = instant / auto-aimed (lasers, fields).
    pub shot_speed: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct GlobalTuning {
    pub aggression: f32,
    pub special_eagerness: f32,
    pub aim_jitter: f32,
    pub dodge: f32,
    pub retreat_threshold: f32,
}

#[derive(Resource, Clone, Debug)]
pub struct AiProfiles {
    /// False when `STARCON_AI_CLASSIC` is set: Hard flies the old generic
    /// scripted AI (for A/B comparisons).
    pub enabled: bool,
    pub global: GlobalTuning,
    plans: HashMap<ShipClass, ShipPlan>,
}

/// SC2 `.ini` distance units -> world units.
const fn r(sc2: f32) -> f32 {
    sc2 * SC2_RANGE_SCALE
}
/// SC2 `.ini` velocity units -> world units / s.
const fn v(sc2: f32) -> f32 {
    sc2 * SC2_VEL_SCALE
}

/// The default game plan for each SC1 / SC2 ship; `None` = no plan (the
/// generic scripted AI flies it).
fn default_plan(class: ShipClass) -> Option<ShipPlan> {
    use ShipClass as C;
    use SpecialRule as S;
    use Style::*;
    let p = |range, style, special, special_range, shot_speed| {
        Some(ShipPlan { range, style, special, special_range, shot_speed })
    };
    match class {
        // Earthling Cruiser: slow, clumsy, but its homing nukes reach
        // across the arena and the point-defence laser eats shots. Stay
        // far away, keep launching, let the laser handle what comes in.
        C::Earcr => p(1100.0, Kite, S::Defend, 180.0, v(80.0)),
        // Kitamura Variable: hold off and shoot; `Bustr::ai_switches` picks
        // the weapon.
        C::Bustr => p(380.0, Kite, S::Never, 0.0, 950.0),
        // Hasegawa Dervish: stay close; `Hadrv::ai_moves` does the dodging.
        C::Hadrv => p(260.0, Hold, S::Never, 0.0, 860.0),
        // Spathi: the dedicated run-and-B.U.T.T. loop in `ai.rs` flies it.
        C::Spael => p(320.0, Hold, S::Ini, 0.0, v(96.0)),
        // Yehat: twin forward cannons and a shield that blocks anything.
        // A brawler: get in close and shield whatever comes back.
        C::Yehte => p(260.0, Rush, S::Defend, 0.0, v(80.0)),
        // Umgah: the antimatter cone only reaches ~ 300 wu but shreds;
        // the retro-zip special throws it backwards fast. Close in, and
        // zip backwards onto a target that's behind us.
        C::Umgdr => p(150.0, Rush, S::Rear, 700.0, 0.0),
        // Ur-Quan: fusion blasts hit hard at mid range and the fighters
        // chase anything. Hold mid range, launch fighters when the
        // target is reachable, don't let brawlers inside.
        C::Kzedr => p(650.0, Kite, S::InRange, 1100.0, v(80.0)),
        // Mycon: slow homing plasmoids that grow as they fly, and crew
        // regeneration for a full battery. Sit far back, keep lobbing,
        // regenerate when hurt.
        C::Mycpo => p(900.0, Kite, S::Heal, 0.0, v(35.0)),
        // Shofixti: tiny darts and the Glory Device. Dive in; the
        // device is the last resort when the target is right there.
        C::Shosc => p(120.0, Rush, S::Ini, 0.0, v(96.0)),
        // Arilou: auto-aiming short laser, inertialess, teleports out of
        // trouble. Stay just inside laser range and blink on danger.
        C::Arisk => p(170.0, Rush, S::Defend, 0.0, 0.0),
        // Androsynth: slow, bouncing acid bubbles; Blazer comet form to
        // ram. Hold mid range spamming bubbles; the mode switch in
        // `ai.rs` handles Blazer when close.
        C::Andgu => p(450.0, Hold, S::Ini, 0.0, v(24.0)),
        // Chenjesu: crystal that shatters on release, DOGI drones that
        // drain the target's battery. Long-range sniper with escorts:
        // keep away, launch DOGIs whenever the target is in reach.
        C::Chebr => p(650.0, Kite, S::InRange, 1000.0, v(64.0)),
        // Ilwrath: point-blank flamethrower plus cloak. Close in and
        // burn; the `.ini` chain cloaks when shot at or hurt.
        C::Ilwav => p(90.0, Rush, S::Ini, 0.0, v(28.0)),
        // Mmrnmhrm: X-form lasers up close, Y-form missiles and speed.
        // The form switch in `ai.rs` picks by range.
        C::Mmrxf => p(300.0, Hold, S::Ini, 0.0, 0.0),
        // Syreen: fast, so-so gun, Siren song pulls enemy crew out into
        // space. Hold mid range and sing when the target is in reach.
        C::Syrpe => p(420.0, Hold, S::InRange, 500.0, v(120.0)),
        // VUX: long laser, slow ship, limpets slow the target. Let the
        // target come, limpet it on the way in, never chase far.
        C::Vuxin => p(320.0, Hold, S::InRange, 700.0, 0.0),
        // Pkunk: very fast and nimble, three-way short spread; insults
        // recharge the battery. Swarm in close, insult when dry.
        C::Pkufu => p(150.0, Rush, S::Recharge, 400.0, v(96.0)),
        // Thraddash: long gun, afterburner leaves a burning trail. Kite
        // far out with the afterburner so chasers fly through the
        // flames (900 beat 650 in A/B games against the league policy).
        C::Thrto => p(900.0, Kite, S::Burn, 0.0, v(120.0)),
        // Supox: forward gun and lateral / reverse thrust. Back-pedal
        // while shooting and sidestep incoming shots.
        C::Supbl => p(420.0, Kite, S::Strafe, 0.0, v(120.0)),
        // Kohr-Ah: spinning blades that hang in space, FRIED ring of
        // fire wipes everything close. Hold mid range, ring only when
        // the target (or its swarm) is close.
        C::Kohma => p(450.0, Hold, S::InRange, 260.0, v(64.0)),
        // Druuge: arena-long mass driver with heavy recoil, furnace
        // burns crew for battery. Snipe from far, never get close.
        C::Druma => p(1000.0, Kite, S::Recharge, 500.0, v(120.0)),
        // Utwig: six forward guns, shield turns hits into battery.
        // Charge in and shield what comes back.
        C::Utwju => p(300.0, Rush, S::Defend, 0.0, v(120.0)),
        // Zoq-Fot-Pik: feeble spit, deadly tongue. Get right on top.
        C::Zfpst => p(80.0, Rush, S::InRange, r(2.4), v(120.0)),
        // Orz: turret + marines; `ai.rs` has a dedicated loop.
        C::Orzne => p(450.0, Hold, S::Ini, 0.0, v(120.0)),
        // Slylandro: lightning that seeks the target at short range,
        // harvests wreckage for battery. Very fast; dart in and out.
        C::Slypr => p(200.0, Rush, S::Ini, 0.0, 0.0),
        // Chmmr: strong short laser, tractor beam pulls the target in,
        // ZapSats guard it. Hold just inside laser range and tractor a
        // target that keeps its distance.
        C::Chmav => p(320.0, Hold, S::OutOfRange, 420.0, 0.0),
        // Melnorme: charged blaster (bigger the longer it's held) and a
        // confusion pulse. Hold at blaster range and confuse anything
        // that closes (holding beat kiting in A/B games).
        C::Meltr => p(550.0, Hold, S::InRange, 450.0, v(112.0)),
        _ => None,
    }
}

impl AiProfiles {
    pub fn plan(&self, class: ShipClass) -> Option<ShipPlan> {
        self.plans.get(&class).copied()
    }

    fn defaults() -> Self {
        let plans = crate::ship::ALL_CLASSES
            .iter()
            .filter_map(|&c| default_plan(c).map(|p| (c, p)))
            .collect();
        AiProfiles {
            enabled: true,
            global: GlobalTuning {
                aggression: 1.0,
                special_eagerness: 1.5,
                aim_jitter: 0.0,
                dodge: 1.0,
                retreat_threshold: 0.2,
            },
            plans,
        }
    }

    /// The built-in defaults, identical on every machine (used online).
    pub fn builtin() -> &'static AiProfiles {
        static B: std::sync::OnceLock<AiProfiles> = std::sync::OnceLock::new();
        B.get_or_init(Self::defaults)
    }

    /// Defaults, overridden by the tuning file if there is one (native).
    pub fn load() -> Self {
        let mut me = Self::defaults();
        #[cfg(not(target_arch = "wasm32"))]
        {
            if std::env::var("STARCON_AI_CLASSIC").is_ok() {
                me.enabled = false;
                return me;
            }
            let path = std::env::var("STARCON_AI_TUNING").unwrap_or_else(|_| "assets/ai/tuning.ini".into());
            match ini::Ini::load_from_file(&path) {
                Ok(ini) => {
                    me.apply(&ini);
                    info!("AI tuning loaded from {path}");
                }
                Err(e) if std::env::var("STARCON_AI_TUNING").is_ok() => warn!("AI tuning {path}: {e}"),
                Err(_) => {}
            }
        }
        me
    }

    fn apply(&mut self, ini: &ini::Ini) {
        // Values may carry a trailing `; comment`.
        let get = |sec: &ini::Properties, k: &str| sec.get(k).map(|x| x.split(';').next().unwrap_or("").trim().to_string());
        let f = |sec: &ini::Properties, k: &str| get(sec, k).and_then(|x| x.parse::<f32>().ok());
        for (name, sec) in ini.iter() {
            let Some(name) = name else { continue };
            if name.eq_ignore_ascii_case("all") {
                let g = &mut self.global;
                g.aggression = f(sec, "aggression").unwrap_or(g.aggression).max(0.05);
                g.special_eagerness = f(sec, "special_eagerness").unwrap_or(g.special_eagerness).max(0.05);
                g.aim_jitter = f(sec, "aim_jitter").unwrap_or(g.aim_jitter);
                g.dodge = f(sec, "dodge").unwrap_or(g.dodge);
                g.retreat_threshold = f(sec, "retreat_threshold").unwrap_or(g.retreat_threshold);
                continue;
            }
            let Some(class) = crate::ship::ALL_CLASSES.iter().copied().find(|c| c.code().eq_ignore_ascii_case(name))
            else {
                warn!("AI tuning: unknown ship code [{name}]");
                continue;
            };
            let mut plan = self.plans.get(&class).copied().unwrap_or(ShipPlan {
                range: 380.0,
                style: Style::Hold,
                special: SpecialRule::Ini,
                special_range: 0.0,
                shot_speed: 1100.0,
            });
            plan.range = f(sec, "range").unwrap_or(plan.range);
            plan.special_range = f(sec, "special_range").unwrap_or(plan.special_range);
            plan.shot_speed = f(sec, "shot_speed").unwrap_or(plan.shot_speed);
            if let Some(s) = get(sec, "style") {
                match s.to_ascii_lowercase().as_str() {
                    "kite" => plan.style = Style::Kite,
                    "hold" => plan.style = Style::Hold,
                    "rush" => plan.style = Style::Rush,
                    _ => warn!("AI tuning [{name}]: style {s:?} (want kite / hold / rush)"),
                }
            }
            if let Some(s) = get(sec, "special") {
                match SpecialRule::parse(&s) {
                    Some(rule) => plan.special = rule,
                    None => warn!("AI tuning [{name}]: special {s:?} not known"),
                }
            }
            self.plans.insert(class, plan);
        }
    }
}
