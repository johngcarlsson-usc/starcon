# Co-op heist missions: design notes

Status: playable prototype, "Starbase Vault" (`src/heist.rs`), local and online.
- **Local:** main menu, Heist Co-op (couch) or Heist Solo, or go straight in with `?heist=<ship>,<ship>` on the game URL, e.g. `?heist=yehte,earcr`.
- **Online:** main menu, Online, Heist Co-op. It runs on the same rollback netcode as versus. Invite link: `?mission=heist&room=CODE&join=1&humans=2`.

### The job: three different tasks, each unlocking the next
Version 1 had three bays that were all the same task (hold a relay, grab a core). Version 2 splits the heist into three jobs that each need a different skill:

1. **Slice (precision flying).**
   - The vault's power runs through a sealed junction room. The only way in is a narrow dog-leg conduit whose walls are tripwires.
   - Thread it without touching a wall, then hold the junction for 3 s.
   - That opens the vault door, plus a hatch out of the junction room.
2. **Crack the Warden (decoy and gunner).**
   - A heavy turret guards the vault. Its armoured front stops every shot; only hits on the reactor on its back count.
   - It turns slowly towards the *closest* ship it can see and fires when lined up.
   - So one player stays close to hold its attention while another shoots it in the back from further out.
   - A fast ship can do it solo by circling quicker than it turns.
3. **Haul (escort).**
   - With the Warden down, fly over the payload to take it in tow.
   - Lifting it always raises the alarm. The carrier is capped at a low speed, and every interceptor goes for it.
   - Escorts clear the way to the jump gate. If the carrier dies, the payload drops and anyone can pick it up.

Around all three, **quiet until loud**:
- Two sentries in the wings sweep the courtyard; cover pillars cast shadows in their cones.
- Being seen, touching a tripwire or shooting a sentry raises the alarm early. Sentries then shoot what they can see and interceptor drones launch every few seconds while you're still working.
- **Win** by getting the payload into the jump gate. **Lose** if every ship dies.

**Walls** block ships, sight lines and shots (player fire and station fire alike). Drones slide along walls instead of flying through them.
- A ship that hits a station wall gets a firm but damped bounce, and the wall never changes its heading or spin (the contact impulse carries no torque), so brushing a wall under Inertial steering doesn't send you tumbling.

**No friendly fire.** Heist and boss are co-op matches: `ship::hostile()` treats no two player slots as enemies, so no weapon, area effect, homing shot, sub-entity or hyper combo hurts or targets a teammate, and player shots pass through teammates' shots. New weapons must use `hostile()` and `ship::projectile_layers()` to keep this true.

**Ship choice stays free.** Nimble ships suit the conduit, tough ships suit decoying the Warden, and fast ships suit escort or soloing the Warden. Teleporters can skip the conduit.

### Tests
- `?heist=yehte&heisttest=1` flies the whole job on autopilot: slice, circle and kill the Warden, tow the payload out.
- `heisttest=2` gets spotted.
- `heisttest=3` fires at the Warden's front and checks the armour stops it.
- `tools/netharness/detcheck.mjs --detheist=1 --heisttest=1 --detrollback=8` runs the mission under SyncTest.
- `tools/netharness/run.mjs --heist=1 --heisttest=1` plays it online between two browsers.

### Next steps
- The alarm should calm down after a while without a sighting ("searching").
- Damaged ships should be revivable.
- Hitscan beams (a few ships' lasers) still ignore walls; only projectiles are blocked.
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

## Version 1 (superseded): "Starbase Vault, Data Cores 3/3"

- Three sectors, each with a relay and a core. The station's defenses target whoever is most threatening (an aggro rule).
- Intended to work with any 2–3 ships. A few of the routes players might find:
  - lure the sentries away and slip in;
  - teleport past the walls;
  - board a turret;
  - or just go loud and fight out through the interceptors.

## Tech notes

- Turrets, sentries and the station are AI entities in the rollback sim, like the existing AI ship slots in online free-for-all. They need deterministic state and SimRand.
- Sensor cones and alert levels are rollback components.
