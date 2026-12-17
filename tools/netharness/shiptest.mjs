// Ship verification: for each ship, run the `shiptest=` scripted match
// (src/detcheck.rs) — the ship faces a passive target 320 units ahead,
// holds fire, pulses special, then holds both — and report what each
// phase did: battery spent, damage dealt to the target, own crew change,
// live shot count, distance moved. Screenshots at each phase midpoint.
//
//   node tools/netharness/shiptest.mjs --ships=dooco,lk_sa [--target=earcr]
//        [--par=3] [--rollback=8] [--dist=DIR] [--out=DIR] [--noscen] [--opt=d=150]
//        [--throttle=4] [--fxdt=0.015625]
//
// Per-ship setups and expectations live in scenarios.mjs (closer range,
// thrusting, asteroids, battery refills, a bigger target...). Every run
// is checked against its expectations and printed as PASS or FAIL; ships
// without a scenario get the default check (fire does something, and
// some phase damages the target). --noscen runs the plain default setup
// with no checks.
//
// --rollback=K also runs SyncTest (rollback K ticks every tick) and
// reports mismatches. Exit 0 = all ran; 1 = a panic / mismatch; 2 = a
// run didn't finish.
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { createRequire } from 'node:module';

import { SCENARIOS, DEFAULT_EXPECT } from './scenarios.mjs';

const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const args = Object.fromEntries(
  process.argv.slice(2).map((a) => {
    const [k, ...rest] = a.replace(/^--/, '').split('='); const v = rest.length ? rest.join('=') : undefined;
    return [k, v ?? '1'];
  }),
);
const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname), '../..');
const DIST = path.resolve(args.dist ?? path.join(ROOT, 'target/netharness-dist'));
const OUT = path.resolve(args.out ?? path.join(ROOT, 'target/shiptest-out'));
const SHIPS = (args.ships ?? 'earcr').split(',').filter(Boolean);
const TARGET = args.target ?? 'earcr';
const PAR = Number(args.par ?? 3);
const ROLLBACK = args.rollback ? Number(args.rollback) : 0;
const HTTP_PORT = Number(args.httpPort ?? 8092);
const TIMEOUT_S = Number(args.timeout ?? 180);
// --throttle=N: CPU-throttle each page N× (CDP), so frames run several
// fixed ticks each and SyncTest rollbacks land on uneven ticks.
// --fxdt=S: advance a fixed S seconds per frame (src/fxlab.rs), e.g.
// 0.015625 = exactly one tick per frame, 0.03125 = two.
const THROTTLE = Number(args.throttle ?? 0);
const FXDT = args.fxdt;
// Phase windows (ticks) — keep in sync with SHIPTEST_PHASES in detcheck.rs.
const PHASES = [
  ['fire', 40, 340],
  ['special', 380, 700],
  ['both', 740, 1000],
];
// Whole scripted run, including the rests between phases (a bomb that
// goes off after fire is released lands there). Used by `all:` checks.
const ALL_PHASE = ['all', 40, 1000];
fs.mkdirSync(OUT, { recursive: true });

const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.png': 'image/png', '.ttf': 'font/ttf', '.ogg': 'audio/ogg', '.wav': 'audio/wav' };
const server = http.createServer((req, res) => {
  const p = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  const f = path.join(DIST, p === '/' ? 'index.html' : p);
  if (!f.startsWith(DIST)) { res.writeHead(403).end(); return; }
  fs.readFile(f, (err, data) => {
    if (err) { res.writeHead(404).end(); return; }
    res.writeHead(200, { 'content-type': MIME[path.extname(f)] ?? 'application/octet-stream' });
    res.end(data);
  });
});
await new Promise((r) => server.listen(HTTP_PORT, '127.0.0.1', r));
const browser = await chromium.launch({
  args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist', '--autoplay-policy=no-user-gesture-required'],
});

async function runShip(job) {
  const { code, label, opt, target } = job;
  const ctx = await browser.newContext({ viewport: { width: 900, height: 600 } });
  const page = await ctx.newPage();
  if (THROTTLE > 1) {
    const cdp = await ctx.newCDPSession(page);
    await cdp.send('Emulation.setCPUThrottlingRate', { rate: THROTTLE });
  }
  const rows = [];
  const panics = [];
  const synctest = [];
  let done = false;
  const shotAt = new Map(PHASES.map(([n, a, b]) => [n, Math.floor((a + b) / 2)]));
  const pending = [];
  const log = fs.createWriteStream(path.join(OUT, `${label}.log`));
  page.on('console', (m) => {
    const t = m.text();
    log.write(t + '\n');
    if (/panicked at/.test(t)) panics.push(t.slice(0, 400));
    if (/synctest: (checked|MISMATCH|  orig|  resim)/.test(t)) synctest.push(t.replace(/%c/g, '').replace(/\s*color:.*$/, ''));
    if (/detcheck: done/.test(t)) done = true;
    const r = t.match(/shiptest: tick=(\d+) phase=(\w+) a_crew=(-?\d+) a_batt=(-?\d+) b_crew=(-?\d+) b_batt=(-?\d+) shots=(\d+) sim=(\d+) a_pos=\((-?\d+),(-?\d+)\) b_pos=\((-?\d+),(-?\d+)\)/);
    if (r) {
      const row = { jam: Number(t.match(/ jam=(\d+)/)?.[1]), tick: +r[1], phase: r[2], aCrew: +r[3], aBatt: +r[4], bCrew: +r[5], bBatt: +r[6], shots: +r[7], sim: +r[8], ax: +r[9], ay: +r[10], bx: +r[11], by: +r[12] };
      row.turbo = Number(t.match(/ turbo=(\d+)/)?.[1]);
      row.strikes = Number(t.match(/ strikes=(\d+)/)?.[1]);
      row.broken = t.includes(' broken=true');
      row.intercepted = Number(t.match(/ intercepted=(\d+)/)?.[1]);
      row.volleys = Number(t.match(/ volleys=(\d+)/)?.[1]);
      row.launched = Number(t.match(/ launched=(\d+)/)?.[1]);
      row.stopped = Number(t.match(/ stopped=(\d+)/)?.[1]);
      row.obscured = t.includes(' obscured=true');
      row.released = t.includes(' released=true');
      row.cuts = Number(t.match(/ cuts=(\d+)/)?.[1]);
      row.shattered = t.includes(' shattered=true');
      rows.push(row);
      for (const [name, at] of shotAt) {
        if (row.tick >= at) {
          shotAt.delete(name);
          pending.push(page.screenshot({ path: path.join(OUT, `${label}-${name}.png`) }).catch(() => {}));
        }
      }
    }
  });
  const q = new URLSearchParams({ shiptest: `${code},${target}`, detcheck: '1000', seed: '7' });
  if (opt) q.set('stopt', opt);
  if (ROLLBACK) q.set('detrollback', String(ROLLBACK));
  if (FXDT) q.set('fxdt', FXDT);
  await page.goto(`http://127.0.0.1:${HTTP_PORT}/?${q}`);
  const deadline = Date.now() + TIMEOUT_S * 1000;
  while (Date.now() < deadline && !done && panics.length === 0) await new Promise((r) => setTimeout(r, 500));
  await Promise.all(pending);
  await ctx.close();

  const phases = {};
  for (const [name, a, b] of [...PHASES, ALL_PHASE]) {
    const win = rows.filter((x) => x.tick >= a && x.tick <= b);
    if (!win.length) continue;
    const first = rows.filter((x) => x.tick <= a).pop() ?? win[0];
    const last = win[win.length - 1];
    let spent = 0;
    let prev = first.aBatt;
    for (const x of win) { if (x.aBatt < prev) spent += prev - x.aBatt; prev = x.aBatt; }
    phases[name] = {
      // Take one sample per tick, even when SyncTest replays it.
      jamSamples: new Set(win.filter((x) => x.jam > 0).map((x) => x.tick)).size,
      jamReported: win.every((x) => Number.isFinite(x.jam)),
      passes: Math.max(...win.map((x) => x.turbo)),
      strikes: Math.max(...win.map((x) => x.strikes)),
      broken: win.some((x) => x.broken),
      intercepted: Math.max(...win.map((x) => x.intercepted)),
      volleys: Math.max(...win.map((x) => x.volleys)),
      launched: Math.max(...win.map((x) => x.launched)),
      stopped: Math.max(...win.map((x) => x.stopped)),
      obscured: win.some((x) => x.obscured),
      released: win.some((x) => x.released),
      cuts: Math.max(...win.map((x) => x.cuts)),
      shattered: win.some((x) => x.shattered),
      battSpent: spent,
      dmgToTarget: first.bCrew - last.bCrew,
      ownCrew: last.aCrew - first.aCrew,
      maxShots: Math.max(...win.map((x) => x.shots)),
      moved: Math.round(Math.hypot(last.ax - first.ax, last.ay - first.ay)),
      targetMoved: Math.round(Math.hypot(last.bx - first.bx, last.by - first.by)),
      spawned: Math.max(...win.map((x) => x.sim)) - first.sim,
    };
  }
  const mism = synctest.filter((l) => /MISMATCH/.test(l)).length + synctest.reduce((n, l) => n + Number((l.match(/mismatches=(\d+)/) ?? [0, 0])[1]), 0);
  // The first mismatch and its per-body diff (`synctest:   orig/resim`).
  const firstMism = synctest.findIndex((l) => /MISMATCH/.test(l));
  const syncDiff = [];
  if (firstMism >= 0) {
    syncDiff.push(synctest[firstMism]);
    for (const l of synctest.slice(firstMism + 1)) {
      if (!/  (orig|resim) /.test(l) || syncDiff.length > 8) break;
      syncDiff.push(l);
    }
  }
  return { ...job, done, panics, phases, synctestMismatches: ROLLBACK ? mism : null, syncDiff, last: rows[rows.length - 1] ?? null };
}

const CHECKS = {
  dmg: (p) => p.dmgToTarget > 0,
  mirrorHits: (p) => p.volleys === 3 && p.dmgToTarget === 12,
  evadeHall: (p) => p.volleys === 3 && p.dmgToTarget < 12,
  hysteria: (p) => p.dmgToTarget >= 8 && p.dmgToTarget <= 16,
  lightChain: (p) => p.passes === 4 && p.dmgToTarget === 12,
  lightDodge: (p) => p.passes === 1 && p.dmgToTarget === 0 && p.moved > 450,
  stormHit: (p) => p.dmgToTarget === 12,
  sheltered: (p) => p.dmgToTarget === 0 && p.targetMoved < 10,
  threeCuts: (p) => p.dmgToTarget === 12 && p.moved > 450,
  interruptDuel: (p) => p.ownCrew < 0 && p.dmgToTarget < 12,
  dodgeDuel: (p) => p.dmgToTarget < 12,
  daggerHit: (p) => p.dmgToTarget === 12,
  armada: (p) => p.launched === 24 && p.dmgToTarget === 12,
  cover: (p) => p.obscured && p.launched === 0,
  defend: (p) => p.stopped > 0 && p.dmgToTarget < 12,
  evadeSalvo: (p) => p.launched > 0 && p.dmgToTarget === 0,
  hellBite: (p) => p.dmgToTarget === 12 && !p.released,
  released: (p) => p.released,
  metalHit: (p) => p.dmgToTarget === 10,
  pierced: (p) => p.cuts > 0,
  breakHall: (p) => p.shattered && p.volleys === 0,
  oneBite: (p) => p.dmgToTarget === 10,
  bolt: (p) => p.strikes > 0,
  quiet: (p) => p.strikes === 0,
  broken: (p) => p.broken,
  intercept: (p) => p.intercepted > 0,
  clear: (p) => p.jamReported && p.jamSamples === 0,
  jammed: (p) => p.jamSamples >= 8,
  recovered: (p) => p.jamSamples > 0 && p.jamSamples <= 5,
  unharmed: (p) => p.dmgToTarget === 0,
  batt: (p) => p.battSpent > 0,
  shots: (p) => p.maxShots > 0,
  moved: (p) => p.moved > 40,
  tmoved: (p) => p.targetMoved > 40,
  'crew-': (p) => p.ownCrew < 0,
  'crew+': (p) => p.ownCrew > 0,
  active: (p) => p.battSpent > 0 || p.maxShots > 0 || p.dmgToTarget > 0,
  spawn: (p) => p.spawned > 0,
};

// Failed expectations as strings like `fire:dmg`; [] = pass.
function verdict(r) {
  if (!r.expect) return [];
  const fails = [];
  for (const [phase, checks] of Object.entries(r.expect)) {
    for (const c of checks) {
      const pool = phase === 'any' ? PHASES.map(([n]) => r.phases[n]).filter(Boolean) : [r.phases[phase]].filter(Boolean);
      if (!pool.some((p) => CHECKS[c](p))) fails.push(`${phase}:${c}`);
    }
  }
  return fails;
}

function jobsFor(code) {
  if (args.noscen) return [{ code, label: code, opt: args.opt ?? '', target: TARGET, expect: null }];
  const s = SCENARIOS[code];
  const list = s ? (Array.isArray(s) ? s : [s]) : [{ expect: DEFAULT_EXPECT }];
  return list.map((x, i) => ({
    code,
    label: list.length > 1 ? `${code}#${i}` : code,
    // --opt=k=v,... is appended to every scenario (later keys win).
    opt: [x.opt, args.opt].filter(Boolean).join(','),
    target: x.target ?? TARGET,
    expect: x.expect ?? DEFAULT_EXPECT,
    note: x.note,
  }));
}

const results = [];
const queue = SHIPS.flatMap(jobsFor);
const ORDER = queue.map((j) => j.label);
await Promise.all(
  Array.from({ length: Math.min(PAR, queue.length) }, async () => {
    while (queue.length) {
      const r = await runShip(queue.shift());
      r.fails = verdict(r);
      results.push(r);
      const p = (n) => r.phases[n] ? `${n}: batt-${r.phases[n].battSpent} dmg ${r.phases[n].dmgToTarget} crew${r.phases[n].ownCrew >= 0 ? '+' : ''}${r.phases[n].ownCrew} shots ${r.phases[n].maxShots} moved ${r.phases[n].moved}/${r.phases[n].targetMoved}` : `${n}: -`;
      const v = r.expect ? (r.fails.length ? `FAIL(${r.fails.join(' ')})` : 'PASS') : '';
      console.log(`${r.label.padEnd(8)} ${r.done ? 'ok  ' : 'DNF '} ${r.panics.length ? 'PANIC ' : ''}${ROLLBACK ? `sync=${r.synctestMismatches} ` : ''}${v} | ${p('fire')} | ${p('special')} | ${p('both')}${r.opt ? `  [${r.opt}${r.target !== 'earcr' ? ` vs ${r.target}` : ''}]` : r.target !== 'earcr' ? `  [vs ${r.target}]` : ''}`);
      for (const pn of r.panics) console.log('   ', pn.slice(0, 300));
      for (const l of r.syncDiff) console.log('   ', l.replace(/^.*?synctest:/, 'synctest:').slice(0, 300));
    }
  }),
);
await browser.close();
server.close();
results.sort((a, b) => ORDER.indexOf(a.label) - ORDER.indexOf(b.label));
fs.writeFileSync(path.join(OUT, 'summary.json'), JSON.stringify(results, null, 2));
const failed = results.filter((r) => r.fails.length);
if (results.some((r) => r.expect)) {
  console.log(`\n${results.length - failed.length}/${results.length} runs passed their checks.`);
  for (const r of failed) console.log(`  FAIL ${r.label}: ${r.fails.join(', ')}${r.note ? `  (${r.note})` : ''}`);
}
const bad = results.some((r) => r.panics.length || r.fails.length || (ROLLBACK && r.synctestMismatches));
process.exit(results.some((r) => !r.done) ? 2 : bad ? 1 : 0);
