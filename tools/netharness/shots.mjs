// UI screenshot helper: serves the built dist, opens the game and
// captures screenshots after scripted key/click steps.
//   node tools/netharness/shots.mjs --out=DIR [--size=1280x720] [--steps=JSON]
// steps: [{"wait":ms}|{"key":"Enter"}|{"click":[x,y]}|{"shot":"name"}|{"q":"query"}]
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { chromium } = require('playwright');
const args = Object.fromEntries(process.argv.slice(2).map((a) => { const i = a.indexOf('='); return [a.slice(2, i < 0 ? undefined : i), i < 0 ? '1' : a.slice(i + 1)]; }));
const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname), '../..');
const DIST = path.resolve(args.dist ?? path.join(ROOT, 'target/netharness-dist'));
const OUT = path.resolve(args.out ?? path.join(ROOT, 'target/shots'));
const [W, H] = (args.size ?? '1280x720').split('x').map(Number);
const PORT = Number(args.port ?? 8091);
const steps = JSON.parse(args.steps ?? '[{"wait":9000},{"shot":"menu"}]');
fs.mkdirSync(OUT, { recursive: true });
const MIME = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.png': 'image/png', '.ttf': 'font/ttf', '.ogg': 'audio/ogg', '.wav': 'audio/wav' };
const server = http.createServer((req, res) => {
  const p = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  const f = path.join(DIST, p === '/' ? 'index.html' : p);
  fs.readFile(f, (err, data) => { if (err) { res.writeHead(404).end(); return; } res.writeHead(200, { 'content-type': MIME[path.extname(f)] ?? 'application/octet-stream' }); res.end(data); });
});
await new Promise((r) => server.listen(PORT, '127.0.0.1', r));
const browser = await chromium.launch({ args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist', '--autoplay-policy=no-user-gesture-required'] });
const page = await (await browser.newContext({ viewport: { width: W, height: H } })).newPage();
const log = fs.createWriteStream(path.join(OUT, 'console.log'));
page.on('console', (m) => log.write(m.text() + '\n'));
await page.goto(`http://127.0.0.1:${PORT}/${args.q ? '?' + args.q : ''}`);
for (const s of steps) {
  if (s.wait) await new Promise((r) => setTimeout(r, s.wait));
  if (s.key) { await page.keyboard.down(s.key); await new Promise((r) => setTimeout(r, 80)); await page.keyboard.up(s.key); await new Promise((r) => setTimeout(r, 150)); }
  if (s.click) { await page.mouse.move(s.click[0], s.click[1]); await new Promise((r) => setTimeout(r, 120)); await page.mouse.down(); await new Promise((r) => setTimeout(r, 120)); await page.mouse.up(); await new Promise((r) => setTimeout(r, 200)); }
  if (s.move) { await page.mouse.move(s.move[0], s.move[1]); await new Promise((r) => setTimeout(r, 200)); }
  if (s.shot) await page.screenshot({ path: path.join(OUT, `${s.shot}.png`) });
}
await browser.close();
server.close();
