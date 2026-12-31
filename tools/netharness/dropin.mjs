// Open battle test: people drop in and out of a running fight by link.
//
//   node tools/netharness/dropin.mjs [--netsim=80,15,2] [--leave=host|guest|none]
//                                    [--ai=1] [--mobile=1] [--out=DIR] [--dist=DIR]
//
// Ann opens `?battle=CODE` alone and must be flying by herself. Bob joins
// late, then Cat. One of them closes the tab; the rest must fight on.
// Checks after every step that all
// peers list the same members, that nobody panicked and that no session
// --ai=1: Ann presses "Add AI ship" while alone and tries her combo on it; the
// AI ship must stay, in step, as people come and go.
// desynced for good. Exit 0 = all good.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { chromium } = require('playwright');
const args = Object.fromEntries(process.argv.slice(2).map((a) => { const [k, v] = a.replace(/^--/, '').split('='); return [k, v ?? '1']; }));
const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname), '../..');
const DIST = path.resolve(args.dist ?? path.join(ROOT, 'target/netharness-dist'));
const OUT = path.resolve(args.out ?? path.join(ROOT, 'target/dropin-out'));
const LEAVE = args.leave ?? 'host';
const HTTP_PORT = Number(args.httpPort ?? 8097), SIGNAL_PORT = Number(args.signalPort ?? 3546);
const CODE = `T${Date.now().toString(36).toUpperCase()}`;
fs.mkdirSync(OUT, { recursive: true });
const T0 = Date.now();
const log = (...m) => console.log(`[${((Date.now() - T0) / 1000).toFixed(1)}s]`, ...m);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json', '.png': 'image/png', '.wav': 'audio/wav', '.mp3': 'audio/mpeg' };
const fetched = {};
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
const signal = spawn('matchbox_server', [`0.0.0.0:${SIGNAL_PORT}`], { stdio: 'ignore' });
await sleep(800);
const browser = await chromium.launch({
  args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist',
    '--disable-features=WebRtcHideLocalIpsWithMdns', '--autoplay-policy=no-user-gesture-required'],
});

const peers = [];
async function join(name) {
  const phone = args.mobile === '1';
  const ctx = await browser.newContext(phone
    ? { viewport: { width: 780, height: 360 }, hasTouch: true, isMobile: true }
    : { viewport: { width: 640, height: 400 } });
  const page = await ctx.newPage();
  const p = { name, page, ctx, at: Date.now(), members: null, epoch: 0, sessions: 0, desyncs: [], panics: 0, deployed: null, bytes: 0, gone: false };
  const out = fs.createWriteStream(path.join(OUT, `${name}.log`));
  page.on('console', (m) => {
    const t = m.text();
    out.write(`${((Date.now() - T0) / 1000).toFixed(2)} ${t}\n`);
    if (/panicked at/.test(t)) { p.panics++; log(name, 'PANIC', t.slice(0, 300)); }
    const b = t.match(/Battle now: (.*?) \(epoch (\d+)\)/);
    if (b) { p.members = b[1]; p.epoch = Number(b[2]); }
    if (/rollnet: session started/.test(t)) { p.sessions++; p.first ??= (Date.now() - p.at) / 1000; }
    if (/DESYNC/.test(t)) p.desyncs.push(p.epoch);
    const u = t.match(/ULTIMATE: (P\d+)/);
    if (u) (p.ults ??= new Set()).add(u[1]);
    if (/With an AI ship/.test(t)) p.ai = p.epoch;
    const d = t.match(/melee: P(\d) deployed (\w+)/);
    if (d) { p.deployed = d[2]; (p.flew ??= new Set()).add(`P${d[1]}`); }
  });
  page.on('pageerror', (e) => { p.panics++; out.write(`PAGEERROR ${e.message}\n`); });
  if (args.sizes === '1') page.on('response', async (r) => { const n = (await r.body().catch(() => '')).length; fetched[new URL(r.url()).pathname] = n; });
  const q = new URLSearchParams({ battle: CODE, name, signal: `ws://127.0.0.1:${SIGNAL_PORT}`, turn: 'none' });
  if (args.netsim) q.set('netsim', args.netsim);
  if (name === 'Ann') q.set('meter', '100');
  await page.goto(`http://127.0.0.1:${HTTP_PORT}/?${q}`);
  peers.push(p);
  return p;
}
const hold = async (p, key, ms) => { await p.page.keyboard.down(key); await sleep(ms); await p.page.keyboard.up(key); };
const shot = (p, what) => p.page.screenshot({ path: path.join(OUT, `${what}.png`) }).catch(() => {});
async function until(what, ok, secs = 60) {
  const end = Date.now() + secs * 1000;
  while (Date.now() < end) { if (ok()) { log('ok:', what); return true; } await sleep(200); }
  log('FAILED:', what, JSON.stringify(peers.map((p) => [p.name, p.members, p.epoch, p.sessions])));
  for (const p of here()) await shot(p, `${p.name}-stuck`);
  await browser.close();
  signal.kill();
  process.exit(1);
}
const failures = [];
async function pick(p, right) {
  await sleep(1200);
  if (args.mobile === '1') {
    // A finger on a tile of the second row.
    await shot(p, `${p.name}-picker`);
    await p.page.touchscreen.tap(54 + 84 * right, 235);
    return;
  }
  await p.page.mouse.click(4, 396).catch(() => {});
  for (let i = 0; i < right; i++) { await hold(p, 'ArrowRight', 90); await sleep(90); }
  await shot(p, `${p.name}-picker`);
  await hold(p, 'Enter', 150);
}
// Everyone flies about and shoots while the steps go on.
let flying = true, paused = false;
async function chord(p) {
  for (const k of ['ArrowLeft', 'ArrowRight', 'ArrowDown']) await p.page.keyboard.down(k);
  await sleep(400);
  for (const k of ['ArrowLeft', 'ArrowRight', 'ArrowDown']) await p.page.keyboard.up(k);
}
async function fly(p, k) {
  const keys = ['ArrowUp', 'ArrowLeft', 'Slash', 'Enter', 'ArrowRight', 'ArrowUp', 'Slash'];
  for (let i = k; flying && !p.gone; i++) {
    if (paused) { await sleep(100); continue; } await hold(p, keys[i % keys.length], 150 + (i * 53) % 400).catch(() => {}); await sleep(60); }
}
const here = () => peers.filter((p) => !p.gone);
const together = (names) => () => here().every((p) => p.members && p.members.split(', ').sort().join() === [...names].sort().join()) && new Set(here().map((p) => p.epoch)).size === 1;

const ann = await join('Ann');
await until('Ann flies alone', () => ann.sessions > 0);
await pick(ann, 3);
await until('Ann has a ship', () => ann.deployed);
await sleep(1500);
await shot(ann, '1-alone');
if (args.ai) {
  await ann.page.mouse.click(60, 129);
  await until('an AI ship joins', () => ann.ai && ann.flew.has('P2'));
  await sleep(1500);
  await shot(ann, '1b-ai');
  await chord(ann);
  await until('Ann\'s combo on the AI ship', () => ann.ults?.has('P1'), 15);
  await sleep(2500);
  await shot(ann, '1c-ai-combo');
}
const loops = [fly(ann, 0)];

const bob = await join('Bob');
await until('Bob in Ann\'s battle', together(['Ann', 'Bob']));
await shot(bob, '2-bob-in');
await pick(bob, 1);
await until('Bob has a ship', () => bob.deployed);
loops.push(fly(bob, 3));
await sleep(3000);
await shot(ann, '3-two');

// Ann came with a full hyper meter, Bob hasn't earned his.
if (!args.ai) {
paused = true;
await sleep(700);
await chord(bob);
await sleep(1000);
if (bob.ults?.size) failures.push('Bob had a combo with an empty meter');
await chord(ann);
await until('Ann\'s combo on both screens', () => ann.ults?.has('P1') && bob.ults?.has('P1'), 15);
await sleep(2500);
await shot(bob, '3b-combo');
paused = false;
}

const cat = await join('Cat');
await until('Cat in the battle', together(['Ann', 'Bob', 'Cat']));
await pick(cat, 6);
await until('Cat has a ship', () => cat.deployed);
loops.push(fly(cat, 5));
await sleep(6000);
await shot(bob, '4-three');

if (LEAVE !== 'none') {
  const who = LEAVE === 'host' ? ann : bob;
  who.gone = true;
  await who.ctx.close();
  log(who.name, 'closed the tab');
  await until('the others fight on', together(here().map((p) => p.name)), 30);
  await sleep(4000);
  await shot(cat, '5-after-leaving');
}
await sleep(4000);
flying = false;
await Promise.all(loops);
for (const p of here()) {
  const last = p.desyncs.filter((e) => e === p.epoch).length;
  if (last) failures.push(`${p.name}: ${last} desyncs in the last session`);
}
if (args.ai) for (const p of here()) if (p.ai !== p.epoch) failures.push(`${p.name} has no AI ship in the last session`);
for (const p of peers) {
  if (p.panics) failures.push(`${p.name} panicked`);
  log(p.name, `first flying ${p.first?.toFixed(1)}s after opening; sessions ${p.sessions}, desync reports ${p.desyncs.length} (epochs ${[...new Set(p.desyncs)]}), members ${p.members}`);
}
if (args.sizes === '1') {
  const by = Object.entries(fetched).sort((a, b) => b[1] - a[1]);
  log('fetched MB:', (by.reduce((s, x) => s + x[1], 0) / 1e6).toFixed(1), by.slice(0, 25).map((x) => `${x[0]} ${(x[1] / 1e6).toFixed(1)}`));
}
log(failures.length ? `FAIL: ${failures.join('; ')}` : 'PASS');
await browser.close();
signal.kill();
server.close();
process.exit(failures.length ? 1 : 0);
