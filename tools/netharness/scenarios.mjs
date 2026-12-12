// Per-ship ship-test scenarios and expectations, used by shiptest.mjs.
//
// The default test parks the ship 320 units from a passive target and
// holds fire, pulses special, then holds both. That doesn't exercise
// every ship: melee and ramming ships need to close in, some weapons fire
// astern or broadside, some need asteroids, a full battery, or the turn
// keys. Each entry here customises the setup (passed to the game as
// `stopt=`; see ShipTestOpts in src/detcheck.rs) and states what must
// happen for the ship to count as working.
//
// Entry: { opt, target, expect, note }  or an array of them (run each;
// the label is `code#i`).
//   opt     stopt string: d=N, ang=DEG, tang=DEG, thrust=P, turn=P, ast=N,
//           refill, pulse   (P = fire+special+both | all)
//   target  target ship code (default earcr; kzedr is big and wide)
//   expect  { fire|special|both|any: [check, ...] }, checks:
//           dmg     target lost crew          batt   battery was spent
//           shots   projectiles in flight     moved  ship moved > 40
//           tmoved  target moved > 40         crew-  own crew went down
//           crew+   own crew went up          active batt || shots || dmg
//
// Ships without an entry use DEFAULT_EXPECT.

export const DEFAULT_EXPECT = { fire: ['active'], any: ['dmg'] };

export const SCENARIOS = {
  // ---- needs asteroids ----
  crapl: [
    { opt: 'ast=3,d=320,refill', expect: { fire: ['batt', 'dmg'] }, note: 'fire shatters a nearby rock into fragments' },
    { opt: 'ast=2,d=200,refill', expect: { special: ['batt'] }, note: 'special grabs a rock within 120 and steers it' },
  ],
  // ---- needs to thrust / close in ----
  jurcu: { opt: 'thrust=all,d=500', expect: { fire: ['batt'], any: ['dmg'] }, note: 'battery only charges while thrusting' },
  gerhe: { opt: 'thrust=all,d=300', expect: { any: ['dmg', 'moved'] }, note: 'ram to latch, fire smashes' },
  raame: { opt: 'thrust=fire+both,d=300,pulse', expect: { any: ['dmg'] }, note: 'ram with the drill spinning' },
  tulra: { opt: 'thrust=fire,d=200,pulse', expect: { fire: ['batt'], any: ['dmg'] }, note: 'wind the ram plate, slam on release' },
  // ---- short range: park close ----
  bahbu: { opt: 'd=80', expect: { fire: ['dmg'] }, note: 'free saw-blade spin, 80 range' },
  qlore: { opt: 'd=150', expect: { fire: ['batt', 'dmg'], special: ['batt'] }, note: 'point lasers 200 range' },
  conca: { opt: 'd=90', expect: { fire: ['dmg'] } },
  dragr: { opt: 'd=150', expect: { fire: ['dmg'] } },
  ducla: { opt: 'd=70', expect: { fire: ['batt'], any: ['dmg'] } },
  ilwsp: { opt: 'd=120', expect: { fire: ['dmg'] } },
  moisp: { opt: 'd=200', expect: { fire: ['dmg'], special: ['batt'] } },
  phepa: { opt: 'd=70', expect: { fire: ['dmg'], special: ['batt'] } },
  plala: { opt: 'd=70', expect: { fire: ['dmg'] } },
  yevme: { opt: 'd=70,pulse', expect: { fire: ['batt'], any: ['dmg'] }, note: 'first press draws the saber, then slashes' },
  sefna: { opt: 'd=70', expect: { fire: ['dmg'] } },
  sefn2: { opt: 'd=60', expect: { any: ['dmg'] } },
  taubo: { opt: 'd=150,pulse', expect: { fire: ['batt'], any: ['dmg'] }, note: 'bomb arms on release, needs a target within 200' },
  tauda: { opt: 'd=150', expect: { fire: ['dmg'] }, note: 'beam is 180 long' },
  // ---- aim off the nose ----
  vuvji: { opt: 'ang=180,d=100', expect: { fire: ['dmg'] }, note: 'shotgun fires astern' },
  oliha: { opt: 'ang=180,d=300', expect: { fire: ['dmg'] }, note: 'at rest the arms shoot astern' },
  xilcr: { opt: 'ang=90,d=250', expect: { fire: ['dmg'] }, note: 'broadside missiles' },
  trige: { opt: 'turn=special+both', target: 'kzedr', expect: { any: ['dmg'] }, note: 'turret off the port side; swing it with special + turn' },
  // ---- wide / offset weapons: big target ----
  ayrbs: { target: 'kzedr', expect: { fire: ['dmg'] } },
  ktesa: { target: 'kzedr', expect: { fire: ['dmg'] } },
  staba: { target: 'kzedr', expect: { fire: ['dmg'] } },
  zeksh: { opt: 'refill', target: 'kzedr', expect: { fire: ['dmg'], special: ['batt', 'dmg'] }, note: 'special needs all 24 battery' },
  // ---- needs a charge / full battery ----
  telno: { opt: 'refill', expect: { special: ['batt'], both: ['dmg'] }, note: 'fire spends a shield level built by special' },
  quawr: { opt: 'refill', expect: { fire: ['dmg'], special: ['batt'] }, note: 'special needs a full battery' },
  // ---- utility ships whose job isn't damage ----
  choex: { opt: 'd=200', expect: { fire: ['batt', 'tmoved'] }, note: 'tractor drill reels the target in' },
};
