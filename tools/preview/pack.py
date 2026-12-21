"""Build a standalone preview in a fresh staging directory, never edit assets/."""
import hashlib
import io
import json
from pathlib import Path
import re
import sys

from PIL import Image

LIMIT = 12 * 1024 * 1024
TYPES = {'.png': 'image/png', '.wav': 'audio/wav', '.mp3': 'audio/mpeg',
         '.ogg': 'audio/ogg', '.wgsl': 'text/plain', '.ttf': 'font/ttf'}


def frame(code, i):
    if code in ('chebr', 'orzne'):
        return f'ship_s_{i:02}_tga.png'
    if code == 'alabc':
        return f'ship_s_{i:03}_tga.png'
    if code == 'druma':
        return f'ship_s{i:02}_bmp.png' if i else 'ship_s00.png'
    if code == 'vuxin':
        return f'ship_x{i:02}_bmp.png' if i > 1 else f'ship_s{i:02}.png'
    return f'ship_s{i+1:02}.png'


def atlas(paths):
    frames = [Image.open(p).convert('RGBA') for p in paths]
    w, h = frames[0].size
    sheet = Image.new('RGBA', ((w+2)*8, (h+2)*8))
    boxes = []
    for i, img in enumerate(frames):
        if img.size != (w, h):
            raise ValueError(f'Frame size changed at {paths[i]}')
        x, y = (i % 8)*(w+2)+1, (i // 8)*(h+2)+1
        boxes.append((x, y, x+w, y+h))
        sheet.paste(img, (x, y))
    stream = io.BytesIO()
    sheet.save(stream, format='PNG')
    check = Image.open(io.BytesIO(stream.getvalue()))
    for box, img in zip(boxes, frames):
        if check.crop(box).tobytes() != img.tobytes():
            raise ValueError(f'Atlas round trip failed at {paths[0]} {box}')
    return stream.getvalue(), sheet.width * sheet.height * 4


def build(root, out, codes, html):
    packs, omit = [], set()
    data, index = bytearray(), []
    stats = dict(hulls=len(codes), frames=64*len(codes), frame_bytes=0,
                 sheet_bytes=0, sheet_rgba_bytes=0, packed_entries=0)

    def flush():
        if not data:
            return
        header = json.dumps(index, separators=(',', ':')).encode()
        payload = len(header).to_bytes(4, 'little') + header + data
        name = hashlib.sha256(payload).hexdigest() + '.bin'
        (out / name).write_bytes(payload)
        packs.append([name, len(payload)])
        data.clear()
        index.clear()

    def add(name, blob):
        if data and len(data)+len(blob) > LIMIT:
            flush()
        index.append([name, len(blob), TYPES[Path(name).suffix.lower()]])
        data.extend(blob)
        stats['packed_entries'] += 1

    for code in codes:
        paths = [root / 'ships' / code / 'sprites' / frame(code, i) for i in range(64)]
        blob, rgba = atlas(paths)
        stats['sheet_rgba_bytes'] += rgba
        stats['frame_bytes'] += sum(p.stat().st_size for p in paths)
        stats['sheet_bytes'] += len(blob)
        add(f'atlases/{code}.png', blob)
        omit.update(paths[1:])  # keep the original frame zero for collider outlines
    flush()
    for path in sorted(root.rglob('*')):
        if not path.is_file() or path in omit:
            continue
        key = path.relative_to(root).as_posix()
        if key.startswith('legacy-dat/') or path.suffix.lower() not in TYPES:
            continue
        if key in ('ui/icon-180.png', 'ui/icon-192.png', 'music/title.mp3', 'music/melee.mp3'):
            dest = out / 'assets' / key
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(path.read_bytes())
            continue
        add(key, path.read_bytes())
    flush()
    stats.update(packs=len(packs), pack_bytes=sum(size for _, size in packs))
    js = Path(__file__).with_name('assets.js').read_text()
    marker = "init('./starcon_bg.wasm?v=__BUILD_SHA__')"
    if html.count(marker) != 1:
        raise ValueError('Unexpected WASM entry point')
    html = html.replace(marker, js + '\n    prepareAssets(' + json.dumps(packs) +
                        ').then(() => ' + marker + ')')
    html = html.replace('first load is ~50 MB, subsequent loads are instant', 'Preparing game assets…')
    (out / 'index.html').write_text(html)
    return stats


if __name__ == '__main__':
    codes = re.findall(r'ShipClass::\w+ => "([a-z]{5})",', Path('src/ship.rs').read_text())
    if len(set(codes)) != 26 or len(codes) != 26:
        raise ValueError('Check class list against ALL_CLASSES')
    out = Path(sys.argv[1])
    stats = build(Path('assets'), out, codes, Path('web/index.html').read_text())
    for name in ('index.html', 'manifest.json'):
        source = (out if name == 'index.html' else Path('web')) / name
        (out / name).write_text(source.read_text().replace('__BUILD_SHA__', sys.argv[2]))
    print(json.dumps(stats, indent=2))
