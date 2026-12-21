"""Exercise the pack loader in Chromium without a GPU or game server."""
import functools
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import shutil
import tempfile
import threading

from PIL import Image
from playwright.sync_api import sync_playwright

from pack import build, frame


class Quiet(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def check(temp):
    raw = temp / 'raw'
    ship = raw / 'ships/arisk/sprites'
    ship.mkdir(parents=True)
    for i in range(64):
        path = ship / frame('arisk', i)
        actual = Path('assets/ships/arisk/sprites') / path.name
        if actual.exists():
            shutil.copyfile(actual, path)
        else:
            Image.new('RGBA', (40, 40), (i, 255-i, 7, 255)).save(path)
    (raw / 'fire.wav').write_bytes(b'RIFF')
    out = temp / 'preview'
    out.mkdir()
    stats = build(raw, out, ['arisk'], Path('web/index.html').read_text())
    print(stats)
    (out / 'starcon.js').write_text('export default async function init() {window.ready = true}')
    server = ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Quiet, directory=temp))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with sync_playwright() as pw:
            browser = pw.chromium.launch()
            page = browser.new_page()
            seen = []
            page.on('request', lambda r: seen.append(r.url))
            url = f'http://127.0.0.1:{server.server_port}/preview/'
            page.goto(url)
            page.wait_for_function('window.ready', timeout=8000)
            assert page.evaluate('starconAssetStats.downloads') == stats['packs']
            page.context.set_offline(True)
            seen.clear()
            result = page.evaluate("""async () => {
                for (let round = 0; round < 3; ++round) {
                  const req = new Request(new URL('./assets/atlases/arisk.png', location.href));
                  const image = await createImageBitmap(await (await fetch(req)).blob());
                  if (image.width !== 336 || image.height !== 336) throw Error('bad sheet');
                  image.close();
                  const sound = await (await fetch('./assets/fire.wav?v=123')).text();
                  if (sound !== 'RIFF') throw Error('bad sound');
                  const hull = await fetch('./assets/ships/arisk/sprites/ship_s01.png');
                  if (!hull.ok) throw Error('missing collider');
                }
                return starconAssetStats;
            }""")
            print('offline', result)
            assert result['hits'] == 9 and not result['misses'] and not seen
            page.context.set_offline(False)
            page.reload()
            page.wait_for_function('window.ready', timeout=8000)
            assert page.evaluate('starconAssetStats.cached') == stats['packs']
            assert not any(u.endswith('.bin') for u in seen)
            print('warm reload: 0 pack downloads')
            page.evaluate("""async () => {
                const c = await caches.open((await caches.keys())[0]);
                const r = (await c.keys())[0];
                await c.put(r, new Response(new Uint8Array((await (await c.match(r)).arrayBuffer()).byteLength)));
            }""")
            page.reload()
            page.wait_for_function('window.ready', timeout=8000)
            assert page.evaluate('starconAssetStats.downloads') == 1
            print('corrupt cache: reacquired only damaged pack')
            browser.close()
    finally:
        server.shutdown()
        server.server_close()


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory))
