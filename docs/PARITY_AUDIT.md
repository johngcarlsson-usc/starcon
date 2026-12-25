# Parity audit vs TW-Light 0.5 (December 2026)

Full audit of the 153 ships and the shared engine against `reference/tw-light/src` and the
TW-Light 0.5 data files. Ten auditors compared code line by line; these are their working notes,
condensed. Citations: `cpp:line` is canon, `file:line` is ours (line numbers as of commit c69d332).

Canon config (TW-Light 0.5 `server.ini`): SC2FrameRate 20 (50 ms SC2 unit), TicRate 40 (25 ms game
frame), SC2TotalDistance 8000 (0.48), ShotRelativity 0.49, Map 3840x3840, FriendlyFire 1,
Planet GravityForce 1.5 / Whip 0.5 / Whip2 0.25 / Power 1 / MinDist 6 / Range 18.

Classes: ARBITRARY (no reason, fix), ENGINE (forced approximation), MISSING (not implemented),
INTENTIONAL (owner-approved: only Chenjesu shard randomness so far).

## Owner reversals (after playtesting Phase 1)
- **Acceleration ignores HotspotRate again** and **rates are `x · 50 ms`** (rate 0 = one frame),
  not canon `(x + 1) · 50 ms`: the canon versions made the game feel slower. See `frames_s` and
  `sc2_accel` in `ship.rs`. (The b1-b8 / sc3 modules' own `(frames + 1)` helpers predate Phase 1
  and are unchanged.)

## Headline findings
1. Engine: acceleration ignores HotspotRate (ships accelerate 2-26x too fast); speed is hard-clamped
   (canon only stops thrust adding speed); collisions are inelastic + friction + spin (canon: elastic,
   no rotation); turning is continuous (canon: 64 steps); every shot inherits 100% ship velocity
   (canon 0.49, homing missiles 0); shots never hit shots and shot armour is ignored; legacy-roster
   fire/recharge rates are one frame short; planet gravity 720 vs 288; planet damage model differs.
2. 14 ships in `ship.rs:10160-10664` (yurpa glacr lyrwa vezba koapa sclfr ulzin alhdr gahmo hydcr
   rogsq dajem arkpi kolfl) are stand-ins, not ports. (rogsq has since been ported: `src/rogsq.rs`; dajem, arkpi and kolfl too: `src/twl/b9.rs`; sclfr ulzin alhdr gahmo hydcr: `src/twl/b11.rs`.)
3. Many legacy-roster ships (SC2 core + alabc..neccr) have wrong numbers or logic; TW-Light batch
   ships b1-b8 and sc3 are mostly close, with smaller issues.


## Group A2 (kohma syrpe andgu chebr druma utwju zfpst mmrxf orzne slypr umgdr meltr)
X2 recharge period R*0.05 (ship.rs:6727) should (R+1)*0.05; recharge_step reset after firing if RechargeAmount>1 (mship.cpp:784).
X3 accel ignores HotspotRate: divide by (1+Hotspot) (mhelpers.cpp:136). from_stats ship.rs:1480.
X4 start battery = Batt not BattMax (ship.rs:4333; mship.cpp:316). utwju 10/20.
X5 specials use weapon_damage (ability.rs:520).
druma: special gated+deducts SpecialDrain 16 then adds 16 => net 0 (ability.rs:508,770). canon: needs crew>1 & batt<max, NO drain, adds special_drain. Recoil uses MAX_SPEED cap (clamped by cap_velocity). Missile kick on target kick/other.mass missing.
meltr: special Todo but drains 20 (ship.rs:5767). Canon MelnormeSpecial v120 range 45*40 armour1, on hit MelnormeDisable 15000ms forces target turn right & blocks special. Charge: port continuous 10s x6 (ship.rs:7704) "owner asked" comment -> confirm; canon 3 phases x2.5s doubling dmg/armour + RangeUp. Release vel no ship vel (7860). phase3 pierces; recharge pauses while charging; muzzle size.y/2; WeaponRate 1.
kohma: released blades home on nearest ship any team any range (13675) — canon within 480, skip same team/invisible/asteroid/planet. MaxBlades 9 kill oldest (13574). Blades infinite life (port 4.7s 13562). WeaponRate not enforced on ManagedExternally (350ms). FRIED lifetime *1.6 (5432) wrong; dmg 3; ring radius 50 (port 36); absolute angles i*2π/16-π; FRIED kills chmmr satellites.
syrpe: song leaves >=1 crew (ship.rs:13057). Formula edge-to-edge r=R+size.x/2-dist-target.size.x/2, floor(r*D/R) capped D, bonus random()%D (0..4) max 9 (port 13038). Pods: v 38.4 (port 220), home on Syreen each frame, life 12s (port 8), spawn target + target.size.x toward syreen ±25 (13080). Any ship collects pod (+1) (12908). Robot crews (crewPanelColor not green) immune. Song bypasses shield (13047). Primary can hit self; muzzle size.y/2+10.
andgu: ~~blazer drain 1 per RechargeRate (port was per 50ms)~~ fixed. Can't cancel blazer manually (port ToggleMode 4844). Blazer TurnRate 0.9 (port 0, 4790). Blazer thrust invented accel6 mass9 vs 5 (4789). On exit vel=0 batt=0. Contact: translate back 10px + 100ms bounce thrust, skip isProtected, damage non-ships.
chebr: SpecialDrain 12 -> 30 (no record of deliberate change; commit 4b1e9c3 unrelated). DOGIs take no ram damage (port hp-=1 12875). DOGI infinite life (port 15s 5527). DOGI aim snaps at ship->target, accel 20 mass 6 to v33, avoidance 27.5/3, skip invisible. DOGI contact bounce accelerate(-v), target shove v*3*mass/other.mass. Crystal infinite range (port 6s 7529). Crystal muzzle size.y/2 (port 60).
utwju: fortitude only while held (port lingers 2s 5596). Weapon blocked while special active/held w/ batt. Start batt 10.
zfpst: spread ±10 DEGREES (port 10*TAU/64 ≈ ±56°, ship.rs:5612). Tongue single 12 dmg once (port 240dps*0.3 5633).
umgdr: cone 20 dps (1 per 50ms frame) one target/frame (port 400dps 5733). Cone at dist 81 sprite. Hits shots/asteroids. Recharge reset every frame fire held. Special blocks thrust, rate 150ms thrusting/50ms else.
orzne: turret [Turret]TurnRate 3 scale_turning, locked while recoil>0 (port hull rate 7953). Marines gated by SpecialRate 12 (650ms) (7967). Marine spawn centre, snap aim, accel40 hotspot4, avoid planets, no timeout; 1 crew dmg on boarding; return+refund if target lost; isProtected; direct dmg not shield-reduced; 50ms skip. Muzzle 30.
mmrxf: Y-form recharge dead code (ship.rs:4655, Mode lacks recharge). Y missiles rel 0. speed loss both forms.
slypr: lightning one bolt at a time, 1.2s +0.48/hit, 8 segs 40-55px rerolled 75ms, nearest any range, hits shots/asteroids (ENGINE/ARB). Probe ignores planet gravity (14040). 16 directions instant 22.5° step. Harvest range 100, every frame.

## PHYSICS
server.ini: SC2FrameRate20 (time_ratio 50ms), SC2TotalDistance8000 (0.48), TicRate40 (physics frame 25ms), Map 3840^2, ShotRelativity 0.114, planet GravityForce1.5 Whip.5 Whip2.25 MinDist6 Range18. MAX_SPEED 1 px/ms. Our tick 64Hz.
1a recharge (R+1)*50 (ship.rs:6728, init 4339). b3.rs:387 R*0.05+1.0 weird.
1b recharge counts down only while batt<max (mship.cpp:528); reset on fire if amount>1 (mship.cpp:764).
1c ~52 cooldown R/20 in abilities_for.
1d weapon_rate/special_rate i32 truncation (ship.rs:33,35; g() 195-206): bogce W1.5 S2.5, dajem W1.6, batde S0.25, hubde S1.5, klidr S7.5.
1e cooldown remainder: let cd go negative, cd += rate (ship.rs:6692, ability.rs:384, sc3.rs:392, twl).
2a accel = a*0.48/(1+Hotspot)/50^2 per ms^2; not parsed (ShipStats ship.rs:16-45; from_stats 1480). twl/b1.rs:51 ACC=192 same error. HotspotRate 999/10000 ships check.
2b _accelerate (mframe.cpp:898-915): if new speed <= max or not faster -> accept; else vel = nv*ovm/(ovm+dv), ovm = max if was under, else current speed. cap_velocity ship.rs:6627-6690 hard clamp. OverspeedAllowance/Nitrous patches.
2d Mass=0 -> forced 1 (ship.rs:236): batde deees neodr vezba; TW mass0 no bounce.
3a 64-direction snapping: turn_step += turn_rate*dt, snap 2π/64 when > half step (mship.cpp:722-734,620-632); spawn angle floored. Port continuous AngularVelocity (6425).
4a elastic ship-ship: impulse -2(dv·n)m1m2/(m1+m2) along centre line, only approaching, no friction/rotation, then separation by mass (mframe.cpp:1055-1100). Port avian default restitution0 friction0.5.
4b spin from impacts: LockedAxes::ROTATION_LOCKED, drive Rotation, Restitution1 Max, Friction0.
4c legacy projectiles Dynamic non-sensor Mass(0.5+0.4dmg) (ability.rs:971-1003) shove targets; TW shots mass 0. sc3/twl are Sensors.
4d shot vs shot (enemy) collide & damage armour; same-ship don't (ship.rs:11809).
5a gravity 288 px/s^2 (port 720, ship.rs:13928).
5b whip: thrust limit max*(1+0.5 d/R)+0.25 d/R px/ms nearest planet only (mframe.cpp:942) vs flat 1.5x (6650,13939).
5c planet: ceil(crew/3) direct dmg per collision, elastic bounce, mass0 objects destroyed (mcbodies.cpp:120) vs flat1 + 8/s grind + restitution .2 (14156,14003,13982).
5d arena 3840 planet centre, random spawns (port 6000, random quadrant, fixed spawns) — OWNER decision.
5e asteroids: count 4, speed 50/100/150, mass 10-19, no physical spin, elastic, respawn random (port 8, 18-46, 4-7, spin, rest .7). armour .99.
6a relativity everywhere 1.0 -> 0.114 (server.ini) or 0.5 (options default); HomingMissile 0. OWNER pick.
6c shots die when firing ship dies (mshot.cpp:71) missing (only b6.rs:832).
6d weapon_damage.max(1) floor (ability.rs:366).
7 netplay guest gravity (host-authority leftover?).

## Group A1 SC2 core (earcr spael yehte chmav kzedr mycpo shosc arisk pkufu ilwav thrto vuxin supbl)
Sprite sizes: earcr80 spael72 yehte64 chmav100 kzedr100 mycpo80 shosc50 arisk40 pkufu62 ilwav80 thrto45 vuxin64 supbl70
X1 canon fires every (rate+1) frames, accumulator weapon_recharge += rate keeps remainder (mship.cpp:785,812). Port rate/20, cd.0 = cooldown_s overwrite (ability.rs:384,535), clamp 0 (ship.rs:6696). Tick 15.625ms (rollback.rs:43) -> 0.05s = 4 ticks 62.5ms. Need tick-quantization-aware accumulator.
X2 projectile_vel = ship_vel + dir*speed (ability.rs:954). canon shot_relativity default 0 (0.114 server.ini TW-2006). Homing missiles 0, VUX limpet fixed. Pkunk & Ilwrath 1.0. Homing steering keeps inflated speed (ship.rs:11528-11549).
X3 dispatch_special uses weapon_damage (ability.rs:518): spathi rear missile 1 vs Special Damage 2.
X4 projectiles ignore projectiles (ship.rs:11821, comment wrong); canon shots collide & lose armour (mframe.cpp:1006, mshot.cpp:83).
X5 cap_velocity clamps every tick (ship.rs:~6686); canon only prevents thrust adding past cap (mframe.cpp:898-913). Breaks thrto boost, chmav pull.
X6 owner always skipped (ship.rs:11732); canon earcr missile, spathi rear missile, mycon plasma CAN hit own ship.
X7 damage zone (dps*dt).ceil() (ship.rs:11651) => >=1/tick = 64/s min. BUG.
thrto: flames = 2 dmg once, die when touched by massed obj, life 3.9s, armour2, offset -size.x/2.5=-18 (port zone 2s r22 -24, ship.rs:5305). Afterburner +76.8 u/s capped at MAX_SPEED (global) can exceed own max (5294).
kzedr: 2 fighters at (∓25,-50) angle ∓7π/8, each 1 crew, only while crew>1 else FALSE no drain (shpkzedr.cpp:58-75). Port 1 at (0,-25). Fighters killable by any damage. Return home below half life or no target, refund crew on dock. Life 23s (port 20), laser range 120 (port 160), laser recharge 550ms (port .5), launch grace 350ms (port .6), heading set directly. Orbit station = target flanks rel target heading. Missile offset size.y/2=50 (port 36, 5080).
earcr: PD one volley per activation at SpecialRate 9 (0.5s held), FALSE no drain when nothing in range (shpearcr.cpp:52-75); port 1.5s window 4 volleys 3s cd (4930,12105). PD deals 1 dmg (armoured survive), targets LAYER_SPECIAL subentities. Missile spawn size.y*1.0=80 (port 28, 4915).
chmav: tractor applied once per 50ms frame (port every 64Hz tick, 3.2x strong, 12538); capped MAX_SPEED not target max. Tractor uses ship target only, no drain w/o target. Satellites: range 160 (port 320), recharge 250ms raw ms (port .5), orbit 2 rad/s (port .6) (13386-13401); satellites shoot shots too (13435).
shosc: glory dmg ceil((R-d)/R*20) direct falloff, hits shots/objects, bypasses shield (port 1e6 dps zone, 11369). Presses count forever (port resets 1.5s, 11353). Gun 25 (port 22).
mycpo: repair FALSE when crew full (shpmycpo.cpp:49). Plasma decay uses distance travelled floor: max-(int)(d/range*max) (port straight-line round 13175). Plasma collider should grow with sprite. Spawn size.y=80 (port 26).
spael: rear missile dmg 2. Offsets primary 36 (port 22), rear -48 (port -22).
pkufu: taunt +special_drain=2 (port 4, 5233). Rebirth 50% respawn random spot MISSING. Offsets 31 (port 16).
arisk: auto-aim only within weaponRange+200=420 else straight (12335). Teleport-collision death missing (low).
ilwav: cloaked fire turns toward target leading within 3x range MISSING. Invisible only after cloak_frame>=300ms. Toggle repeats while held at SpecialRate (low). Offset 40 (port 30).
vuxin: laser origin (size.x/11,size.y/2.07)=(5.8,30.9) (port (2,11) 5324). Limpet spawn -22.9 (port -16), fixed speed 240, aims at target else backward. Slowdown separate accel formula scale_acceleration(2,4) (mship.cpp:678). Warp-in: only if >500 away, place at target+125*unit(VUX heading) (port always 220, 3985-4017).
supbl: gun offset 17.5 (port 24).
yehte: only X1; shield blocks glory (fix via shosc).

## Group A-extra (alabc taugl tauar tauem taule taumc taust neodr iceco leimu uxjba vioge hubde neccr) — ship.rs
X1 rate/20 instead of (r+1)*0.05 (sc3.rs:39 correct). rate0 -> every tick (taugl wpn 8230, taust spc 9213); rate1 hardcoded 0.05 (tauem 8292, taule 8504, uxjba 9883); tauar -0.5 -> 40/s; neodr spc, hubde spc.
X2 relativity: no concept in src. HomingMissile 0; explicit 0: neodr prim, leimu, uxjba prim, vioge plasma; plain shots game->shot_relativity (default 0 mgame.cpp:1065); 1.0 only taule slime, alabc turrets, taust, neccr special.
X3 hold-to-repeat (mship.cpp:765): port single-press for alabc prim (10970), taule spc (8593), iceco spc (9584), tauem spc (8400).
X4 shot armour missing (Projectile ship.rs:1620).
alabc: damage absorb pool (Threshold4 Cap20 Relax3.5/s DmgRed8 DirectRed2; halves fuelsap/speedloss) vs flat 0.5 (4542); turrets 6 armour ±15° arcs, engines 12 armour rear ±40° (death -> speed/2 accel/4 turn/3), death spin 3.5-5.5s; turrets radius 70.7 at 0/120/240 (port ~35, 11136), turn at Special TurnRate ±90° limit, lead, fire when aligned, priority locked ship>ships>shots (PD), non-homing Missile alt ±3 barrels rel1. Torpedo: launch 30 side no fwd (port +50), starts at ship vel accel 8, no homing 350ms, life 5.2s (port 10), dies on ship/asteroid armour3 (port passes through 11728); warhead range base*(1+U[0,.25]), spawn (0,10).
taumc: damage drains batt first then crew (cpp:353). Torpedo proximity fuse within BlastRange explodes when distance grows; splash blast*(1-r^2) all objects incl self (port contact flat 8, 9040). Lock ~1.5s (port .25 8789), need locked unchanged target. WeaponRate 12 gap (~0.65s) between torps, strict alternation (port fallback). Turret TurnRate 0.6 => scale_turning(0.6)≈4.9 rad/s (port hull*0.6 ≈0.8, 8917). Missile barrel spacing 4.6 + %4 wrap (port 6). Canon deg/rad bugs (LockAngle/TrackAngle never restrict; 5.625 rad steps) — owner decision.
taust: Accel/Thrust via scale_acceleration (x192 px/s^2) — port x9.6, ~20x weak (9150, 9199). Latch push /victim mass, spin torque from offset & inertia (port fixed). Fuel ±10%/±30% random. Don't clamp speed of objects above cap (mframe.cpp:898) (port clamps 9319, 9124).
tauar: special pellet speed = weaponVelocity 90 (port 200). Sap/dmg step advances per ship HIT (port per pellet); sap pellet full dmg if target batt empty, min 0.125; vs non-ship 0.125. No recharge while charge bleeds (CoolDownThenCharge), shots reset recharge timer. Freeze kill missing.
taule: heal 13.05s (port 8s "faster so it reads" 8507) ARBITRARY. Missiles ±15° alternating random start side (port straight). Engine jam 1.0s + brakes victim by accel each frame (port 1.5s no brake 8704; overwrites tauem jam). Food: one per crew lost (port per dmg pt); drag exp(-1.8/s) (port 1-0.5dt); pull within 4*size.y tapered ~320px/s^2 (port flat 1230 within 220).
tauem: rate 0.10 (port .05). Jams stack per frame with own timers (port replaces). Missile decoy: non-ship objects in wave retargeted to random virtual point. Start radius 0.75*size.x (port 24).
vioge: primary not homing — mirrored sine weave (lateral accel scale_acceleration(7), 1s period, phase ±π/2) (port homing 9969). Plasma: incoming damage ADDS armour, dmg=armour, -1 armour per 600 units (range armour*600=1200, port 1800), can hit own ship, launch (0,100) rel0.
neccr: special = 7 slow drifting missiles types1/2/3 v2.5/2.25/2.0 dmg1/2/3 at ±12°, 0/±40°, ±25°; inert until special RELEASED; after 100/200/300ms delay burn along launch heading accel 180/170/160 per mass max 280/260/240 for 2.5/3.0/3.5s then coast .3/.2/.1 (port 4 bolts 10153). Prim launch (±0.26 size.y, -0.15 size.y).
uxjba: special missiles sideways ±90° (port forward 9933). Prim launch 100 fwd (port 34); each shot jolts heading random ±0.04π.
leimu: fwd shots from ±49.85 side 3.9 fwd; back shots ±25,±50 with ±4.5°,±9° (port half angle, sign flipped - converge). Lei shot loses armour = enemy dmg, survives (port deletes both).
taugl: rate0 -> 50ms. Cone lock permanent once out of 22.5° cone (cpp:163). Bolt 72px line (port 3px circle).
neodr: special drain 1 per laser (port free 9445). Prim launch 36 side 20 fwd (port 6/18 9421) rel 0. Laser instant 600 beam 100ms (port pellets) ENGINE. Doubled drain duration 0.10 (port .15).
hubde: mortar duration 3.0s (port 0.4 10087). Gun from centre (port 28 fwd).
iceco: special hold-repeat; rel 0; confusion stacking (low).

## Group B (yurpa glacr lyrwa vezba koapa sclfr ulzin alhdr gahmo hydcr rogsq dajem arkpi kolfl) — ship.rs:10160-10664
VERDICT: none are real ports; hard-coded stand-ins (generic shield/nitrous/kzerza fighters/tractor/bolt fans). Need full re-port from cpp.
Shared: rate uses rate/20 instead of (x+1)*0.05 (scale_frames mhelpers.cpp:109; sc3.rs:37 & twl frames_s correct) -> every cooldown 50ms short.
Shared: spawn_bolt (ship.rs:10115) inherits 100% ship vel; canon uses ini Relativity or game->shot_relativity (mshot.h:38).
Shared: muzzle offsets fixed px instead of size.y fractions. Projectile armour unsupported project-wide (ini Armour ignored).
hydcr: beam angles deg->rad bug (0.53°/1.6° used as rad); beam dmg ~10x (damage_per_tick every 50ms vs total spread over 1250ms w/ attenuation); fighters: 1 crew cost, max 8, speed36 armour3 turn1.5 laser range120, 8 shots then return+refund crew, 60s fuel, explode 3. **Now ported (`src/twl/b11.rs`)**: five sync beams at 0/±0.53°/±1.6° (offsets 0,36 / ±3,36 / ±6,38), Damage/Frames per ms with (1.01-len/range)^0.5 and (1.01-t/T)^0.16 attenuation, fractional damage carried per beam, reset length every frame (continuous burn); fighters = kinematic bodies with canon 64-frame art: 1 crew, max 8, v36 armour3, homing 1.5 with 64-direction snapping, 200 ms search of enemy ships/shots/objects within 600 in a 240° arc, laser 120/dmg1/50ms (45° offence, 15° defence arc), U-turn + 250..350 ms retreat after each shot, 8 shots / fuel 60 s (6250 per shot, home at critical), crew refunded on return, orphan 60 s, planet avoidance 2.2 diameters, bounce off ships/rocks. Not matched: the 3-damage death explosion on whatever killed a fighter; fighters vs other special-layer objects don't ram.
kolfl: primary = 2 persistent stationary flamers nose/tail (6 dmg, armour4, die on ship touch, push ship away accelerate_gravwhip); fire replaces missing. special = held: velocity of everything within 1000px *= exp(-dt/0.5s), no batt. **Now ported (`src/twl/b9.rs`)**: canon flame art (the old `ship_base.png` was the flame, not the hull; now the real 112px hull), flame body = capsule fitted to the sprite, lasers hit it as a 30px circle; special drains 1 batt/300ms while there is battery (canon activate_special returns TRUE) but the drag works with none. Not matched: no gravity-whip boost of the push cap near planets; homing missiles that renormalise their own speed undo the drag.
rogsq: PORTED (src/rogsq.rs, Dec 2026). Untouchable, non-colliding see-through leader (always moving: Velocity 50 thrusting / VelocityMin 35 coasting) + 11 RogueFighter sub-entities (2 crew each, canon art) holding the 5 ini formations with the 1 s grid relaxation; fighter steering (2π rad/s turn, dist/frame speed capped at VelocityMax), AvoidanceRange/EvadeRotationPerSec swerving, every fighter fires the pulse laser (20 px yellow line, dmg 1, 1.6 s), special = regroup if a fighter died else next formation, ship crew = fighters alive, ram ships/drones = suicide dmg 1, AsteroidsKill rocks, planet ceil(crew/3). ENGINE: weapons that hit a ship by position (not by its collider) hit the leader, and that damage is passed to the fighter flying the leader's slot; enemies aren't re-targeted to fighter[0]; no thrust hotspots.
gahmo: charge drains 10 batt/s, needs >2.5, freezes recharge, autofires at empty; homing 1.5 (port 2.0); plasma aims at target, dmg max*(1-d/range), range shrinks on damage (0.75), fire+special = twin beams, plasma on death. Special = lock-on tractor toggle (4 + 4/s, 1/s locked, length grows). Port 3-way burst invented. **Now ported (`src/twl/b11.rs`)**: canon per-25 ms state machine (press/release edges, too-early hold, autofire at empty or full charge), fractional battery, recharge frozen while charging/tractoring; plasma (15 damage-level sprites, canon explosion) aimed at the nearest enemy from the side facing it, homing 1.5 with 64-step snapping, damage max-(d/range)·max, hits taken add 0.75·dmg/max·range to its distance; fire+special = two converging lasers (100 ms); tractor 4 + 4/s (1/s locked), power +5/s, decay 25/s, length 40·power ≤1000, locks the first ship/rock/planet the line touches, drops beyond length+20, couples velocities (vt=0.556 per 25 ms, planet = anchor), canon spark sprite at the lock. Not matched: plasma-on-death (canon's would die next frame with its ship anyway); tractor ignores fighters/special-layer objects; beam damage rounded to whole points.
alhdr: torpedo dmg 1->4 / armour 5->1 over 3000ms, friction 0->0.00275; 14 flash lasers dmg1 up to 60px; can't fire while special held; special = held sweeping 2 lasers -185..-5 deg over 1200ms, len 120->320, fire reverses. **Now ported (`src/twl/b11.rs`)**: torpedo from (0,40) with relativity 0 (canon constructor passes 0.0, not the ini 0.5), damage round(lerp 1..4), armour ceil(lerp 5..1) reset every frame, friction v*=(1-f·dt) to 0.00275/ms, 16 growth frames + explosion from the current frame to 23 (frames 16..23 and the emitter sprite extracted); 14 world-fixed flash lasers from (0,50), 50 ms; sweep: 1 batt/50 ms, two sync lasers (125 ms, dmg 1 each) from the rear emitters (±34,-40), sweep position kept between uses, fire reverses with 250 ms debounce, emitter sprites follow the laser angle. Not matched: none known beyond laser-vs-ship tests using a 38 px circle.
sclfr: weapon range 4 (port 10), Multiplicity 2, AngleVariance 30 uniform int deg; special = sting held 44px behind, press +1 dmg/armour to 9 (cost 6), fire+special launches backward v180 r21.5, loses power on non-ship hit. **Now ported (`src/twl/b11.rs`)**: 2 bolts per shot from (±24,21) alternating, uniform int ±30° deflection (SimRand), relativity 0.5, range 160; no bolts while fire+special; sting (9 canon power sprites extracted) created free on first press, +1 damage/armour/power per 6 batt / 300 ms to 9, held 44 px astern pointing back, launched backwards at 1728 for 860 px; ship hit = full damage and gone, shot/rock contact spends a level (canon inflict/handle_damage rules), planet kills it, lasers hit it. Not matched: sting contacts are a 12 px circle.
koapa: weapon dropped backward v4 rel1.0 0dmg, ignites 400ms (4dmg armour4) accelerates along launch facing Acc300 Max250, burn1400 coast1250. Special: drain1, duration 1800ms*batt, SpeedMax60 Turn6 Accel24 forced thrust. **Now ported (`src/twl/b10.rs`)**: missile dropped astern (v4, relativity 1.0, armour 2, 0 dmg) facing forward, ignites on the TW frame after 400 ms (lit art, dmg 4 armour 4), burns 1400 ms adding scale_acceleration(300, hotspot 4) per 25 ms frame along the launch facing (soft cap 250), coasts 1250 ms, dies; special spends the whole battery on 1800 ms per point of forced thrust with SpeedMax 60 / Turn 6 / Accel 24 and the canon turbo hull (`ship_s02`, extracted). Not matched: handle_speed_loss; gravity-whip cap boost; after the turbo the engine clamps speed to SpeedMax 30 at once (canon soft cap lets it bleed).
lyrwa: centre shot Bolt2 v135 r37.5 d2; side bolts from ±0.4 size.y. Special: persistent sphere +2 dmg/armour per press to 16, soaks damage, kills shots, damages touchers. **Now ported (`src/twl/b10.rs`)**: bolts from (0/±0.4, 0.6)·size.y, ±4° splay, relativity 0.5; the ring (canon `shot_c00..15`, extracted; the old `ship_base.png` was the ring, now the real 84 px hull) follows the hull, +2/+2 per press to 16 (no battery once full), soaks the hull's crew loss from its armour (crew delta, refunded next tick), hurts enemy ships whose circle overlaps the ring band (inner 54.5, outer 61+2/index) its full damage every 25 ms frame (losing only the crew of a ship that had less), strips enemy shot armour from their damage then takes the rest and kills them, breaks rocks (-1), planets cost 1/frame; lasers hit it as a circle of the outer radius. Not matched: ring contact is a circle-vs-annulus test, not the pixel mask; shot-vs-sphere uses the sphere-inflicts-first order of `SpaceObject::collide` (canon order depends on list order). The HD art set `assets/ships_hd/lyrwa` (and `vezba`) was generated from the old placeholder (ring / bulkhead) and is left out of `index.json` until it is regenerated from the real hull.
vezba: missiles launch back then turn 183° in first 5% range then fly forward with random 4-seg course (Randomness2). Permanent bulkhead absorbs hits, repulse 5/mass; special repairs it (-3 damageAbsorbed). **Now ported (`src/twl/b10.rs`)**: missiles from (±0.32 size.x, -0.4 size.y) astern, relativity 0.49 for the launch, then the canon `MissileCourse` (±183° over the first 5% of range, ScrambleCourse x2 via SimRand); the permanent bulkhead (canon `shot_e01..16`, extracted; the old `ship_base.png` was the bulkhead, now the real hull) stops enemy projectiles that cross its opaque 6 px cells this tick (swept, before handle_projectile_hits) and adds their damage to damageAbsorbed, whose frame (absorbed/3) erodes the cells until shots pass; special -3 absorbed (only when >= 1); enemy ships touching it get 5/mass px/ms away (Vezlagari 5/22 back) per frame; a planet touching it destroys it for good (mass 0, Planet::inflict_damage -> die()). Not matched: lasers and position-based batch weapons ignore the bulkhead; asteroids aren't repulsed.
ulzin: special 300ms wait then 600ms zoom fixed 125*9.6 along facing, mass1, ram 5 dmg, reverse+skip20px on collision, then vel=facing*SpeedMax. Weapon hit: target vel *=0.65. **Now ported (`src/twl/b11.rs`)**: missile 816 rel 0.5 range 340, target vel *= 0.65 on hit (canon explosion); special 4 batt / 1.05 s: 300 ms spool (engine-glow hulls S02..S04 extracted), 600 ms zoom at 1200 along the (steerable) facing with Mass 1, ram via CollisionStart: 5 dmg to ships, breaks rocks, reverses the zoom and skips 20 px, planet ends it; exit velocity = facing·SpeedMax; zoom streaks drawn. Not matched: canon re-applies the ram every frame of overlap (we use contact start only).
arkpi: 2 persistent pincers (armour8 mass12) block shots regrow 4000ms; close200 open500; dmg3 +8 crush. Special: scuttle strafe on turn keys speed60, 1 batt/300ms, zero vel on release. **Now ported (`src/twl/b9.rs`)**: canon pincer art; contacts use the pincer sprite's opaque cells; invulnerable while moving; crush quirk (also on blocked shots/rocks) and mass-12 bounce until the first bite kept. Not matched: lasers test pincers as a 40px circle round the sprite centre; handle_speed_loss (scuttle/speed reduction by speed-loss weapons) not ported; asteroid bounce off a massive pincer skipped.
dajem: special stationary sanctuary 40px astern w/ 30 tendril lasers; dmg enemies; recharge batt+crew on touch; ship RechargeAmount 0 by design; SpecialDrain0. Weapon cycles 4 muzzles. **Now ported (`src/twl/b9.rs`)**: 4-muzzle torpedoes (relativity 0.5, armour 2); sanctuary with energy fill order, 4 rings (100/200/300/400px, 120/-77/47/-26.1 deg/s), 800/hit on ships, 200 on anything else, absorb (+75 charge/frame) and harvest (energy*3 into charge, or regen when battery full), 3 s redeploy, armour 1..100 regrowing from lit tendrils, mass-1000 bounce, own tendrils wear own shots (canon flags). Not matched: sanctuary collision is a circle per sprite index (canon pixel mask); asteroids touching it just break.
glacr: weapon angles 0/±2/±2 vel 50/52/52/48/48 (port -16..16 all 50); special range 7 (port 40), rel 0. **Now ported (`src/twl/b10.rs`)**: five torpedoes from 0.3·size.y at 0/±2/±2° (TW sign), speeds 50/52/52/48/48, range 60, dmg 2 armour 3, relativity 0.5, 16-frame 45 ms animation; special one torpedo astern from -0.3·size.y, v60 range 7, dmg 1 armour 1, relativity 0. Not matched: nothing known.
yurpa: special 2 attached Ram missiles (5dmg armour5) at (±0.6,0.85)size ±30°, 9000ms, replaced on re-press. Port 6 bolts. **Now ported (`src/twl/b10.rs`)**: missile from the centre (v140 r24 dmg 4 armour 2, game ShotRelativity 0.49 since the ctor passes none); special replaces the two rams (canon ion-cone art `shot_f01`, extracted) glued at (∓0.6, 0.85)·size.x, turned 30° outward, hull velocity, 5 dmg armour 5, gone after 9025 ms or on hitting anything blocking. Not matched: the ram collider is a 16-gon fit to the 22x48 ellipse, and shot-vs-ram uses the engine's AABB circle.

## Group C (sc3 + harra lk_sa owavo)
owavo: canon direct hit -> NO shrapnel (current OK). Canon set_override_control is a stub (mship.cpp:856 IMPLEMENT ME) -> helm lock never applied in TW-Light; port applies 9.05s jam (owner decision). If kept: end on Owa death. Missile relativity 0 canon, port adds vel (sc3.rs:939) ARBITRARY.
vyrin: wake duration should honour Special Frames=100 -> ~7-7.5s (start anim 60x30ms + loop until 5.05s + end anim); port 4.32s (sc3.rs:206,1497). Shield should last weapon_rate 250ms refreshed only by activate_weapon (needs batt); port holds while fire held (sc3.rs:1419). Wake dmg 6 per collision (mass1000 bounce); port 0.5s rehit. Wake kills enemy shots, dies on planet; shield damages asteroids — missing.
clapi: bad-warp test = nearest planet centre within size.x*1.8 = 198px (port planet.radius+collider_r sc3.rs:648). Push-out: target within 198 -> push size.x+target.size.x-dist min10 (port overlap-based sc3.rs:651). Canon softlock bug (owner decision; skip).
harra: lasso missiles relativity 0 (port vel, sc3.rs:1119). partner-death snap uses 90 RADIANS (~±116.6°) canon (sc3.rs:1181 uses 90°). Laser closes on any collidable incl asteroids/planets/shots (port only enemy ships sc3.rs:1172). RechargeAmount>1 => recharge_step reset on firing (mship.cpp:783) — not implemented anywhere (GLOBAL). changethrust skip frame minor.
exqen: barrier is Missile dmg1 armour2: enemy shot takes 1 dmg dies only if armour out; barrier loses armour = shot dmg (port despawns all, sc3.rs:1371). Formation/ring mirrored (TW angles clockwise) sc3.rs:1326,1342. Guard box ±size/3=29px (port 18.5 sc3.rs:1309).
plopl: missile rel 0 (sc3.rs:513). Reflection approx (ENGINE low).
dooco: missile spawns at centre canon; port (0,55) sc3.rs:397.
ktacr/dakvi: mines should not skip Invisible ships (sc3.rs:347,774). dakvi recharge reset (global rule).
xchex: canon swap is stub too (owner decision); if kept end on death.
GLOBAL: SC3 shots inherit 100% ship vel (sc3.rs:265,294); canon shot_relativity default 0 in TW-Light (0.114 TW-2006 server.ini); HomingMissile hard-codes 0. Shot armour/shot-vs-shot not modelled.
lk_sa clean.

## b1+b2
shared: lasers ray_ships hit only ships (MISSING med). steer_homing_projectiles target None -> picks nearest (ship.rs:11459); canon flies straight (artem earc2 batde dragr).
1-dmg lasers despawn shots outright (aktgu b1~805, chmba b1~2625, djila b2~2107/548, earc2). crore/conca blasts kill all shots (canon ceil(12(1-r^4)), ceil(4..)).
batde: missile rel 0 (b1~1637). lured missile survives cloud death (b1~878), then no target. field ignores massed shots.
choex: PullForce int -> 1 (port 1.5 b2~745,753,763) HIGH. asteroid missile rel0 (b2~636). debris ignores creator 1s. no 16 cap. can hit own ship.
deees: drainable() wrong (b2~1867-2032): canon immune = crewPanelColor green<225: aritr quawr slypr xxxas xxxma yevme taule (+phepa raame utwde state); deees itself drainable. 1s death fade w/ revive. warriors armour2 shootable. age guard 0.2s arbitrary.
earc2: fusion speed/range include inherited vel (b2 2485-2553); canon changeDirection resets vel=v*unit, distance uses v.
conho: torpedo rel0 (b2~1498). shield absorbs only normal dmg.
bipka: recharge ~half canon (each hull 2/150ms combined) b1 1923-2160 (med conf). lone hull keeps half batt max 10. first shot right hull.
crore: repulsor accelerates shots by p + changeDirection 20% rule (b2 1688-1779). shell destroyed by fire blasts.
ayrbs: autoguns target shots/asteroids. dead parts non-collidable.
bahbu: nummines decremented only on pickup (canon quirk) (b1 1534-1607). mine default relativity.
alckr: time slow global vs speeding alchero (ENGINE). mass*t.
aritr: half-damage refund skipped on lethal (also bogce). traps stack.
chmba: twin missiles same tick count 1 mark (b1~1899).
dragr/crapl/ducla/clofl/aktgu: low.
clean: bubex bogce conca djila.

## b3+b4  (TW per-frame logic 25ms; b4 TW_FRAME 0.025 correct)
koaja: missile burn accel/mass added per frame w/o frame_time => 0.01152 px/ms per 25ms frame ≈461 u/s^2; port ~11520 (b4.rs:1829) HIGH. ignition 550ms.
estgu: EstionShot relativity 0 (b3.rs:750 passes vel) HIGH. enemy shots pass through platforms damaging each frame (b3.rs:770). platforms collide w/ each other, push ships; explode on owner death.
impka: blade residualDamage model floor(d)+1 when crossing 1; hits all objects along beam (b4.rs:836). half-split on kill.
gluse: Mode1 tags any object (b3.rs:2446). 64-step homing.
geror: blast damages every object incl own missiles, pushes massed objects (b3.rs:2128); warhead armour 3 shootable (b3.rs:2038).
garty: charge shot kills any non-ship non-planet incl shots (b3.rs:1596). StartC moves w/ muzzle. repulsar pushes asteroids.
gerhe: moron carrier solid mass15 blocks weapons (b3.rs:1693). rebuild direction from old hero pos (b3.rs:1754). shakeoff per-frame threshold.
fweav: crystal armour1 TimedShot collides w/ everything (b3.rs:1328).
fiear: planet push nv=-specialVelocity*0.1*rc w/o my_vel (b3.rs:991). camera follow missile; repulsor affects any non-own object.
kahbo: boomerangs vs planets (small/medium die, large bounce), vs enemy shots (b4.rs:1595). knockback masses.
korsn: special not gated by special_recharge — stops ship every frame (b4.rs:1891).
jygst: bubbles mass1, pop only non-zero dmg, hit by lasers, drift after ship death; note pull any massed, MAX_SPEED; distance real random(26.67).
jnkla: lasers keep cloaked target (b4.rs:1093); missiles mark any object; lasers stop at planets (ray_hit no planets; also jurcu, impka).
ilwsp: web mines hit asteroids (stop .5s), planets, specials (b4.rs:700).
glads: lasers ignore planets/shots (b3.rs:2299).
earc3: PD can target planets; beam stops at first object.
forsh: shockwave hits LAYER_SPECIAL and chains. klidr: SpecialRate 7.5 trunc. jurcu portal.
b3.rs:84-101 stale ini patch.
clean: fopsl herex ktesa.

## b5+b6 (mostly close to canon)
relativity default shot_relativity: mekpi rock b5.rs:723, narlu gas b5.rs:1046 (vel*relativity incl lead), ostdi missile b5.rs:1480 add full vel -> wrong. Explicit values correct elsewhere.
crew-diff damage handlers: raame scales normal only by phase/50 (b6.rs:1115); staba batt absorbs normal only (b6.rs:2173); radfi batt from -4*normal (b6.rs:1289).
nisha: nisha_drive rewrites speed_max/target_omega each tick (b5.rs:1213) erasing limpet slowdowns & sefy hook; canon handle_speed_loss reduces both forms' stored values. HIGH.
ostor: warhead safe cone abs(iround(diff))>safeAngle => spared only <0.5rad, no wrap (b5.rs:1676,1717). wiggle normal not normalized (scales w/ speed |v|~0.5-0.72 px/ms) (b5.rs:1636) and mirrored (-vy,vx) y-down. warhead not weapon-blocking; asteroid detonate.
raame: no latch while phased (phase<=10) (b6.rs:1146); collision exemption w/ grabbed; suck dmg normal not direct (b6.rs:1179); kick applies to target.
qlore/staba range: centre distance only (b5.rs:2095,2111; b6.rs:2188,2221,2235). target LAYER_SPECIAL & planets (low). qlore limpet w/o target vel +x (low).
taubo: decoy retargets ships' target too; revert leaves dead target (b6.rs:2409). damage fractional lifetime ratio (b6.rs:2595).
sefn2: arm model (ENGINE). samat: crew 900 vs 30x30 armour; wreck on death; relocate; kills any non-ship.
mekpi/phepa/oliha laser persistence (ENGINE low); lasers delete armoured shots.
quasi: retarget ships too; engine hits asteroids 5.
moisp/quawr/strsc homing 64-step quantization; strsc Mode1 markers tag any object; TechMissile keeps homing on cloaked tagged.
oliha arms start 0 swing; ostdi teleport kill any massed collision; own target invisible -> drain no swap.
sefna/sefn2 hook not weapon-blocking.
clean: narlu(except rel) panav phepa plala rekas radfi moisp.

## b7+b8
S1 HotspotRate (shared). S2 recharge (R+1). S3 relativity: agent claims TW-Light server.ini ShotRelativity=0.49 (CHECK vs timewarp-2006 0.114); b8 uses 0.5 for virli b8.rs:1382, yusra 2299, zeksh wave 2507.
S5 phased ships (tauhu jumpspace, tausl sliding) still take hand-written distance-damage (b7 ray_hit b7.rs:537, fiend waves, telno bubble, tulra bombs, b8 laser_trace); canon handle_damage returns 0.
xxxma: DartThrust 1.50 read as int => 1 px/ms (b8.rs:1909,1957) HIGH. recoil on any collision; mines ignore asteroids.
yevme: double turn rate when shield not steered (brace bug shpyevme.cpp:149,185) HIGH (canon faithful?). saber tap-strafe dodge missing (4 batt, +250 sideways uncapped).
taume: forward thrust taper accel*(vmax - vl/1.5)/vmax (shptaume.cpp:201) missing (b7.rs:1018).
tautu: missiles inherit 1.49x (rel 0.49 + creator vel) (b7.rs:1338). shield rises on any handle_damage (b7.rs:1396). don't reset drain timer on shield (b7.rs:1425).
tauda: special missile rel 0.49 (b7.rs:661).
tulra: immune all fuel sap (shptulra.cpp:266; generic FuelSap ship.rs:11955). ram device solid body w/ ship mass (b7.rs:1837 sensor). planet contact.
trige: turret mass-5 solid body velocity averaging (b7.rs:1712 sensor). angularSpeed starts 0.5 (b7.rs:282).
taufi: handle_damage random reduction (deg/rad mix) dmg*(a+(1-a)rand) a≈.75-1. first sap timing.
tauhu: dart dmg *(1-d/range)^0.2 fractional (b7.rs:955). weapon_side/angle random start.
telno: cloaked target -> fire straight ahead (b7.rs:1519). missile/bubble consumed by asteroids/planets.
xilcr: locked orbiter moves 2x (pos += vel*dt in calculate). bent shots vel rebuilt v*unit(angle). 
venke: flame hurts/absorbs shots & asteroids, never dies (b8.rs:1265).
utwde: pods along attacker shot direction (ENGINE). yusra spear sticks asteroids. xxxas assimilation from any damage.
clean: tausl tauto tougr uosli velcr vuvji virli zeksh.

## Owner decisions (2026-12-13)
- Bugs in TW-Light's own code: implement the clearly intended behaviour, not the bug (Owa/Xchagger control
  effects stay working; degree/radian mix-ups fixed; int-truncated ini values use the ini value).
- Arena: keep the current arena (6000 map, random-quadrant planet, fixed spawns, 8 asteroids) as the
  default; add a setting for the canonical TW-Light arena.
- Melnorme: smooth charge (up to 6x over 10 s) is an approved exception, like Chenjesu shard randomness.
- Physics: match the original fully (HotspotRate, soft speed cap, elastic no-spin collisions, 64-step
  turning, 0.49 shot relativity, rates).

## Progress

### Phase 1 — engine (done)
- Rates: weapon/special/recharge use canon `(x+1)*50 ms`, with the cooldown kept as an accumulator
  (`+= rate`, decremented only while > 0), so fractional ini rates and timing carry over.
- Battery: starts at ini `Batt`; recharge timer runs only while below max; firing restarts it when
  `RechargeAmount > 1` (ability dispatch and, for the sc3/twl ports, `ship::recharge_reset_on_fire`).
- Thrust: `HotspotRate` divides acceleration; canon `_accelerate` soft cap (no hard clamp), with the
  nearest-planet gravity-whip cap. Avian `ConstantLocalForce` replaced by `ship::ThrustForce`, applied
  in `apply_ship_motion` after the game systems.
- Turning: 64 headings, with the canon turn accumulator (`TurnStep`).
- Collisions: ships are rotation-locked, elastic (restitution 1, no friction); asteroids elastic.
- Planet: gravity 288 wu/s² linear, whip 0.5 / 0.25 px/ms; contact damage `ceil(crew/3)` direct, no
  grind.
- Shots: inherit 0.49 of the ship's velocity (homing/limpet 0, pkufu/ilwav full), are massless sensors
  (no shove), die with their ship; damage zones accumulate fractional damage.
- `[Special] Damage` used for special damage; Mmrxf Y-form rate from its ini.
- Arena setting (menu chip "Arena"): Classic (default) or Canon — 3840 map, centred planet, random
  spawns (also for fleet-melee reinforcements), 4 rocks at 50/100/150 with mass 10–19 and no spin.
  Part of the online room key, so only matching players meet.

- Online: the Arena and Steering settings are both part of the signaling room key (steering was never
  synced before; a mismatch would desync).
- Note: the default Steering setting is Inertial (impact spin, momentum turning). The canon 64-step
  turning and no-spin collisions apply under Steering: Classic / Default.

Verification: full ship sweep 142/154 pass (all remaining FAILs were failing before, except tulra —
elastic hull bounce now knocks the target away before the ram fires; canon makes the ram device a solid
body, Phase 3). ktacr/xchex/yehte/neccr needed an offset target: their twin guns straddle the narrow
test target now that ships no longer spin on contact. Rollback synctest (8-frame) 0 mismatches and
peers identical for earcr/spael, kzedr/chebr, tulra/yehte, the heist, and Canon arena + Classic
steering (earcr/spael, kzedr/mmrxf).

### Still open in the engine
- Mass-0 ships (batde deees neodr vezba) should pass through other bodies; currently mass 1.
- ~~Shot-vs-shot collisions and projectile armour (Phase 2).~~ Done: enemy shots collide and trade armour, beams burn shots (`8d0b4725`, `360ccf99`).
- Relativity in the sc3/twl ports is still per-call (Phase 3, per ship).

### Per-ship fixes (Phase 3, in progress)
- thrto: afterburner flame is now the canon stationary puff — 2 damage on contact, vanishes when
  touched, 3.9 s life (was a 1 dps zone that a passing ship shrugged off after the zone-damage fix).
  The Thraddash ultimate's inferno trail keeps its old 64 dps per puff.
- slypr: lightning is the canon `SlylandroLaserNew` — one bolt at a time, 1.2 s, re-rolled 16 times,
  up to 8 jagged 40–55 px segments steering at the nearest enemy, 1 damage per strike and +0.48 s age
  per hit; strikes ships, asteroids and shots.
