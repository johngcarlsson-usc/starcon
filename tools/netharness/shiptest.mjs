// Ship verification: for each ship, run the `shiptest=` scripted match
// (src/detcheck.rs) — the ship faces a passive target 320 units ahead,
// holds fire, pulses special, then holds both — and report what each
// phase did: battery spent, damage dealt to the target, own crew change,
// live shot count, distance moved. Screenshots at each phase midpoint.
//
//   node tools/netharness/shiptest.mjs --ships=dooco,lk_sa [--target=earcr]
//        [--par=3] [--rollback=8] [--dist=DIR] [--out=DIR]
//
// --rollback=K also runs SyncTest (rollback K ticks every tick) and
// reports mismatches. Exit 0 = all ran; 1 = a panic / mismatch; 2 = a
// run didn't finish.
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const args = Object.fromEntries(
  process.argv.slice(2).map((a) => {
    const [k, v] = a.replace(/^--/, '').split('=');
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
// Phase windows (ticks) — keep in sync with SHIPTEST_PHASES in detcheck.rs.
const PHASES = [
  ['fire', 40, 340],
  ['special', 380, 700],
  ['both', 740, 1000],
];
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

async function runShip(code) {
  const ctx = await browser.newContext({ viewport: { width: 900, height: 600 } });
  const page = await ctx.newPage();
  const rows = [];
  const panics = [];
  const synctest = [];
  let done = false;
  const shotAt = new Map(PHASES.map(([n, a, b]) => [n, Math.floor((a + b) / 2)]));
  const pending = [];
  const log = fs.createWriteStream(path.join(OUT, `${code}.log`));
  page.on('console', (m) => {
    const t = m.text();
    log.write(t + '\n');
    if (/panicked at/.test(t)) panics.push(t.slice(0, 400));
    if (/synctest: (checked|MISMATCH)/.test(t)) synctest.push(t.replace(/%c/g, '').replace(/\s*color:.*$/, ''));
    if (/detcheck: done/.test(t)) done = true;
    const r = t.match(/shiptest: tick=(\d+) phase=(\w+) a_crew=(-?\d+) a_batt=(-?\d+) b_crew=(-?\d+) b_batt=(-?\d+) shots=(\d+) sim=(\d+) a_pos=\((-?\d+),(-?\d+)\) b_pos=\((-?\d+),(-?\d+)\)/);
    if (r) {
      const row = { tick: +r[1], phase: r[2], aCrew: +r[3], aBatt: +r[4], bCrew: +r[5], bBatt: +r[6], shots: +r[7], sim: +r[8], ax: +r[9], ay: +r[10], bx: +r[11], by: +r[12] };
      rows.push(row);
      for (const [name, at] of shotAt) {
        if (row.tick >= at) {
          shotAt.delete(name);
          pending.push(page.screenshot({ path: path.join(OUT, `${code}-${name}.png`) }).catch(() => {}));
        }
      }
    }
  });
  const q = new URLSearchParams({ shiptest: `${code},${TARGET}`, detcheck: '1000', seed: '7' });
  if (ROLLBACK) q.set('detrollback', String(ROLLBACK));
  await page.goto(`http://127.0.0.1:${HTTP_PORT}/?${q}`);
  const deadline = Date.now() + TIMEOUT_S * 1000;
  while (Date.now() < deadline && !done && panics.length === 0) await new Promise((r) => setTimeout(r, 500));
  await Promise.all(pending);
  await ctx.close();

  const phases = {};
  for (const [name, a, b] of PHASES) {
    const win = rows.filter((x) => x.tick >= a && x.tick <= b);
    if (!win.length) continue;
    const first = rows.filter((x) => x.tick <= a).pop() ?? win[0];
    const last = win[win.length - 1];
    let spent = 0;
    let prev = first.aBatt;
    for (const x of win) { if (x.aBatt < prev) spent += prev - x.aBatt; prev = x.aBatt; }
    phases[name] = {
      battSpent: spent,
      dmgToTarget: first.bCrew - last.bCrew,
      ownCrew: last.aCrew - first.aCrew,
      maxShots: Math.max(...win.map((x) => x.shots)),
      moved: Math.round(Math.hypot(last.ax - first.ax, last.ay - first.ay)),
      targetMoved: Math.round(Math.hypot(last.bx - first.bx, last.by - first.by)),
    };
  }
  const mism = synctest.filter((l) => /MISMATCH/.test(l)).length + synctest.reduce((n, l) => n + Number((l.match(/mismatches=(\d+)/) ?? [0, 0])[1]), 0);
  return { code, done, panics, phases, synctestMismatches: ROLLBACK ? mism : null, last: rows[rows.length - 1] ?? null };
}

const results = [];
const queue = [...SHIPS];
await Promise.all(
  Array.from({ length: Math.min(PAR, queue.length) }, async () => {
    while (queue.length) {
      const code = queue.shift();
      const r = await runShip(code);
      results.push(r);
      const p = (n) => r.phases[n] ? `${n}: batt-${r.phases[n].battSpent} dmg ${r.phases[n].dmgToTarget} crew${r.phases[n].ownCrew >= 0 ? '+' : ''}${r.phases[n].ownCrew} shots ${r.phases[n].maxShots} moved ${r.phases[n].moved}/${r.phases[n].targetMoved}` : `${n}: -`;
      console.log(`${code.padEnd(6)} ${r.done ? 'ok  ' : 'FAIL'} ${r.panics.length ? 'PANIC ' : ''}${ROLLBACK ? `sync=${r.synctestMismatches} ` : ''}| ${p('fire')} | ${p('special')} | ${p('both')}`);
      for (const pn of r.panics) console.log('   ', pn.slice(0, 300));
    }
  }),
);
await browser.close();
server.close();
results.sort((a, b) => SHIPS.indexOf(a.code) - SHIPS.indexOf(b.code));
fs.writeFileSync(path.join(OUT, 'summary.json'), JSON.stringify(results, null, 2));
const bad = results.some((r) => r.panics.length || (ROLLBACK && r.synctestMismatches));
process.exit(results.some((r) => !r.done) ? 2 : bad ? 1 : 0);
