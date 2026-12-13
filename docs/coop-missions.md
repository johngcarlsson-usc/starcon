# Co-op heist missions: design notes

Status: first prototype playable ("Starbase Vault", `src/heist.rs`). Play it from the main menu (Heist Co-op / Heist Solo) or go straight in with `?heist=<ship>,<ship>` on the game URL, e.g. `?heist=arisk,earcr`.

### What the prototype has
- **Station:** three bays, each holding a data core.
  - The west and east bays are open but watched by sweeping sentries. A relay outside each bay switches its sentry off for 22 s once you hold it for 3.5 s.
  - The centre bay is reached through a dog-leg tripwire tunnel (red walls). Its relay is outside the north wall, so one player holds it while another threads the tunnel.
- **Sight:** sentries see along cones that walls block, and the drawn cone is cut off at walls the same way.
- **Alarm:** being spotted, touching a tripwire, or shooting a sentry raises it. Sentries then fire at anything in sight, and interceptor drones launch from the station corners every 9 s.
- **Win and lose:** win with 3/3 cores and every surviving ship in the jump gate. Lose if every ship dies. The post-match line says "Clean job" if you were never detected.
- **Local play only** (solo or couch co-op), built on the boss mode's parts.
- **Test autopilot:** `?heist=arisk&heisttest=1` (clean run) and `heisttest=2` (get spotted) check the logic end to end from the log.

### Next steps
- Walls should block shots.
- The alarm should calm down after a while without a sighting ("searching").
- Damaged ships should be revivable or towable.
- Online co-op on rollback.
- More missions; tune numbers from playtests.

## Inspiration

Monaco: What's Yours Is Mine (2013):
- Missions are top-down heists with one main objective counted as N/N (steal 1/1, footage 3/3, masterpieces 9/9) plus optional coins.
- Characters each have one ability: locksmith, lookout, cleaner, mole, disguise, hacker, charm.
- Guards escalate from suspicious to alerted, and investigate your *last known position*.
- A downed player must be revived by teammates.
- Co-op emerges from splitting up: one lures a guard around a corner while another takes him out.

## Core principle: free ship choice, roles are discovered

Players pick **any** ships. No mission prescribes a roster. Working out which ships suit a mission is the strategy layer.

- Every mission must be beatable by several different team compositions, including "two brawlers going loud".
- Ship abilities that happen to fit (cloak, teleport, lure, boarding, fighters, speed) open cheaper or quieter routes. They must never be the only route.
- Design obstacles as **verbs**, not as ship keys. For example:
  - "Something must be in this zone while something else is over there."
  - "This turret must be facing away from the core when it's hit."
  - "This relay must be held for 5 s."

  Then many ships can satisfy each verb in different ways.
- Brief the mission up front: map, defenses and objectives. Teams plan and pick ships *after* seeing the brief. Ships could even be swapped between attempts.
- Give soft rewards for clever plays (a quiet bonus, a time bonus, salvage), not hard gates.

## Mission structure: quiet until loud

1. **Infiltrate.** This is optional stealth.
   - Sentry turrets have visible sensor cones.
   - Scanner beams cross corridors.
   - Relay nodes disable a sector's defenses when held or hacked.
2. **Objective.** Collect N/N data cores, rescue a captive ship, or crack a vault.
3. **Alarm.** Being spotted raises the alert level: reinforcements launch and lockdowns close shortcuts. Defenders investigate the last known position.
4. **Getaway.** Reach the jump point. Downed ships can be towed or revived.

## Obstacle: tripwire tunnels

Inspired by the NES Teenage Mutant Ninja Turtles dam level: timed bomb defusal through electrified seaweed that hurts on touch.
- Narrow tunnels inside a station or asteroid. **Touching a wall trips the alarm**: hatches open and defenders pour out. It may also cost hull.
- This suits starcon especially well, because inertial Star Control steering makes threading a corridor a real skill.
- It also feeds the free-choice principle:
  - nimble or inertialess ships (Arilou, Nissk) are good tunnel runners;
  - teleporters can skip a segment;
  - tough ships can shrug off the alarm and fight.
- Co-op angle: one player runs the tunnel while another waits outside to deal with what comes out, or holds a relay that turns a section's tripwires off for a few seconds.
- Optional pressure: a countdown, like the dam's bomb timer.

## First prototype: "Starbase Vault, Data Cores 3/3"

- Three sectors, each with a relay and a core. The station's defenses target whoever is most threatening (an aggro rule).
- Intended to work with any 2–3 ships. A few of the routes players might find:
  - lure the sentries away and slip in;
  - teleport past the walls;
  - board a turret;
  - or just go loud and fight out through the interceptors.

## Tech notes

- Turrets, sentries and the station are AI entities in the rollback sim, like the existing AI ship slots in online free-for-all. They need deterministic state and SimRand.
- Sensor cones and alert levels are rollback components.
