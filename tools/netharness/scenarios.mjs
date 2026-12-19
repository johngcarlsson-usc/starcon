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
//   opt     stopt string: d=N, dx=N, ang=DEG, tang=DEG, thrust=P, turn=P,
//           turnr=P, skip=P, ast=N, refill, pulse   (P = fire+special+both | all)
//   target  target ship code (default earcr; kzedr is big and wide)
//   expect  { fire|special|both|any|all: [check, ...] }  (any = some phase
//           passes; all = measured over the whole run, rests included),
//           checks:
//           dmg     target lost crew          batt   battery was spent
//           shots   projectiles in flight     moved  ship moved > 40
//           tmoved  target moved > 40         crew-  own crew went down
//           crew+   own crew went up          active batt || shots || dmg
//           spawn   new sim entities appeared (mines, decoys, illusions)
//           unharmed  target crew unchanged
//
// Ships without an entry use DEFAULT_EXPECT.

export const DEFAULT_EXPECT = { fire: ['active'], any: ['dmg'] };

export const SCENARIOS = {
  // Mass Hysteria. The eclipse is render-only. The normal song wave
  // still takes at most eight crew and the pods can each hit once.
  syrpe: [
    { opt: 'ult=40,nosp,skip=all,d=340', expect: { all: ['hysteria'] }, note: 'crew leave and return as homing pods' },
    { opt: 'ult=40,nosp,skip=all,d=810', expect: { all: ['unharmed'] }, note: 'the eclipse cannot extend song range' },
  ],
  // Armada. No normal torpedoes during the station attack.
  taumc: [
    { expect: DEFAULT_EXPECT, note: 'ordinary torpedoes and turret' },
    { opt: 'ult=40,nosp,skip=all,d=490', expect: { all: ['armada'] }, note: 'three eight-missile salvos overlap for twelve damage' },
    { opt: 'ult=40,nosp,skip=all,d=490,dx=80,ast=1', expect: { all: ['cover','unharmed'] }, note: 'a rock blocks all three locks' },
    { opt: 'ult=40,nosp,skip=all,d=490,tfire', expect: { all: ['defend'] }, note: 'shoot down incoming missiles' },
    { opt: 'ult=40,nosp,skip=all,d=420,tthrust,tang=90', expect: { fire: ['tmoved','evadeSalvo'] }, note: 'evade committed salvos' },
  ],
  // Hellmouth. Keep the Fiend's guns quiet to measure the bite alone.
  taufi: [
    { expect: DEFAULT_EXPECT, note: 'ordinary Fiend fire and special' },
    { opt: 'ult=40,nosp,skip=all,d=510', expect: { all: ['hellBite','tmoved'] }, note: 'hands pull the target in for one bite' },
    { opt: 'ult=40,nosp,skip=all,d=510,tthrust,tang=180', expect: { fire: ['tmoved','released','unharmed'] }, note: 'outrun the grasp' },
    { opt: 'ult=40,nosp,skip=all,d=510,tfire', expect: { fire: ['released','unharmed'] }, note: 'shoot a palm to cancel the bite' },
  ],
  // Liquid Metal. Compare the same course with and without a shot.
  taume: [
    { expect: DEFAULT_EXPECT, note: 'ordinary Mercury guns and banking' },
    { opt: 'ult=40,nosp,skip=all', expect: { all: ['metalHit'] }, note: 'the spiral closes on a stationary target once' },
    { opt: 'ult=40,nosp,skip=all,tthrust,tang=180', expect: { fire: ['tmoved', 'unharmed'] }, note: 'escape through the open end' },
    { opt: 'ult=40,nosp,skip=all,tthrust,d=540', expect: { fire: ['tmoved', 'metalHit'] }, note: 'driving into the near wall costs ten crew' },
    { opt: 'ult=40,nosp,skip=all,tthrust,d=540,tfire', expect: { fire: ['tmoved', 'pierced', 'unharmed'] }, note: 'cut through the same wall and escape' },
  ],
  // Hall of Mirrors. Fire at the real Hunter in the final case.
  tauhu: [
    { expect: DEFAULT_EXPECT, note: 'ordinary laser darts and jumpspace' },
    { opt: 'ult=40,nosp,skip=all', expect: { all: ['mirrorHits'] }, note: 'three overlaps cost four crew each' },
    { opt: 'ult=40,nosp,skip=all,tthrust,tang=158', expect: { fire: ['tmoved', 'evadeHall'] }, note: 'fly through gaps between converging beams' },
    { opt: 'ult=40,nosp,skip=all,d=255,tfire', expect: { fire: ['crew-', 'breakHall', 'unharmed'] }, note: 'shoot the glint before the first volley' },
  ],
  // The Deep. Suppress both launchers to isolate the bite at tick ~294.
  taule: [
    { expect: DEFAULT_EXPECT, note: 'ordinary corrosive fire and homing missile' },
    { opt: 'ult=40,nosp,skip=all', expect: { all: ['oneBite'] }, note: 'staying inside costs exactly ten crew' },
    { opt: 'ult=40,nosp,skip=all,tthrust,tang=180', expect: { fire: ['tmoved', 'unharmed'] }, note: 'the ring stays behind when the target accelerates' },
  ],
  // Thunderhead. Check actual discharges separately from fuel-expiry damage.
  taust: [
    { expect: DEFAULT_EXPECT, note: 'ordinary latch missiles' },
    { opt: 'ult=40,d=280,nosp', expect: { fire: ['bolt', 'dmg'] }, note: 'slow missiles conduct' },
    { opt: 'ult=40,d=240,skip=all', expect: { special: ['bolt', 'dmg'] }, note: 'fast volley conducts' },
    { opt: 'ult=40,d=240,tfire,skip=all', expect: { all: ['broken', 'quiet'], special: ['dmg'] }, note: 'breaking the core stops bolts but leaves missile damage intact' },
    { opt: 'ult=40,d=820,tfire,nosp', expect: { all: ['intercept'] }, note: 'shoot down incoming rods' },
  ],
  // Signal Lost. Sample the target every 16 ticks. The full 144-tick
  // lockout spans nine samples. A neutral target should never be jammed.
  tauem: [
    { expect: DEFAULT_EXPECT, note: 'ordinary alternating bolts' },
    { opt: 'ult=40,nosp,skip=all', expect: { all: ['clear'] }, note: 'release before the pulse' },
    { opt: 'ult=40,nosp,skip=all,tfire,tang=90', expect: { all: ['jammed'] }, note: 'held fire is jammed' },
    { opt: 'ult=40,nosp,skip=all,ttap', expect: { all: ['recovered'] }, note: 'fresh taps restore controls early' },
  ],
  tauar: [
    { expect: DEFAULT_EXPECT, note: 'ordinary Crystal Storm' },
    { opt: 'ult=40,nosp,skip=all', expect: { fire: ['dmg'] }, note: 'Ice Age shatters a passive target' },
    { opt: 'ult=40,nosp,skip=all,tfire,tang=90', expect: { all: ['unharmed'] }, note: 'holding fire cracks the ice before the burst' },
    { opt: 'ult=40,nosp,skip=all,d=1200', expect: { all: ['unharmed'] }, note: 'outside the sweep' },
  ],
  // ---- needs asteroids ----
  crapl: [
    { opt: 'ast=3,d=320,refill', expect: { fire: ['batt', 'dmg'] }, note: 'fire shatters a nearby rock into fragments' },
    { opt: 'ast=2,d=200,refill,skip=fire+both', expect: { special: ['batt'], all: ['dmg'] }, note: 'special grabs a rock within 120 and steers it into the target' },
  ],
  // ---- needs to thrust / close in ----
  jurcu: { opt: 'thrust=all,d=500', expect: { fire: ['batt'], any: ['dmg'] }, note: 'battery only charges while thrusting' },
  gerhe: { opt: 'thrust=all,d=300', expect: { any: ['dmg', 'moved'] }, note: 'ram to latch, fire smashes' },
  raame: { opt: 'thrust=fire+both,d=300,pulse', expect: { any: ['dmg'] }, note: 'ram with the drill spinning' },
  tulra: { opt: 'thrust=fire,d=200,pulse', expect: { fire: ['batt'], any: ['dmg'] }, note: 'wind the ram plate, slam on release' },
  // ---- short range: park close ----
  ilwav: { opt: 'd=140', expect: { fire: ['dmg'] }, note: 'hellfire burns out ~200 out' },
  pkufu: { opt: 'd=140', expect: { fire: ['dmg'] }, note: 'short triple spray' },
  arkpi: [
    { opt: 'd=70', expect: { fire: ['dmg'] }, note: 'pincers snap shut 80 ahead of the hull' },
    { opt: 'd=300,skip=fire+both,holdsp,turn=special', expect: { special: ['batt', 'moved'] }, note: 'scuttle: held special strafes on the turn keys, 1 battery / 300 ms' },
  ],
  kolfl: [
    { opt: 'thrust=all,d=300', expect: { fire: ['batt'], any: ['dmg'] }, note: 'flamers burn nose and tail; ram the target nose first' },
    { opt: 'd=300,skip=fire+both,holdsp', expect: { special: ['batt'] }, note: 'held drag field costs 1 battery / 300 ms' },
  ],
  dajem: [
    { expect: { fire: ['batt', 'dmg'] }, note: 'four-muzzle torpedoes' },
    { opt: 'ang=180,d=150,skip=fire+both', expect: { special: ['dmg'] }, note: 'tail on: the sanctuary drops 40 astern, towards the target; its tendril lasers light up one by one (the hull itself blocks those aimed past it)' },
  ],
  vyrin: { opt: 'thrust=fire+both,d=200', expect: { any: ['dmg'] }, note: 'contact shield: ram with fire held' },
  dakvi: { opt: 'thrust=fire+both,d=200', expect: { any: ['dmg'] }, note: 'ram with the drill spinning to latch' },
  // ---- fires backward: turn tail ----
  vezba: [
    { opt: 'd=250', expect: { fire: ['dmg'] }, note: 'missiles launch astern, loop 183 deg and converge ahead' },
    { opt: 'd=250,tfire,skip=fire+both', expect: { special: ['batt'] }, note: 'the target shoots the nose bulkhead, the special repairs it (no battery while undamaged)' },
  ],
  koapa: [
    { opt: 'd=320', expect: { fire: ['dmg'] }, note: 'missiles drop astern, ignite after 400 ms and burn forward past the hull' },
    { opt: 'd=320,skip=fire+both', expect: { special: ['batt', 'moved'] }, note: 'turbo: the whole battery buys 1.8 s each of forced thrust at speed 60' },
  ],
  yurpa: [
    { expect: { fire: ['batt', 'dmg'] }, note: 'unguided missile' },
    { opt: 'd=130,dx=60,skip=fire+both', expect: { special: ['batt', 'dmg'] }, note: 'ion cones ride ahead-left and ahead-right of the hull (a target dead ahead sits between them)' },
  ],
  glacr: [
    { expect: { fire: ['batt', 'dmg'] }, note: 'five-torpedo spread' },
    { opt: 'ang=180,d=150,skip=fire+both', expect: { special: ['batt', 'dmg'] }, note: 'short-range torpedo astern' },
  ],
  lyrwa: [
    { expect: { fire: ['batt', 'dmg'] }, note: 'centre bolt and two splayed side bolts' },
    { opt: 'd=95,skip=fire+both', expect: { special: ['batt', 'dmg'] }, note: 'the ring grows 2 per press and hurts the target it overlaps' },
  ],
  // ---- charge and release ----
  gahmo: [
    { expect: { fire: ['batt', 'dmg'], both: ['dmg'] }, note: 'held fire charges 10 battery/s and fires the homing plasma at full charge; with special held it fires the twin lasers instead' },
    { opt: 'skip=fire+both', expect: { special: ['batt'] }, note: 'special toggles the tractor beam, which grows to the target and locks on (no damage)' },
  ],
  sclfr: [
    { opt: 'd=120', expect: { fire: ['batt', 'dmg'] }, note: 'twin bolts, range 160, +-30 deg scatter' },
    { opt: 'ang=180,d=200,skip=fire', expect: { special: ['batt'], both: ['dmg'] }, note: 'tail on: special grows and powers the sting astern; fire + special shoots it backwards at the target' },
  ],
  ulzin: [
    { expect: { fire: ['batt', 'dmg'] }, note: 'missile slows what it hits' },
    { opt: 'skip=fire+both', expect: { special: ['batt', 'moved', 'dmg'] }, note: 'zoom: 300 ms spool, 600 ms at 1200 along the facing, ramming the target for 5' },
  ],
  alhdr: [
    { expect: { fire: ['batt', 'dmg'] }, note: 'torpedo plus the 14-laser muzzle flash' },
    { opt: 'd=60,dx=180,skip=fire+both,holdsp', expect: { special: ['batt', 'dmg'] }, note: 'held special sweeps the two rear lasers from astern round the beam to the bow (they splay outwards, so a target dead ahead is missed: canon AI uses it No_Front)' },
  ],
  hydcr: [
    { expect: { fire: ['batt', 'dmg'] }, note: 'five 1.25 s beams' },
    { opt: 'skip=fire+both', expect: { special: ['batt', 'crew-'], all: ['dmg'] }, note: 'escort fighters (1 crew each) fly out and laser the target' },
  ],
  bahbu: { opt: 'd=80', expect: { fire: ['dmg'] }, note: 'free saw-blade spin, 80 range' },
  earcr: [
    { opt: 'd=150', expect: { fire: ['batt'], special: ['batt', 'dmg'] }, note: 'point-defense laser fries the target in range (200)' },
    { opt: 'd=320,skip=fire+both', expect: { special: [] }, note: 'nothing in range: no laser, no battery spent' },
  ],
  umgdr: { opt: 'd=90', expect: { fire: ['dmg'] }, note: 'antimatter cone reaches ~120 off the nose' },
  meltr: { opt: 'd=200,pulse', expect: { fire: ['batt'], any: ['dmg'] }, note: 'charge on hold, shot leaves on release' },
  qlore: { opt: 'd=150', expect: { fire: ['batt', 'dmg'], special: ['batt'] }, note: 'point lasers 200 range' },
  conca: { opt: 'd=90', expect: { fire: ['dmg'] } },
  dragr: { opt: 'd=150,dx=30', expect: { fire: ['dmg'] }, note: 'wing missiles 30 off the centreline' },
  ducla: { opt: 'd=70', expect: { fire: ['batt'], any: ['dmg'] } },
  ilwsp: { opt: 'd=120', expect: { fire: ['dmg'] } },
  moisp: { opt: 'd=200', expect: { fire: ['dmg'], special: ['batt'] } },
  phepa: { opt: 'd=70', expect: { fire: ['dmg'], special: ['batt'] } },
  plala: { opt: 'd=70', expect: { fire: ['dmg'] } },
  yevme: { opt: 'd=70,pulse', expect: { fire: ['batt'], any: ['dmg'] }, note: 'first press draws the saber, then slashes' },
  sefna: { opt: 'd=70', expect: { fire: ['dmg'] } },
  sefn2: { opt: 'd=60', expect: { any: ['dmg'] } },
  taubo: { opt: 'd=150,pulse', expect: { fire: ['batt'], all: ['dmg'] }, note: 'bomb arms on release and blasts as fire ends (the blast also hurts the Bomber, as in TW)' },
  tautu: [
    { expect: DEFAULT_EXPECT, note: 'ordinary Turbo weapons' },
    { opt: 'ult=40,nosp,skip=all,d=450', expect: { all: ['lightChain'] }, note: 'four banks, one hit per crossing' },
    { opt: 'ult=40,nosp,skip=all,d=450,tthrust,tang=90', expect: { all: ['lightDodge','tmoved'] }, note: 'sidestep the first lane to end the chain' },
    { opt: 'ult=40,nosp,skip=all,d=260,dx=555', expect: { all: ['lightChain'] }, note: 'diagonal lanes also sweep the target' },
  ],
  tauto: [
    { expect: DEFAULT_EXPECT, note: 'ordinary Torrent weapons' },
    { opt: 'ult=40,nosp,skip=all,d=450', expect: { fire: ['tmoved','stormHit'] }, note: 'current pulls a drifter into one lightning strike' },
    { opt: 'ult=40,nosp,skip=all,d=450,tthrust,tang=180', expect: { fire: ['tmoved','unharmed'] }, note: 'burn outward against the wind' },
    { opt: 'ult=40,nosp,skip=all,d=220,dx=80,ast=1', expect: { fire: ['sheltered'] }, note: 'asteroid blocks wind and lightning even inside the ring' },
  ],
  taugl: [
    { expect: DEFAULT_EXPECT, note: 'ordinary Gladius weapons' },
    { opt: 'ult=40,nosp,skip=all,d=450', expect: { all: ['threeCuts'] }, note: 'three clean passes for four crew each' },
    { opt: 'ult=40,nosp,skip=all,d=300,tfire', expect: { fire: ['interruptDuel'] }, note: 'a return shot stops the sequence' },
    { opt: 'ult=40,nosp,skip=all,d=450,tthrust,tang=90', expect: { fire: ['tmoved','dodgeDuel'] }, note: 'sidestep the committed course' },
  ],
  tauda: [
    { opt: 'd=150', expect: { fire: ['dmg'] }, note: 'beam is 180 long' },
    { opt: 'ult=40,nosp,skip=all,d=450', expect: { all: ['daggerHit'] }, note: 'one cut for twelve damage' },
    { opt: 'ult=40,nosp,skip=all,d=450,tthrust,tang=90', expect: { fire: ['tmoved','unharmed'] }, note: 'fly sideways to clear the line' },
    { opt: 'ult=40,nosp,skip=all,d=450,tthrust,tang=180', expect: { fire: ['tmoved','daggerHit'] }, note: 'thrust along the line still gets cut' },
  ],
  // ---- aim off the nose ----
  vuvji: { opt: 'ang=180,d=100', expect: { fire: ['dmg'] }, note: 'shotgun fires astern' },
  oliha: { opt: 'ang=180,d=300,dx=21', expect: { fire: ['dmg'] }, note: 'at rest the arms shoot astern, 21 off the centreline' },
  xilcr: { opt: 'ang=90,d=250', expect: { fire: ['dmg'] }, note: 'broadside missiles' },
  trige: { opt: 'dx=-45,turnr=both', target: 'kzedr', expect: { fire: ['dmg'] }, note: 'missiles leave the turret 45 to port; special + turn swings the turret (sweeps to 135° fast, see the -both screenshot)' },
  // ---- wide / offset weapons: big target ----
  // Twin wing guns wider than the 25-wide Earthling target: offset the
  // target onto one gun line (ships no longer spin on contact, so the
  // pair straddles a centred target cleanly).
  ktacr: { opt: 'dx=23', expect: { fire: ['dmg'] }, note: 'wing guns 23-26 off the centreline' },
  xchex: { opt: 'dx=20', expect: { fire: ['dmg'] }, note: 'twin guns 20 off the centreline' },
  yehte: { opt: 'dx=24', expect: { fire: ['dmg'] }, note: 'wingtip guns 24 off the centreline' },
  neccr: { opt: 'dx=16', expect: { fire: ['dmg'] }, note: 'twin bolts 16 off the centreline' },
  thrto: [
    { opt: '', expect: { fire: ['active'], any: ['dmg'] } },
    { opt: 'ang=180,d=60,skip=fire+both', target: 'kzedr', expect: { special: ['dmg'] }, note: 'afterburner flames drop onto a target parked astern' },
  ],
  arisk: [
    { opt: 'd=150', expect: { fire: ['dmg'] }, note: 'auto-aim laser reaches 220' },
    { opt: 'ult=500,nosp,ast=3,d=220,skip=fire+both', expect: { special: ['dmg'] }, note: 'hyper combo: flaming blade cuts asteroids + target; see the -special screenshot' },
  ],
  chmav: [
    { opt: '', expect: { fire: ['active'], any: ['dmg'] } },
    { opt: 'holdsp,refill,d=300', expect: { special: ['tmoved'] }, note: 'tractor held: see the gravity shadows in the -special screenshot' },
  ],
  ayrbs: { opt: 'dx=73', target: 'kzedr', expect: { fire: ['dmg'] }, note: 'twin wing lasers 73 off the centreline' },
  ktesa: { target: 'kzedr', expect: { fire: ['dmg'] } },
  staba: { target: 'kzedr', expect: { fire: ['dmg'] } },
  zeksh: { opt: 'refill', target: 'kzedr', expect: { fire: ['dmg'], special: ['batt', 'dmg'] }, note: 'special needs all 24 battery' },
  // ---- needs a charge / full battery ----
  telno: { opt: 'refill', expect: { special: ['batt'], both: ['dmg'] }, note: 'fire spends a shield level built by special' },
  quawr: { opt: 'refill', expect: { fire: ['dmg'], special: ['spawn'] }, note: 'free illusion, only while cloaked (full battery)' },
  // ---- utility ships whose job isn't damage ----
  choex: { opt: 'd=200', expect: { fire: ['batt', 'tmoved'] }, note: 'tractor drill reels the target in' },
};
