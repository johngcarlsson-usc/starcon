"""Run against the staged, compiled WASM game. No external matchmaking."""
from pathlib import Path
import functools
import threading
from http.server import ThreadingHTTPServer

from playwright.sync_api import sync_playwright
from test_browser import Quiet

root = Path('dist').resolve()
server = ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(Quiet, directory=root))
threading.Thread(target=server.serve_forever, daemon=True).start()
try:
    with sync_playwright() as pw:
        browser = pw.chromium.launch(args=['--enable-unsafe-swiftshader', '--use-angle=swiftshader'])
        page = browser.new_page(viewport={'width': 960, 'height': 540})
        page.on('pageerror', lambda e: print('page error:', str(e)[:300]))
        requests = []
        page.on('request', lambda r: requests.append(r.url))
        page.goto(f'http://127.0.0.1:{server.server_port}/', timeout=90000)
        page.wait_for_function('window.starconAssetStats?.hits >= 26 && document.querySelector("canvas")', timeout=90000)
        print('game startup:', page.evaluate('starconAssetStats'))
        print('startup requests:', len(requests))
        print('pack requests:', sum(u.endswith('.bin') for u in requests))
        assert not any('/assets/ships/' in u or '/assets/atlases/' in u for u in requests)
        page.context.set_offline(True)
        # Use the same class list as the atlas build, including unmanifested ships.
        import re
        paths = re.findall(r'ShipClass::\w+ => "([a-z]{5})",', Path('src/ship.rs').read_text())
        assert len(paths) == 26
        requests.clear()
        result = page.evaluate("""async codes => {
            let bytes = 0;
            for (let round = 0; round < 3; ++round) {
                for (const code of codes) {
                    const r = await fetch('./assets/atlases/' + code + '.png');
                    if (!r.ok) throw Error(code);
                    const bitmap = await createImageBitmap(await r.blob());
                    if (round === 0) bytes += bitmap.width * bitmap.height * 4;
                    bitmap.close();
                }
            }
            return bytes;
        }""", paths)
        print('offline hull reads: 78, network requests:', len(requests), 'atlas RGBA bytes:', result)
        assert not any('/assets/' in u for u in requests), requests
        browser.close()
finally:
    server.shutdown()
    server.server_close()
