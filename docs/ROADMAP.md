# Roadmap

Status as of December 2026. The original milestone plan (M0-M7) is complete or superseded;
it is summarised at the end.

## Where things stand

- **Roster:** all 153 TW-Light 0.5 ships are playable, plus three ships made for this game, the Sigma Gateway (portal gun), the Kitamura Variable (nine weapons) and the Hasegawa Dervish (acrobatic dodges): the 25 Star Control 1/2 ships, the Star
  Control 3 ships and the TimeWarp / TW-Light fan ships (`src/twl/b1.rs`-`b11.rs`, `src/sc3.rs`,
  the rest in `src/ship.rs`). 154 have HD art.
- **Canon parity:** a full audit against the C++ source is in `docs/PARITY_AUDIT.md`. The engine
  phases (rates, battery, thrust, turning, collisions, gravity, shot relativity, shot-vs-shot
  armour) are done, with owner-approved exceptions listed there. Per-ship fixes continue.
- **Modes:** local versus and 3-4 player hotseat, fleet melee with the in-match opening pick,
  versus AI (duel, fleet, free-for-all, Ship Tour), boss co-op, heist co-op, and online quick
  match / fleet melee / heist over rollback netcode (GGRS + WebRTC).
- **Netcode:** rollback is the default online mode, verified by SyncTest and the two-browser
  harness (`tools/netharness/`). The older host-authoritative snapshot mode remains behind
  `?net=host`.
- **Hyper combos** now cover the SC1/SC2 roster, the Alary and all 14 Tau ships.
  See `docs/HYPER_COMBOS.md` for each attack and its counterplay.
  The other ships use the Arilou blade. See `docs/HYPER_COMBOS.md`.
- **AI:** scripted pilots (Easy / Medium / Hard) and a Trained tier flown by RL policies
  (`docs/AI_TRAINING.md`).
- **Presentation:** splash, themed menus, grouped ship selector, HD/Classic art, explosion
  styles, particle effects, touch controls, key rebinding.

## Next

- **Hyper combos** for the remaining fan ships and SC3 ships.
- **Counterplay pass on older combos:** the Chmmr swarm plays out entirely in frozen time.
- **Parity Phase 3:** remaining per-ship differences in `docs/PARITY_AUDIT.md` (mass-0 ships
  passing through bodies, per-call relativity in the sc3/twl ports, open ship items).
- **Trained AI:** more policies (one per ship, then a league), difficulty tiers, human-like
  reaction delay (`docs/AI_TRAINING.md` "Next steps").
- **Heist:** alarm cool-down, revivable ships, walls that stop hitscan beams, more missions
  (`docs/coop-missions.md`).
- **Boss co-op online** (local only today).
- **Split screen** for local play (`src/splitscreen.rs`, work in progress).

## Speculative: exotic mechanics

The architecture leaves room for these (see `docs/EXTENSIBILITY.md` and `src/timeflow.rs`):
time bubbles (per-region slow zones), time rewind from the rollback snapshot ring, wormholes,
tether and chain weapons (Avian joints), per-ship subjective time.

## Non-goals (for now)

- Adventure / exploration mode: the game stays melee-first.
- Mod loading or a plugin API (the `.ini` data loading is the foundation).
- Spectator mode.

## History: the original milestones

| Milestone | Outcome |
|---|---|
| M0 Scaffold, M2 sprite extraction | Done: assets salvaged, `extract_dat` converts the legacy `.dat` archives |
| M1 Local 1v1 | Done |
| M3 Class behaviour | Done: every special implemented through `ability.rs` and the per-batch modules |
| M4 Rollback netplay | Done after a detour: GGRS was dropped for a host-authoritative model (`NETCODE_REFACTOR.md`), then rollback was rebuilt on a custom snapshot core (`src/rollback.rs`) and became the default |
| M5 Fleet selection | Done: fleet melee, team builder, reinforcements |
| M6 Fan ships | Done: all TW-Light fan ships ported |
| M7 Polish | Mostly done: audio, menus, wasm deploy to GitHub Pages, effects |
