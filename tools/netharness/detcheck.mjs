// Determinism probe: run the same scripted local match in two headless
// Chromium instances (different viewport sizes, so different frame rates
// and render-side entity churn) and compare the per-tick state hashes the
// game logs (`detcheck:` lines, see src/detcheck.rs).
//
//   node tools/netharness/detcheck.mjs [--ticks=1800] [--seed=7]
//        [--ships=earcr,spael] [--dist=DIR] [--out=DIR]
//
// Exit code 0 = identical hashes, 1 = divergence (first differing tick
// printed), 2 = a run didn't finish.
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
const OUT = path.resolve(args.out ?? path.join(ROOT, 'target/detcheck-out'));
const TICKS = Number(args.ticks ?? 1800);
const SEED = args.seed ?? '7';
const SHIPS = args.ships ?? 'earcr,spael';
const EXTRA = Object.fromEntries(['detai', 'detevery', 'detdump', 'detrollback', 'detheist', 'heisttest', 'arena', 'steer'].filter((k) => args[k]).map((k) => [k, args[k]]));
const HTTP_PORT = Number(args.httpPort ?? 8090);
const TIMEOUT_S = Number(args.timeout ?? 600);
fs.mkdirSync(OUT, { recursive: true });

const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.png': 'image/png' };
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

async function runOne(name, w, h) {
  const ctx = await browser.newContext({ viewport: { width: w, height: h } });
  const page = await ctx.newPage();
  const hashes = new Map();
  const costs = [];
  const synctest = [];
  const out = fs.createWriteStream(path.join(OUT, `${name}.log`));
  let done = false;
  page.on('console', (m) => {
    const t = m.text();
    out.write(t + '\n');
    const hm = t.match(/detcheck: tick=(\d+) hash=(\w+) ships=(\w+) rest=(\w+) n=(\d+) rng=(\w+)/);
    if (hm) hashes.set(Number(hm[1]), { hash: hm[2], ships: hm[3], rest: hm[4], n: Number(hm[5]), rng: hm[6] });
    const cm = t.match(/detcheck: cost avg_ms=([\d.]+) max_ms=([\d.]+)/);
    if (cm) costs.push({ avg: Number(cm[1]), max: Number(cm[2]) });
    if (/detcheck: done/.test(t)) done = true;
    if (/synctest:/.test(t)) synctest.push(t.replace(/%c/g, '').replace(/\s*color:.*$/, '').slice(0, 400));
    if (/panicked at/.test(t)) console.log(name, 'PANIC', t.slice(0, 300));
  });
  const q = new URLSearchParams({ detcheck: String(TICKS), seed: SEED, ships: SHIPS, ...EXTRA });
  await page.goto(`http://127.0.0.1:${HTTP_PORT}/?${q}`);
  return { name, page, hashes, costs, synctest, isDone: () => done };
}

const runs = await Promise.all([runOne('a', 640, 400), runOne('b', 1100, 700)]);
const deadline = Date.now() + TIMEOUT_S * 1000;
while (Date.now() < deadline && runs.some((r) => !r.isDone())) {
  await new Promise((r) => setTimeout(r, 1000));
}
await browser.close();
server.close();

const [a, b] = runs;
const report = { ticks: TICKS, seed: SEED, ships: SHIPS, finished: runs.map((r) => r.isDone()), costs: Object.fromEntries(runs.map((r) => [r.name, r.costs])) };
let firstDiff = null;
const ticks = [...a.hashes.keys()].filter((t) => b.hashes.has(t)).sort((x, y) => x - y);
for (const t of ticks) {
  const x = a.hashes.get(t), y = b.hashes.get(t);
  if (x.hash !== y.hash) { firstDiff = { tick: t, a: x, b: y }; break; }
}
report.compared = ticks.length;
report.synctest = Object.fromEntries(runs.map((r) => [r.name, r.synctest.slice(0, 40)]));
report.firstDiff = firstDiff;
fs.writeFileSync(path.join(OUT, 'report.json'), JSON.stringify(report, null, 2));
console.log(JSON.stringify(report, null, 1));
process.exit(!runs.every((r) => r.isDone()) ? 2 : firstDiff ? 1 : 0);
