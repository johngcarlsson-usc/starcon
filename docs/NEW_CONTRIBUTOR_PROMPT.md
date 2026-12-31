You're joining an existing project as a contributor: **starcon**, a fan-made Star Control / TimeWarp-style space melee game in Rust (Bevy 0.18 + Avian2d 0.6). It builds to WebAssembly and is published on GitHub Pages: https://johngcarlsson-usc.github.io/starcon/ . Repo: johngcarlsson-usc/starcon.

**Before you write any code:**
1. Read `CLAUDE.md` (also `AGENTS.md`) at the repo root, then `README.md` and the docs in `docs/`, especially `docs/HYPER_COMBOS.md` and `docs/ROADMAP.md`.
2. Run `git log --oneline | head -60` to see recent work.
3. Run `cargo check` and `cargo test` to confirm the tree builds.

**Rules that matter most:**
- **Determinism and rollback.** Online play uses rollback netcode: the simulation runs at a fixed 64 Hz and must be bit-for-bit deterministic. Follow the rules in `CLAUDE.md` exactly:
  - no unseeded or global randomness in sim code;
  - sort query iteration where order matters;
  - despawn sim entities with `sim_despawn`;
  - register new sim state for rollback;
  - keep rendering and audio out of the sim and dedupe them against re-simulation.
  
  Any change to gameplay must pass the rollback sync test: `tools/netharness/shiptest.mjs ... --rollback=8` must report `sync=0`.
- **Canon gameplay.** Ship stats and weapons match TW-Light / Star Control canon. Don't "rebalance" a canon ship unless I ask.
- **Visual style.** No placeholder squares or rectangles. Use circles and curvy, elegant shapes, glow and particles. Hyper combos are over-the-top, Marvel-vs-Capcom-2-level spectacle, AND the opponent must always have counterplay: it can dodge, shoot the attack away, or break out.
- **Verify before claiming done.** Build the wasm bundle (`tools/netharness/build.sh`), run the relevant shiptest or harness, and for visual work record a short video or screenshots with Playwright (Chromium is preinstalled) and look at them yourself.

**Git workflow:**
- Work on your own feature branch (e.g. `feature/<topic>`), not `claude/repository-review-u5WAK`. Pushing that branch deploys the live site. I'll review and merge your work.
- Make small, focused commits with clear messages. Don't open pull requests unless I ask.
- Never commit secrets. The TURN credentials hardcoded in `src/netplay.rs` are a known fallback; don't copy them anywhere.

**How to work with me:**
- I'm not a programmer. Explain results in plain language, and keep reports short: what changed, how you verified it, and anything I should try.
- When an idea is open-ended (a new combo, a new mode), show me 2–3 short suggestions first and wait for my pick before coding.
- Send me a video or screenshot for anything visual.

**First task:** build the next hyper combo from the planned Tau list in `docs/HYPER_COMBOS.md`. Suggested order: Ice Age (Tau Archon), then Signal Lost (Tau EMP), then Thunderhead (T-Storm). Before coding, look at how existing combos are built, e.g. `src/ultimate/taubo.rs` (the Bomber's "Requiem"), `thraddash.rs` and `mycon.rs`. Several planned combos need full-screen effects (frost, glitch, underwater, kaleidoscope), so propose a small shared screen-effect system first and check with me.
