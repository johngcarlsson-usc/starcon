// Two-player netplay harness: real wasm build, real WebRTC, two headless
// Chromium contexts, a local matchbox signaling server.
//
//   node tools/netharness/run.mjs [--netsim=80,15,2] [--seconds=20]
//                                 [--out=DIR] [--dist=DIR] [--humans=2]
//
// Each peer joins the same private room via the game's own URL params
// (`?room=…&join=1`), so this exercises exactly the path a real invite
// link uses. Output (in --out): per-peer console logs, periodic
// screenshots, and summary.json with connection timing + error counts.
//
// Needs: `matchbox_server` on PATH (cargo install matchbox_server
// --version 0.14.0), a built dist (tools/netharness/build.sh), and
// Playwright with Chromium (`require('playwright')`).
import { spawn } from 'node:child_process';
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
const OUT = path.resolve(args.out ?? path.join(ROOT, 'target/netharness-out'));
const SECONDS = Number(args.seconds ?? 20);
const HUMANS = Number(args.humans ?? 2);
const NETSIM = args.netsim ?? '';
const SIGNAL_PORT = Number(args.signalPort ?? 3536);
const HTTP_PORT = Number(args.httpPort ?? 8089);
const ROOM = args.room ?? `H${Date.now().toString(36).toUpperCase()}`;
const SCRIPT = args.script ?? 'duel';
// god=1 keeps crew topped up so soak runs aren't cut short (default on).
const GOD = args.god ?? '1';
// Small default viewport: SwiftShader (CPU) rendering dominates frame time.
const [VW, VH] = (args.viewport ?? '640x400').split('x').map(Number);

fs.mkdirSync(OUT, { recursive: true });
const log = (...m) => console.log(`[harness ${((Date.now() - T0) / 1000).toFixed(1)}s]`, ...m);
const T0 = Date.now();

// ---- static file server for dist/ (follows the assets symlink) ----
const MIME = {
  '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm',
  '.json': 'application/json', '.png': 'image/png', '.wav': 'audio/wav',
  '.mp3': 'audio/mpeg', '.ini': 'text/plain', '.txt': 'text/plain', '.ttf': 'font/ttf',
  '.wgsl': 'text/plain', '.ogg': 'audio/ogg',
};
const server = http.createServer((req, res) => {
  const p = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  let f = path.join(DIST, p === '/' ? 'index.html' : p);
  if (!f.startsWith(DIST)) { res.writeHead(403).end(); return; }
  fs.readFile(f, (err, data) => {
    if (err) { res.writeHead(404).end(); return; }
    res.writeHead(200, { 'content-type': MIME[path.extname(f)] ?? 'application/octet-stream' });
    res.end(data);
  });
});
await new Promise((r) => server.listen(HTTP_PORT, '127.0.0.1', r));

// ---- matchbox signaling server ----
const signal = spawn('matchbox_server', [], {
  env: { ...process.env, RUST_LOG: 'info' },
  stdio: ['ignore', 'pipe', 'pipe'],
});
const sigLog = fs.createWriteStream(path.join(OUT, 'signaling.log'));
signal.stdout.pipe(sigLog);
signal.stderr.pipe(sigLog);
await new Promise((r) => setTimeout(r, 800));

const browser = await chromium.launch({
  args: [
    '--use-angle=swiftshader',
    '--enable-unsafe-swiftshader',
    '--ignore-gpu-blocklist',
    // Let two contexts on one machine reach each other over host
    // candidates (mDNS-obfuscated local IPs don't resolve in a container).
    '--disable-features=WebRtcHideLocalIpsWithMdns',
    '--autoplay-policy=no-user-gesture-required',
  ],
});

const summary = { room: ROOM, netsim: NETSIM, humans: HUMANS, seconds: SECONDS, peers: [] };

async function openPeer(name) {
  const ctx = await browser.newContext({ viewport: { width: VW, height: VH } });
  const page = await ctx.newPage();
  const lines = [];
  const stats = { name, sessionUpAt: null, role: null, errors: 0, warns: 0, panics: 0, snapshotBytes: [], netstat: [], failedUrls: [], rollstat: [], desyncs: 0, mode: null };
  const out = fs.createWriteStream(path.join(OUT, `${name}.log`));
  page.on('console', (msg) => {
    const t = msg.text();
    const line = `${((Date.now() - T0) / 1000).toFixed(2)} [${msg.type()}] ${t}`;
    lines.push(line);
    out.write(line + '\n');
    if (msg.type() === 'error') stats.errors++;
    if (msg.type() === 'warning') stats.warns++;
    if (/panicked at/.test(t)) stats.panics++;
    const up = t.match(/session up — role = (\w+)/);
    if (up && !stats.sessionUpAt) { stats.sessionUpAt = (Date.now() - T0) / 1000; stats.role = up[1]; }
    const sz = t.match(/netcode: snapshot (\d+) bytes/);
    if (sz) stats.snapshotBytes.push(Number(sz[1]));
    const ns = t.match(/netstat: fps=(\d+) snaps=(\d+) local_avg=([\d.]+) local_max=([\d.]+) remote_avg=([\d.]+) remote_max=([\d.]+)/);
    if (ns) {
      const [fps, snaps, la, lm, ra, rm] = ns.slice(1).map(Number);
      stats.netstat.push({ t: (Date.now() - T0) / 1000, fps, snaps, la, lm, ra, rm });
    }
    const rs = t.match(/rollstat: fps=(\d+) ticks=(\d+) rollbacks=(\d+) resim_ticks=(\d+) max_rollback=(\d+) stalls=(\d+) rollback_ms=([\d.]+) ping=(\d+) frames_ahead=(-?\d+)/);
    if (rs) {
      const [fps, ticks, rollbacks, resim, maxrb, stalls, rbms, ping, ahead] = rs.slice(1).map(Number);
      stats.rollstat.push({ fps, ticks, rollbacks, resim, maxrb, stalls, rbms, ping, ahead });
    }
    if (/DESYNC/.test(t)) stats.desyncs++;
    const mode = t.match(/mode = (\w+)/);
    if (mode) stats.mode = mode[1];
  });
  page.on('response', (r) => {
    if (r.status() >= 400) { stats.failedUrls.push(`${r.status()} ${r.url()}`); out.write(`HTTP ${r.status()} ${r.url()}\n`); }
  });
  page.on('pageerror', (e) => { stats.errors++; out.write(`PAGEERROR ${e.message}\n`); });
  const q = new URLSearchParams({
    signal: `ws://127.0.0.1:${SIGNAL_PORT}`,
    turn: 'none',
    room: ROOM,
    join: '1',
    humans: String(HUMANS),
  });
  if (NETSIM) q.set('netsim', NETSIM);
  if (GOD === '1') q.set('god', '1');
  await page.goto(`http://127.0.0.1:${HTTP_PORT}/?${q}`);
  return { name, page, stats, lines };
}

const peers = [];
for (let i = 0; i < HUMANS; i++) peers.push(await openPeer(`peer${i}`));
log('peers opened, room', ROOM);

// Wait for every peer to report a session.
const deadline = Date.now() + 90_000;
while (Date.now() < deadline && peers.some((p) => !p.stats.sessionUpAt)) {
  await new Promise((r) => setTimeout(r, 250));
}
for (const p of peers) log(p.name, 'session', p.stats.sessionUpAt ? `up at ${p.stats.sessionUpAt}s as ${p.stats.role}` : 'NEVER came up');

// ---- scripted play ----
// Online peers all use the slot-0 keymap: arrows, '/' fire, '.' special.
async function hold(page, key, ms) {
  await page.keyboard.down(key);
  await new Promise((r) => setTimeout(r, ms));
  await page.keyboard.up(key);
}
async function drive(p, seed) {
  const { page } = p;
  await page.mouse.click(VW / 2, VH / 2); // focus the canvas
  const end = Date.now() + SECONDS * 1000;
  let i = seed;
  while (Date.now() < end) {
    i++;
    const turn = i % 3 === 0 ? 'ArrowLeft' : 'ArrowRight';
    await page.keyboard.down('ArrowUp');
    await hold(page, turn, 250 + (i % 4) * 90);
    await page.keyboard.up('ArrowUp');
    await hold(page, 'Slash', 120);
    if (i % 5 === 0) await hold(page, 'Period', 120);
  }
}
const shots = (async () => {
  for (let s = 0; s < SECONDS; s += 5) {
    await new Promise((r) => setTimeout(r, 5000));
    for (const p of peers) {
      await p.page.screenshot({ path: path.join(OUT, `${p.name}-t${String(s + 5).padStart(3, '0')}.png`) }).catch(() => {});
    }
  }
})();
if (peers.every((p) => p.stats.sessionUpAt)) {
  // Give the match a moment to spawn before driving.
  await new Promise((r) => setTimeout(r, 2500));
  await Promise.all([...peers.map((p, k) => drive(p, k * 7)), shots]);
} else {
  for (const p of peers) await p.page.screenshot({ path: path.join(OUT, `${p.name}-stuck.png`) }).catch(() => {});
}

// Aggregate the in-game `netstat:` lines (2 s windows) into one verdict.
function feel(ns) {
  if (!ns.length) return null;
  const mean = (k) => +(ns.reduce((a, x) => a + x[k], 0) / ns.length).toFixed(1);
  const max = (k) => Math.max(...ns.map((x) => x[k]));
  return { windows: ns.length, fps: mean('fps'), snapsPer2s: mean('snaps'), localAvg: mean('la'), localMax: max('lm'), remoteAvg: mean('ra'), remoteMax: max('rm') };
}
function rollFeel(rs) {
  if (!rs.length) return null;
  const sum = (k) => rs.reduce((a, x) => a + x[k], 0);
  const max = (k) => Math.max(...rs.map((x) => x[k]));
  return { windows: rs.length, fps: +(sum('fps') / rs.length).toFixed(1), ticks: sum('ticks'), rollbacks: sum('rollbacks'), resimTicks: sum('resim'), maxRollback: max('maxrb'), stalls: sum('stalls'), rollbackMsPer2s: +(sum('rbms') / rs.length).toFixed(1), pingAvg: Math.round(sum('ping') / rs.length), maxAhead: max('ahead') };
}
for (const p of peers) {
  const b = p.stats.snapshotBytes;
  summary.peers.push({
    ...p.stats,
    snapshotBytes: b.length ? { n: b.length, min: Math.min(...b), max: Math.max(...b), avg: Math.round(b.reduce((a, c) => a + c, 0) / b.length) } : null,
    feel: feel(p.stats.netstat),
    roll: rollFeel(p.stats.rollstat),
  });
}
fs.writeFileSync(path.join(OUT, 'summary.json'), JSON.stringify(summary, null, 2));
log('summary', JSON.stringify(summary.peers.map((p) => ({ name: p.name, role: p.role, up: p.sessionUpAt, errors: p.errors, panics: p.panics, mode: p.mode, desyncs: p.desyncs, failedUrls: p.failedUrls.length, snap: p.snapshotBytes, feel: p.feel, roll: p.roll }))));

await browser.close();
signal.kill();
server.close();
process.exit(peers.every((p) => p.stats.sessionUpAt && p.stats.panics === 0) ? 0 : 1);
