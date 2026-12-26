# Starcon

A fan-made space melee in the spirit of Star Control 2's Super Melee and its fan sequel
[Star Control: TimeWarp / TW-Light](https://sourceforge.net/projects/timewarp/), rebuilt
from scratch in **Rust + Bevy 0.18 + Avian2d**, with **rollback netcode** for online play.
It runs natively and in the browser.

**Play it:** <https://johngcarlsson-usc.github.io/starcon/>

Contributors (human or AI): start with **[CLAUDE.md](CLAUDE.md)**. More notes are in
[`docs/`](docs/).

## Features

### Ships

- **156 ships**: three made for this game, the Sigma Gateway (portal gun), the Kitamura Variable (nine weapons on one gun) and the Hasegawa Dervish (an acrobat that dodges by flips and rolls), and 153 ported weapon by weapon from the TW-Light 0.5 C++ source and its `.ini` stat
  sheets (vendored in `reference/tw-light/`):
  - the 25 Star Control 1 and 2 races;
  - the Star Control 3 ships (Daktaklakpak, Ploxis, K'tang, Vyro-Ingo, Exquivan, Doog,
    Clairconctlar, Xchagger, Harika/Yorn, Lk, Owa), plus the Herald Eradicator;
  - over a hundred TimeWarp and TW-Light fan ships (Tau, GeomanNL, orz & Launchpad and many
    other authors), among them the Rogue Squadron microfighter swarm.
- The ship selector groups ships by origin (Star Control, Star Control II, Star Control 3,
  TimeWarp, TW-Light, Starcon Originals) and splits the big fan lists by author. Each card shows art, cost, stat
  bars and what the weapons do.
- **HD or Classic art:** 154 ships have re-rendered HD rotation sets; the original sprites are
  one setting away. Art never changes hitboxes.
- Canon-faithful physics: TW-Light rates, battery and recharge, thrust, gravity whips,
  elastic collisions, shot relativity, shots that collide with and trade armour against shots.
  An Arena setting picks the original TW-Light map (default) or a larger one.

### Modes

| Menu | Modes |
|---|---|
| Local | Versus (2 players, one keyboard), Hotseat 3P and 4P free-for-all, Fleet Melee, Boss Co-op, Heist Co-op |
| Versus AI | Duel, Fleet Melee vs an AI fleet of equal points, Ship Tour (every ship in turn vs random AI), Free-for-all vs three AI, Boss Test, Heist Solo |
| Online | Quick Match (2-4 players: 1v1 or 3-4 player free-for-all, AI can fill slots), Fleet Melee, Heist Co-op |

- **Fleet Melee:** build a fleet in the team builder; at the start of the match each player
  with more than one ship picks the opening ship (Super Melee style), then the next ship when
  one dies. Online, you never see the other player's fleet.
- **Online:** rollback netcode (GGRS) over WebRTC. Every peer simulates; only inputs travel.
  Private rooms via invite links (`?room=CODE&join=1`).
- **Boss Co-op:** players team up against a multi-part capital ship, with power-ups and a
  radar.
- **Heist Co-op ("Starbase Vault"):** a three-stage co-op mission (slice a tripwire conduit,
  crack the armoured Warden turret, haul the payload out under fire). Local or online, any
  ships, no friendly fire. See [docs/coop-missions.md](docs/coop-missions.md).

### Hyper combos

Every Star Control 1 and 2 ship (plus the Alary battle cruiser) has a **hyper combo**: hold
the chord (Left + Right + Back) and time freezes, the camera dives onto the ship, the captain's
portrait and voice fire, then the ship unleashes its signature move: the Ur-Quan fusion column,
the Shofixti Glory comet that shatters the planet, the Zoq-Fot-Pik tongue that swallows the
enemy, the Thraddash ring of fire, and more. Combos work online. Ships without their own combo
use the Arilou blade. See [docs/HYPER_COMBOS.md](docs/HYPER_COMBOS.md).

### AI

Computer captains on **Easy**, **Medium** (about the original default), **Hard**, or
**Trained**: ships with a reinforcement-learning policy fly it (currently Spathi, Arilou and
Ur-Quan), and the rest play on Hard. See [docs/AI_TRAINING.md](docs/AI_TRAINING.md).

## Controls

Default keys (rebind under **Key bindings** in the menu):

| Action | Player 1 | Player 2 | Player 3 | Player 4 |
|---|---|---|---|---|
| Turn left / right | `←` `→` | `A` `D` | `J` `L` | `Num4` `Num6` |
| Thrust | `↑` | `W` | `I` | `Num8` |
| Fire | `/` | `Z` | `N` | `Num0` |
| Special | `.` | `Left Shift` | `M` | `NumEnter` |
| Hyper combo (hold together) | `←` + `→` + `↓` | `A` + `D` + `S` | `J` + `L` + `K` | `Num4` + `Num6` + `Num2` |

Online play uses the Player 1 keys. Phones and tablets get on-screen controls at the first touch; a light push on the stick turns the ship, a full push flies. Other steering styles (Fly, Aim stick, Stick + GO, Twin stick, Follow finger, Tilt, Turn stick) are under Set > Touch controls. Holding FIRE without steering turns the ship toward the nearest enemy (Aim help, in the same menu).

Other keys: `R` rematch / ready between rounds, `Tab` cycle your ship between rounds, `M` cycle
steering, `C` camera auto-follow / manual (mouse wheel zooms toward the cursor, right or middle
drag pans), `F3` collider overlay, `F2` effects panel, `Esc` leave / back.

## Settings

On the title screen (hover a chip for an explanation) and in the in-match gear panel:

- **Steering:** Inertial (default: momentum turning, impacts spin you), Classic (canon 64-step
  turning, no spin), or per-ship.
- **AI:** Easy, Medium, Hard, Trained.
- **Ship art:** HD or Classic.
- **Arena:** Original (TW-Light map, default) or Large.
- **Touch controls** on or off, touch **steering** and **Aim help**, and **Key bindings**.

Online, players only meet others with the same Arena and Steering settings.

## Build and run

Native:

```sh
cargo run --release
```

On Linux, Bevy needs the usual ALSA and udev development packages. The first build takes
several minutes.

Browser (wasm):

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version <the wasm-bindgen version in Cargo.lock>
tools/netharness/build.sh --release        # writes target/netharness-dist/
npx http-server target/netharness-dist     # or any static file server
```

Tests: `cargo test`, plus the browser harnesses in `tools/netharness/` (ship tests, rollback
SyncTest, two-browser netplay). See [CLAUDE.md](CLAUDE.md#3-testing-and-verification).

Pushes to the deploy branches build the wasm bundle and publish it to GitHub Pages
(`.github/workflows/web.yml`).

## Documentation

| | |
|---|---|
| [CLAUDE.md](CLAUDE.md) | Contributor guide: architecture, determinism rules, testing, workflow |
| [docs/HYPER_COMBOS.md](docs/HYPER_COMBOS.md) | Hyper combos: system, catalogue, planned work |
| [docs/EXTENSIBILITY.md](docs/EXTENSIBILITY.md) | Adding ships, abilities and mechanics |
| [docs/PARITY_AUDIT.md](docs/PARITY_AUDIT.md) | Canon parity audit and owner decisions |
| [docs/AI_TRAINING.md](docs/AI_TRAINING.md) | RL training and the Trained AI |
| [docs/coop-missions.md](docs/coop-missions.md) | Heist mission design |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Status and next steps |

## Credits and license

Ship data, sprites and sounds come from TW-Light / TimeWarp and their many contributors;
Star Control is the work of Toys for Bob. This is a non-commercial fan project.
GPLv2-or-later, inherited from TW-Light.
