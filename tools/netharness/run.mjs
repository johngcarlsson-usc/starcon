// Two-player netplay harness: real wasm build, real WebRTC, two headless
// Chromium contexts, a local matchbox signaling server.
//
//   node tools/netharness/run.mjs [--netsim=80,15,2] [--seconds=20]
//                                 [--out=DIR] [--dist=DIR] [--humans=2]
//                                 [--killat=TICK] [--rematch=1]
//                                 [--leaveAt=SECONDS] [--leaveHow=close|escape]
//                                 [--ult=SECONDS]
//
// Scenarios:
//   --killat=N     every match ends at sim tick N (last slot destroyed)
//   --rematch=1    after each match end, every peer votes Ready (R);
//                  peer1 also cycles its ship (Tab) first, so the class
//                  vote path is exercised. Checks both peers spawn the
//                  same ships each match.
//   --leaveAt=S    peer1 leaves S seconds into play, by closing its tab
//                  or pressing Escape; peer0 must show "opponent left"
//                  and return to the menu without panicking.
//   --breakLink=N  the last peer's first N peer connections never come up
//                  (all candidates dropped), as behind a strict firewall:
//                  the lobby must not start without them, must say who is
//                  missing, and must recover by rejoining.
//   --stagger=S    peers join S seconds apart.
//   --lobbyLeave=S the last peer closes its tab S seconds after the start,
//                  while ships are being picked; the others must return to
//                  the lobby (and start again without them, with
//                  --humans=3: they are then 2 of 3 and wait).
//   --ult=S        every S seconds (default 6 when given bare) each peer
//                  presses the hyper-combo chord (Left+Right+Backward =
//                  ArrowLeft+ArrowRight+ArrowDown). Reports each peer's
//                  distinct "ULTIMATE:" triggers; with rollback both peers
//                  must log the same set.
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
// --signal=URL: use an already-running signaling server (e.g. the
// Cloudflare Worker under `wrangler dev`) instead of spawning matchbox_server.
const SIGNAL_URL = args.signal ?? `ws://127.0.0.1:${SIGNAL_PORT}`;
const HTTP_PORT = Number(args.httpPort ?? 8089);
const ROOM = args.room ?? `H${Date.now().toString(36).toUpperCase()}`;
const SCRIPT = args.script ?? 'duel';
// god=1 keeps crew topped up so soak runs aren't cut short (default on).
const GOD = args.god ?? '1';
const KILLAT = args.killat ?? '';
// --melee=1: online fleet melee (each peer builds a 3-ship fleet first).
const MELEE = args.melee === '1';
// --heist=1: online co-op heist (`?mission=heist`). --heisttest=N also
// runs the in-sim test autopilot on slot 0 (same on every peer).
const HEIST = args.heist === '1';
const HEISTTEST = args.heisttest ?? '';
// --ai=N: AI-controlled slots alongside the humans.
const AI = args.ai ?? '';
const SHIPS = args.ships ?? '';
const REMATCH = args.rematch === '1';
const LEAVE_AT = args.leaveAt ? Number(args.leaveAt) : null;
const LEAVE_HOW = args.leaveHow ?? 'close';
const BREAK_LINK = Number(args.breakLink ?? 0);
const STAGGER = Number(args.stagger ?? 0);
const LOBBY_LEAVE = args.lobbyLeave ? Number(args.lobbyLeave) : null;
const ULT_S = args.ult ? (args.ult === '1' ? 6 : Number(args.ult)) : 0;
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
const signal = args.signal ? null : spawn('matchbox_server', [`0.0.0.0:${SIGNAL_PORT}`], {
  env: { ...process.env, RUST_LOG: 'info' },
  stdio: ['ignore', 'pipe', 'pipe'],
});
if (signal) {
  const sigLog = fs.createWriteStream(path.join(OUT, 'signaling.log'));
  signal.stdout.pipe(sigLog);
  signal.stderr.pipe(sigLog);
  await new Promise((r) => setTimeout(r, 800));
}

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

async function openPeer(name, k) {
  const ctx = await browser.newContext({ viewport: { width: VW, height: VH } });
  const page = await ctx.newPage();
  if (BREAK_LINK && k === HUMANS - 1) {
    await page.addInitScript((n) => {
      const strip = (d) => ({ type: d.type, sdp: d.sdp.replace(/a=candidate.*\r\n/g, '') });
      const P = RTCPeerConnection.prototype;
      const set = P.setRemoteDescription, add = P.addIceCandidate;
      const loc = Object.getOwnPropertyDescriptor(P, 'localDescription');
      let made = 0;
      const bad = new WeakSet(), seen = new WeakSet();
      const check = (c) => { if (!seen.has(c)) { seen.add(c); if (made++ < n) bad.add(c); } return bad.has(c); };
      P.setRemoteDescription = function (d) { return set.call(this, check(this) ? strip(d) : d); };
      P.addIceCandidate = function (c) { return check(this) ? Promise.resolve() : add.call(this, c); };
      Object.defineProperty(P, 'localDescription', { get() { const d = loc.get.call(this); return d && check(this) ? strip(d) : d; } });
    }, BREAK_LINK);
  }
  const lines = [];
  const stats = { name, sessionUpAt: null, role: null, errors: 0, warns: 0, panics: 0, snapshotBytes: [], netstat: [], failedUrls: [], rollstat: [], desyncs: 0, mode: null, matchEnds: 0, sessions: 0, rematches: 0, spawns: [], oppLeft: null, left: false, menuAfterLeave: false, peerDisconnected: 0 };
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
    { const m = t.match(/lobby: (.*?)(?:%c|\s*color:|$)/); if (m) (stats.lobby ??= []).push(`${((Date.now() - T0) / 1000).toFixed(0)}s ${m[1].trim()}`); }
    if (/heist: /.test(t)) (stats.heist ??= []).push(t.replace(/%c/g, '').replace(/^.*heist: /, '').replace(/\s*color:.*$/, '').slice(0, 120));
    { const u = t.match(/ULTIMATE: (P\d+ \w+ tick=\d+)/); if (u) (stats.ults ??= new Set()).add(u[1]); }
    if (/DESYNC/.test(t)) { stats.desyncs++; (stats.desyncByMatch ??= {})[stats.sessions] = ((stats.desyncByMatch ?? {})[stats.sessions] ?? 0) + 1; }
    // A rollback can re-run the winning tick and log it again: count
    // one end per session.
    if (/WINNER: Player|DRAW \(scores/.test(t) && stats.endedSession !== stats.sessions) { stats.endedSession = stats.sessions; stats.matchEnds++; }
    if (/rollnet: session started/.test(t)) stats.sessions++;
    if (/rollnet: all players ready \(confirmed/.test(t)) stats.rematches++;
    const sp = t.match(/spawned (P\d) as ([A-Za-z_' -]+?)\s*(?:color:|$)/);
    if (sp) stats.spawns.push({ match: stats.sessions + 1, slot: sp[1], ship: sp[2].trim() });
    if (/rollnet: peer .* disconnected/.test(t)) stats.peerDisconnected++;
    if (/all opponents left/.test(t) && !stats.oppLeft) stats.oppLeft = (Date.now() - T0) / 1000;
    if (stats.oppLeft && /rollnet: session ended/.test(t)) stats.menuAfterLeave = true;
    const dep = t.match(/melee: (P\d) deployed (\w+)/);
    if (dep) (stats.deploys ??= []).push(`${dep[1]}=${dep[2]}`);
    if (/rosters exchanged/.test(t)) stats.rostersAt = (Date.now() - T0) / 1000;
    { const m = t.match(/ship select: (\[[^\]]*\])/); if (m) { stats.picks = m[1]; stats.picksAt = (Date.now() - T0) / 1000; } }
    const pools = t.match(/melee: pools = (\[[^\]]*\])/);
    if (pools) stats.pools = pools[1];
    const mode = t.match(/mode = (\w+)/);
    if (mode) stats.mode = mode[1];
  });
  page.on('response', (r) => {
    if (r.status() >= 400) { stats.failedUrls.push(`${r.status()} ${r.url()}`); out.write(`HTTP ${r.status()} ${r.url()}\n`); }
  });
  page.on('pageerror', (e) => { stats.errors++; out.write(`PAGEERROR ${e.message}\n`); });
  const q = new URLSearchParams({
    signal: SIGNAL_URL,
    turn: 'none',
    room: ROOM,
    join: '1',
    name: ['Ann', 'Bob', 'Cat', 'Dan'][k],
    humans: String(HUMANS),
  });
  if (NETSIM) q.set('netsim', NETSIM);
  if (GOD === '1') q.set('god', '1');
  if (KILLAT) q.set('killat', KILLAT);
  if (MELEE) q.set('melee', '1');
  if (HEIST) q.set('mission', 'heist');
  if (HEISTTEST) q.set('heisttest', HEISTTEST);
  if (AI) q.set('ai', AI);
  if (SHIPS) q.set('ships', SHIPS);
  await page.goto(`http://127.0.0.1:${HTTP_PORT}/?${q}`);
  return { name, page, stats, lines };
}

const peers = [];
for (let i = 0; i < HUMANS; i++) {
  if (i && STAGGER) await new Promise((r) => setTimeout(r, STAGGER * 1000));
  peers.push(await openPeer(`peer${i}`, i));
}
const lobbyShots = (async () => {
  for (const at of [12, 20]) {
    await new Promise((r) => setTimeout(r, (at === 12 ? 12 : 8) * 1000));
    for (const p of peers) if (!p.stats.sessionUpAt) await p.page.screenshot({ path: path.join(OUT, `${p.name}-lobby${at}.png`) }).catch(() => {});
  }
})();
log('peers opened, room', ROOM);
const printLobby = () => { for (const p of peers) for (const l of p.stats.lobby ?? []) console.log(`   ${p.name} ${l}`); };

// Wait for every peer to report a session.
const deadline = Date.now() + 90_000;
while (Date.now() < deadline && peers.some((p) => !p.stats.sessionUpAt) && !peers.some((p) => p.stats.panics)) {
  await new Promise((r) => setTimeout(r, 250));
}
for (const p of peers) log(p.name, 'session', p.stats.sessionUpAt ? `up at ${p.stats.sessionUpAt}s as ${p.stats.role}` : 'NEVER came up');

if (LOBBY_LEAVE != null) {
  await new Promise((r) => setTimeout(r, LOBBY_LEAVE * 1000));
  await peers.at(-1).page.close();
  log('last peer closed its tab while picking');
  await new Promise((r) => setTimeout(r, 14_000));
  for (const p of peers.slice(0, -1)) await p.page.screenshot({ path: path.join(OUT, `${p.name}-back.png`) });
  printLobby();
  const ok = peers.slice(0, -1).every((p) => (p.stats.lobby ?? []).some((l) => /dropped out: back to the lobby/.test(l)) && p.stats.lobby.filter((l) => /In the room/.test(l)).length === 2 && !p.stats.panics);
  log('verdict', ok ? 'OK: back in the lobby' : 'FAIL');
  await browser.close(); signal?.kill(); server.close();
  process.exit(ok ? 0 : 1);
}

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
  // Stagger the peers' first chord so both cinematics get exercised.
  let nextUlt = ULT_S ? Date.now() + (1.5 + seed * 0.4) * 1000 : Infinity;
  while (Date.now() < end && !p.stats.left) {
    i++;
    if (Date.now() >= nextUlt) {
      nextUlt = Date.now() + ULT_S * 1000;
      // The chord fires on its rising edge: all three held together.
      await page.keyboard.down('ArrowDown');
      await page.keyboard.down('ArrowLeft');
      await page.keyboard.down('ArrowRight');
      await new Promise((r) => setTimeout(r, 200));
      await page.keyboard.up('ArrowRight');
      await page.keyboard.up('ArrowLeft');
      await page.keyboard.up('ArrowDown');
    }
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
      if (!p.page.isClosed()) await p.page.screenshot({ path: path.join(OUT, `${p.name}-t${String(s + 5).padStart(3, '0')}.png`) }).catch(() => {});
    }
  }
})();
// Rematch voter: after each match end, wait a little (different per
// peer, so votes arrive at different times), peer1 cycles its ship,
// then press R.
async function rematcher(p, k) {
  const end = Date.now() + SECONDS * 1000;
  let handled = 0;
  while (Date.now() < end && !p.stats.left) {
    await new Promise((r) => setTimeout(r, 200));
    if (p.stats.matchEnds <= handled) continue;
    handled = p.stats.matchEnds;
    await new Promise((r) => setTimeout(r, 600 + k * 1100 + Math.random() * 800));
    if (k === 1 && !SHIPS) await hold(p.page, 'Tab', 60);
    await hold(p.page, 'KeyR', 80);
  }
}
async function leaver(p) {
  await new Promise((r) => setTimeout(r, LEAVE_AT * 1000));
  log(p.name, 'leaving via', LEAVE_HOW);
  if (LEAVE_HOW === 'escape') {
    await hold(p.page, 'Escape', 80);
    p.stats.left = true;
  } else {
    p.stats.left = true;
    await p.page.close();
  }
}
const safe = (f) => f().catch((e) => log('driver stopped:', e.message.split('\n')[0]));
// Fleet melee: build a 3-ship fleet (different per peer) and submit.
async function buildFleet(p, k) {
  await p.page.mouse.click(VW / 2, VH / 2);
  await new Promise((r) => setTimeout(r, 1500));
  for (let n = 0; n < 3; n++) {
    for (let r = 0; r < k + 1; r++) await hold(p.page, 'ArrowRight', 40);
    await hold(p.page, 'Space', 40);
  }
  await hold(p.page, 'Enter', 60);
}
if (MELEE && peers.every((p) => p.stats.sessionUpAt)) {
  await Promise.all(peers.map((p, k) => buildFleet(p, k)));
  const d = Date.now() + 30_000;
  while (Date.now() < d && peers.some((p) => !p.stats.sessions)) await new Promise((r) => setTimeout(r, 250));
  for (const p of peers) log(p.name, 'rosters', p.stats.rostersAt ?? 'NEVER', 'pools', p.stats.pools ?? '-');
}
// Quick match: everyone picks on the ship selector (peer k moves k+1
// cards right, then locks in with Enter).
async function pickShip(p, k) {
  await new Promise((r) => setTimeout(r, 1500));
  await p.page.mouse.click(4, VH - 4); // focus, with the pointer off the grid
  for (let r = 0; r < 3 * k + 1; r++) await hold(p.page, 'ArrowRight', 40);
  await hold(p.page, 'ArrowDown', 40);
  // peer0 locks in a moment after the others, so the others' screens
  // show the "waiting" state.
  if (k === 0) {
    await new Promise((r) => setTimeout(r, 6000));
    await p.page.screenshot({ path: path.join(OUT, `${p.name}-select.png`) }).catch(() => {});
    await hold(p.page, 'Enter', 60);
  } else {
    await hold(p.page, 'Enter', 60);
    await p.page.screenshot({ path: path.join(OUT, `${p.name}-select.png`) }).catch(() => {});
  }
}
if (!MELEE && peers.every((p) => p.stats.sessionUpAt)) {
  if (!SHIPS) await Promise.all(peers.map((p, k) => pickShip(p, k)));
  const d = Date.now() + 40_000;
  while (Date.now() < d && peers.some((p) => !p.stats.picks)) await new Promise((r) => setTimeout(r, 250));
  for (const p of peers) log(p.name, 'picks', p.stats.picks ?? 'NEVER', 'at', p.stats.picksAt ?? '-');
}
if (peers.every((p) => p.stats.sessionUpAt)) {
  // Give the match a moment to spawn before driving.
  await new Promise((r) => setTimeout(r, 2500));
  const tasks = [...peers.map((p, k) => safe(() => drive(p, k * 7))), shots];
  if (REMATCH) tasks.push(...peers.map((p, k) => safe(() => rematcher(p, k))));
  if (LEAVE_AT != null && peers[1]) tasks.push(safe(() => leaver(peers[1])));
  await Promise.all(tasks);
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
    ults: p.stats.ults ? [...p.stats.ults].sort() : [],
  });
}
fs.writeFileSync(path.join(OUT, 'summary.json'), JSON.stringify(summary, null, 2));
log('summary', JSON.stringify(summary.peers.map((p) => ({ name: p.name, role: p.role, up: p.sessionUpAt, errors: p.errors, panics: p.panics, mode: p.mode, desyncs: p.desyncs, ults: p.ults.length, failedUrls: p.failedUrls.length, snap: p.snapshotBytes, feel: p.feel, roll: p.roll }))));
// Scenario verdicts.
const verdict = {};
if (HEIST) {
  // Rollback re-simulation can log an event twice; compare each peer's
  // distinct mission events in first-seen order.
  const hp = peers.map((p) => ({ name: p.name, events: [...new Set((p.stats.heist ?? []).filter((e) => !/reactor hit|autotest step|netsim/.test(e)))] }));
  verdict.heist = { peers: hp, agree: hp.every((x) => JSON.stringify(x.events) === JSON.stringify(hp[0].events)) };
}
if (REMATCH || KILLAT) {
  const ships = (p) => {
    const by = {};
    for (const s of p.stats.spawns) (by[s.match] ??= new Set()).add(`${s.slot}=${s.ship}`);
    return Object.fromEntries(Object.entries(by).map(([m, v]) => [m, [...v].sort().join(',')]));
  };
  const a = ships(peers[0]), b = ships(peers[1]);
  const matches = Object.keys(a).filter((m) => m in b);
  verdict.rematch = {
    perPeer: peers.map((p) => ({ name: p.name, matchEnds: p.stats.matchEnds, rematches: p.stats.rematches, sessions: p.stats.sessions })),
    shipsAgree: matches.every((m) => a[m] === b[m]),
    ships: matches.map((m) => `${m}: ${a[m]}${a[m] === b[m] ? '' : ' VS ' + b[m]}`),
  };
}
if (ULT_S) {
  // A trigger the other peer hadn't confirmed when the run stopped can
  // be missing there, so only the full sets are compared, not required.
  const u = peers.map((p) => (p.stats.ults ? [...p.stats.ults].sort() : []));
  verdict.ult = { perPeer: u, agree: u.every((x) => JSON.stringify(x) === JSON.stringify(u[0])) };
}
if (MELEE) {
  verdict.melee = {
    pools: peers.map((p) => p.stats.pools ?? null),
    deploys: peers.map((p) => [...new Set(p.stats.deploys ?? [])]),
  };
  verdict.melee.agree = verdict.melee.pools.every((x) => x === verdict.melee.pools[0]) &&
    JSON.stringify(verdict.melee.deploys[0]) === JSON.stringify(verdict.melee.deploys[1]);
}
if (!MELEE) {
  verdict.select = { picks: peers.map((p) => p.stats.picks ?? null) };
  verdict.select.agree = verdict.select.picks.every((x) => x && x === verdict.select.picks[0]);
}
if (SHIPS) {
  // Which ship pairs desynced (per match, from either peer's log).
  const spawnsOf = (m) => [...new Set(peers[0].stats.spawns.filter((x) => x.match === m).map((x) => `${x.slot}=${x.ship}`))].sort().join(', ');
  const bad = {};
  for (const p of peers) for (const [m, n] of Object.entries(p.stats.desyncByMatch ?? {})) bad[m] = Math.max(bad[m] ?? 0, n);
  verdict.sweep = {
    matches: peers[0].stats.sessions,
    tested: [...new Set(peers[0].stats.spawns.map((x) => x.ship))].length,
    desynced: Object.entries(bad).map(([m, n]) => `match ${m} (${spawnsOf(Number(m))}): ${n}`),
  };
}
if (LEAVE_AT != null) {
  const p0 = peers[0].stats;
  verdict.leave = { how: LEAVE_HOW, at: LEAVE_AT, sawDisconnect: p0.peerDisconnected > 0, opponentLeftAt: p0.oppLeft, backToMenu: p0.menuAfterLeave, panics: p0.panics };
}
printLobby();
summary.verdict = verdict;
fs.writeFileSync(path.join(OUT, 'summary.json'), JSON.stringify(summary, null, 2));
log('verdict', JSON.stringify(verdict));

await browser.close();
signal?.kill();
server.close();
process.exit(peers.every((p) => p.stats.sessionUpAt && p.stats.panics === 0) ? 0 : 1);
