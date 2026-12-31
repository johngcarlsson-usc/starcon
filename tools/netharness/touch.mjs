// Touch controls test: a phone-sized page with real multi-touch (CDP).
// For every steering scheme it holds the steering finger, presses FIRE
// with a second finger at the same time, and checks that both register and
// that the ship turns and moves the way the scheme says. Also: buttons are
// ignored while hidden, a very short tap counts, one thumb slides between
// FIRE and SPEC, the settings page picks a scheme, aim help, and the ships that move
// their own way (Arilou, Andro Blazer, Supox). One to two minutes.
//
//   node tools/netharness/touch.mjs [--dist=DIR] [--out=DIR] [--only=fly,tilt]
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { createRequire } from 'node:module';
const { chromium } = createRequire(import.meta.url)('playwright');

const args = Object.fromEntries(process.argv.slice(2).map((a) => { const [k, v] = a.replace(/^--/, '').split('='); return [k, v ?? '1']; }));
const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname), '../..');
const DIST = path.resolve(args.dist ?? path.join(ROOT, 'target/netharness-dist'));
const OUT = path.resolve(args.out ?? path.join(ROOT, 'target/touch-out'));
const PORT = Number(args.port ?? 8094);
fs.mkdirSync(OUT, { recursive: true });
const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json', '.png': 'image/png' };
const server = http.createServer((req, res) => {
  const p = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  fs.readFile(path.join(DIST, p === '/' ? 'index.html' : p), (e, d) => {
    if (e) { res.writeHead(404).end(); return; }
    res.writeHead(200, { 'content-type': MIME[path.extname(p === '/' ? '.html' : p)] ?? (p === '/' ? 'text/html' : 'application/octet-stream') });
    res.end(d);
  });
});
await new Promise((r) => server.listen(PORT, '127.0.0.1', r));
const browser = await chromium.launch({ args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist', '--autoplay-policy=no-user-gesture-required'] });

const FIRE = 8, SPECIAL = 16, THRUST = 4;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];

async function open(scheme, { w = 844, h = 390, name = scheme, help = 0, ship = 'earcr' } = {}) {
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 1, hasTouch: true, isMobile: true });
  const page = await ctx.newPage();
  const t = { page, w, h, name, now: null, panics: 0, lines: 0, fails: [] };
  page.on('console', (m) => {
    const s = m.text();
    if (/panicked at/.test(s)) { t.panics++; t.fails.push(s.slice(0, 200)); }
    const x = s.match(/touch: scheme=(\w+) fingers=(\d+) buttons=(\d+) turn=(\S+) aim=\((\S+),(\S+)\) fwd=\((\S+),(\S+)\) vel=\((\S+),(\S+)\) max=(\d+) pos=\((\S+),(\S+)\) taps=(\d+) enemy=\((\S+),(\S+)\) turret=(\S+) shot=\((\S+),(\S+)\)/);
    if (x) {
      const n = x.slice(2).map(Number);
      t.now = { scheme: x[1], fingers: n[0], buttons: n[1], turn: n[2], aim: [n[3], n[4]], fwd: [n[5], n[6]], vel: [n[7], n[8]], max: n[9], pos: [n[10], n[11]], taps: n[12], enemy: [n[13], n[14]], turret: n[15], shot: [n[16], n[17]] };
      t.lines++;
    }
  });
  t.cdp = await ctx.newCDPSession(page);
  t.fingers = new Map();
  const points = () => [...t.fingers].map(([id, [x, y]]) => ({ id, x, y }));
  t.down = async (id, x, y) => { t.fingers.set(id, [x, y]); await t.cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: points() }); };
  t.move = async (id, x, y) => { t.fingers.set(id, [x, y]); await t.cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: points() }); };
  // touchEnd lists the finger that lifts, not the ones that stay.
  t.up = async (id) => { const [x, y] = t.fingers.get(id); t.fingers.delete(id); await t.cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [{ id, x, y }] }); };
  // `check` must hold right now; `reach` may take a while (slow machines
  // run the simulation slower than real time).
  t.check = (what, ok) => { if (!ok) t.fails.push(`${what} — ${JSON.stringify(t.now)}`); };
  t.reach = async (what, ok) => { for (let i = 0; i < 60 && !ok(); i++) await sleep(100); t.check(what, ok()); };
  t.fresh = async () => { const l = t.lines; for (let i = 0; i < 60 && t.lines < l + 2; i++) await sleep(50); };
  // Button centres (see button_place / cluster_offset in mobile_controls.rs).
  const [r, b] = w < h ? [16, 150] : [144, 16];
  t.at = (d, right, bottom) => [w - r - right - d / 2, h - b - bottom - d / 2];
  await page.goto(`http://127.0.0.1:${PORT}/?touchtest=${ship},druma&touch=${scheme}&aimhelp=${help}&steer=classic`);
  for (let i = 0; i < 400 && !t.now; i++) await sleep(100);
  if (!t.now) t.fails.push('never got into the match');
  await sleep(300);
  return t;
}

const dot = (a, b) => a[0] * b[0] + a[1] * b[1];
const speed = (v) => Math.hypot(...v);

async function scheme(name) {
  const t = await open(name);
  if (!t.now) return t;
  const { w, h } = t;
  const fire = t.at(88, 0, 0), go = t.at(80, 4, 98);
  // Controls are hidden until the first touch; that one brings them up.
  await t.down(9, w * 0.5, h * 0.4); await t.up(9); await t.fresh();
  const p0 = [150, h - 120];
  const start = t.now.fwd;
  // Steer toward whichever side is a right angle from the current heading.
  const side = [start[1], -start[0]]; // to the ship's right
  const stick = (v, len) => [p0[0] + v[0] * len, p0[1] - v[1] * len];
  if (name === 'tilt') {
    // 15 degrees to the player's right, whichever way the phone is held.
    await t.page.evaluate(() => {
      const a = (screen.orientation.angle * Math.PI) / 180;
      window.dispatchEvent(new DeviceOrientationEvent('deviceorientation', { alpha: 0, gamma: 15 * Math.cos(a), beta: 15 * Math.sin(a) }));
    });
    await sleep(100); await t.fresh();
    await t.reach('tilting turns right', () => t.now.turn < -0.4 && dot(t.now.fwd, start) < 0.999);
    t.check('tilting alone does not thrust', !(t.now.buttons & THRUST));
    await t.down(1, 120, h - 150); await t.fresh();
    await t.reach('holding the left side thrusts', () => t.now.buttons & THRUST);
    await t.up(1); await t.fresh();
    await t.reach('letting go coasts', () => !(t.now.buttons & THRUST));
    await t.down(1, 82, h - 82); await t.fresh();
    await t.reach('GO thrusts', () => t.now.buttons & THRUST);
  } else if (name === 'follow') {
    // The camera frames both ships, so go for a corner far from ours.
    await t.down(1, w * 0.5, h * 0.5); await t.move(1, w * 0.45, h - 40); await sleep(1500); await t.fresh();
    await t.reach('ship faces the finger', () => dot(t.now.fwd, t.now.aim) > 0.95);
    await t.reach('ship heads for the finger', () => t.now.buttons & THRUST && speed(t.now.vel) > 20);
  } else {
    await t.down(1, ...p0);
    if (name === 'twostage' || name === 'go') {
      await t.move(1, ...stick(side, 30)); await sleep(1200); await t.fresh();
      await t.reach('light push turns', () => dot(t.now.fwd, side) > 0.95);
      t.check('light push does not thrust', !(t.now.buttons & THRUST) && speed(t.now.vel) < 60);
    }
    if (name === 'turn') {
      await t.move(1, p0[0] + 50, p0[1] - 30); await sleep(300); await t.fresh();
      await t.reach('leaning right turns right and thrusts', () => t.now.turn < -0.4 && t.now.buttons & THRUST);
    } else {
      await t.move(1, ...stick(side, 56));
      if (name === 'go') await t.down(3, ...go);
      await sleep(1800); await t.fresh();
      await t.reach('ship points along the stick', () => dot(t.now.fwd, side) > 0.9);
      await t.reach('ship travels along the stick', () => dot(t.now.vel, side) > 0.6 * t.now.max);
      if (name === 'fly') {
        // Ask for the opposite of the drift's sideways part: it must cancel.
        const up = start;
        await t.move(1, ...stick(up, 56)); await sleep(2600); await t.fresh();
        await t.reach('drift is cancelled', () => dot(t.now.vel, up) > 0.6 * t.now.max && Math.abs(dot(t.now.vel, side)) < 0.25 * t.now.max);
      }
      if (name === 'go') { await t.up(3); }
    }
  }
  // The point of it all: a second finger fires while the first steers.
  if (name === 'twin') {
    const [x, y] = [w - 144 - 62, h - 16 - 62];
    const aim = (len) => t.move(2, x - side[0] * len, y + side[1] * len);
    await t.down(2, x, y); await aim(34); await sleep(1300); await t.fresh();
    await t.reach('right stick aims while the left is held', () => t.now.fingers === 2 && dot(t.now.fwd, side) < -0.9);
    t.check('a part push does not fire', !(t.now.buttons & FIRE));
    t.check('facing away from the left stick coasts', !(t.now.buttons & THRUST) && dot(t.now.vel, side) > 0);
    await aim(56); await t.fresh();
    await t.reach('a full push fires', () => t.now.buttons & FIRE && !(t.now.buttons & THRUST));
  } else {
    await t.down(2, ...fire); await t.fresh();
    await t.reach('FIRE works while steering', () => t.now.fingers === 2 && t.now.buttons & FIRE);
    await t.reach('steering continues while firing', () => speed(t.now.aim) > 0.9 || Math.abs(t.now.turn) > 0.3);
  }
  await t.page.screenshot({ path: path.join(OUT, `${name}.png`) });
  await t.up(2); await t.fresh();
  await t.reach('FIRE stops when lifted, steering stays', () => !(t.now.buttons & FIRE) && (speed(t.now.aim) > 0.9 || Math.abs(t.now.turn) > 0.3));
  await t.up(1);
  return t;
}

async function buttons() {
  const t = await open('aim', { name: 'buttons', w: 390, h: 844 });
  if (!t.now) return t;
  const fire = t.at(88, 0, 0), spec = t.at(70, 98, 0);
  await t.down(1, 195, 300); await t.up(1); await t.fresh();
  const taps = t.now.taps;
  for (let i = 0; i < 5; i++) { await t.down(1, ...fire); await t.up(1); await sleep(300); }
  await t.fresh();
  t.check(`5 instant taps are 5 shots (had ${taps})`, t.now.taps === taps + 5);
  await t.down(1, ...fire); await t.fresh();
  await t.reach('fire held', () => t.now.buttons === FIRE);
  await t.move(1, (fire[0] + 44 + spec[0]) / 2 - 22 - 5, fire[1] + 10); await t.fresh();
  await t.move(1, ...spec); await t.fresh();
  await t.reach('slid to special', () => t.now.buttons === SPECIAL);
  await t.move(1, fire[0] - 49, fire[1] + 6); await t.fresh();
  await t.reach('one thumb between them holds both', () => (t.now.buttons & (FIRE | SPECIAL)) === (FIRE | SPECIAL));
  await t.up(1);
  await t.page.screenshot({ path: path.join(OUT, 'portrait.png') });
  // Set > Touch controls > Turn stick, close, then hide the controls.
  const tap = async (x, y) => { await t.down(1, x, y); await sleep(150); await t.up(1); await sleep(350); };
  await tap(74, 31);
  await t.page.screenshot({ path: path.join(OUT, 'settings-portrait.png') });
  await tap(160, 247);
  await tap(220, 247); await t.fresh();
  await t.page.screenshot({ path: path.join(OUT, 'settings-touch-portrait.png') });
  await t.reach('the touch page picks a scheme', () => t.now.scheme === 'turn');
  await tap(74, 31);
  await t.down(1, 31, 31); await sleep(100); await t.up(1); await sleep(300);
  await t.down(1, ...fire); await t.fresh();
  t.check('hidden buttons do nothing', !t.now.buttons);
  await t.up(1);
  return t;
}

async function help() {
  const t = await open('fly', { name: 'aimhelp', help: 1 });
  if (!t.now) return t;
  const fire = t.at(88, 0, 0);
  await t.down(9, t.w * 0.5, t.h * 0.4); await t.up(9);
  // Turn away from the enemy first.
  await t.down(1, 150, t.h - 120); await t.move(1, 150 - t.now.enemy[0] * 50, t.h - 120 + t.now.enemy[1] * 50);
  await sleep(1300); await t.up(1); await t.fresh();
  await t.reach('faces away first', () => dot(t.now.fwd, t.now.enemy) < -0.8);
  await t.down(2, ...fire); await sleep(1500); await t.fresh();
  await t.reach('holding FIRE turns to the enemy', () => dot(t.now.fwd, t.now.enemy) > 0.97);
  t.check('without thrusting', !(t.now.buttons & THRUST));
  await t.up(2);
  // The settings panel fits, and fingers on it don't reach the controls.
  await t.down(3, 74, 31); await sleep(150); await t.up(3); await sleep(500);
  await t.page.screenshot({ path: path.join(OUT, 'settings.png') });
  await t.down(3, 150, t.h / 2); await t.fresh();
  t.check('settings panel swallows touches', t.now.fingers === 1 && speed(t.now.aim) === 0 && !t.now.buttons);
  await t.up(3); await sleep(200);
  await t.down(3, 160, 230); await sleep(150); await t.up(3); await sleep(400);
  await t.page.screenshot({ path: path.join(OUT, 'settings-touch.png') });
  return t;
}

// Ships that move their own way under an aimed stick.
async function special(ship) {
  const t = await open(ship === 'supbl' ? 'aim' : 'twostage', { name: ship, ship });
  if (!t.now) return t;
  await t.down(9, t.w * 0.5, t.h * 0.4); await t.up(9); await t.fresh();
  const p0 = [150, t.h - 120], spec = t.at(70, 98, 0);
  const f = t.now.fwd, side = [f[1], -f[0]];
  const stick = (v, len) => [p0[0] + v[0] * len, p0[1] - v[1] * len];
  if (ship === 'arisk') { // inertialess: full speed or dead stop
    await t.down(1, ...p0); await t.move(1, ...stick(side, 30)); await sleep(1000); await t.fresh();
    t.check('light push turns without moving', dot(t.now.fwd, side) > 0.95 && speed(t.now.vel) < 1);
    await t.move(1, ...stick(side, 56)); await sleep(400); await t.fresh();
    await t.reach('full push flies at full speed', () => dot(t.now.vel, side) > 0.9 * t.now.max);
    await t.up(1); await t.fresh();
    await t.reach('stops dead when let go', () => speed(t.now.vel) < 1);
  } else if (ship === 'andgu') { // Blazer: always thrusting, for as long as the battery lasts
    await t.down(1, ...p0); await t.move(1, ...stick(side, 30));
    await t.reach('light push turns', () => dot(t.now.fwd, side) > 0.95);
    t.check('without thrusting', speed(t.now.vel) < 60);
    await t.down(2, ...spec); await sleep(100); await t.up(2);
    await t.reach('Blazer flies where it points by itself', () => dot(t.now.vel, side) > 150 && !(t.now.buttons & THRUST));
    const v = dot(t.now.vel, f);
    await t.move(1, ...stick(f, 30));
    await t.reach('and a light push steers it', () => dot(t.now.vel, f) > v + 100);
    await t.up(1);
  } else if (ship === 'orzne') { // SPEC + stick turns the turret, not the ship
    await t.down(2, ...spec); await t.down(1, ...p0); await t.move(1, ...stick(side, 56)); await sleep(1500); await t.fresh();
    await t.reach('SPEC + stick points the turret there', () => Math.abs(t.now.turret + Math.PI / 2) < 0.08);
    t.check('the ship neither turns nor flies off', dot(t.now.fwd, f) > 0.99 && speed(t.now.vel) < 20);
    await t.move(1, ...stick([-side[0], -side[1]], 56));
    await t.reach('and follows to the other side', () => Math.abs(t.now.turret - Math.PI / 2) < 0.08);
    await t.page.screenshot({ path: path.join(OUT, 'orzne.png') });
    await t.up(1); await t.up(2);
  } else if (ship === 'fiear') { // FIRE held: the missile goes where the ship points
    await t.down(1, ...p0); await t.move(1, ...stick(f, 30)); await t.down(2, ...t.at(88, 0, 0));
    await t.reach('missile leaves along the nose', () => dot(t.now.shot, f) > 0.9);
    await t.move(1, ...stick(side, 30));
    await t.reach('turning with FIRE held steers the missile', () => dot(t.now.shot, side) > 0.9);
    await t.up(1); await t.up(2);
  } else { // Supox: Special slides sideways
    await t.down(2, ...spec); await t.down(1, ...p0); await t.move(1, ...stick(side, 56)); await sleep(1200); await t.fresh();
    await t.reach('Special + stick slides without turning', () => dot(t.now.fwd, f) > 0.99 && dot(t.now.vel, side) > 50);
    await t.up(1); await t.up(2);
  }
  return t;
}

const all = ['fly', 'aim', 'twostage', 'go', 'twin', 'follow', 'tilt', 'turn'];
const names = args.only ? args.only.split(',') : [...all, 'buttons', 'aimhelp', 'arisk', 'andgu', 'supbl', 'orzne', 'fiear'];
const jobs = [...names];
await Promise.all(Array.from({ length: Number(args.par ?? 4) }, async () => {
  for (let n; (n = jobs.shift());) {
    const t = await (n === 'buttons' ? buttons() : n === 'aimhelp' ? help() : ['arisk', 'andgu', 'supbl', 'orzne', 'fiear'].includes(n) ? special(n) : scheme(n)).catch((e) => ({ name: n, fails: [e.message] }));
    results.push(t);
    console.log(t.fails.length ? 'FAIL' : 'ok  ', t.name, t.fails.join('\n       '));
    await t.page?.context().close();
  }
}));
await browser.close();
server.close();
process.exit(results.some((r) => r.fails.length) ? 1 : 0);
