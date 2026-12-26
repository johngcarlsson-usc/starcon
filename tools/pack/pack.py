#!/usr/bin/env python3
"""Bundle assets/ into dist/packs/*.bin and switch dist/index.html to them.

    tools/pack/pack.py DIST [--zip starcon-itch.zip]

DIST already holds the wasm-bindgen output and index.html. One bundle per
ship (classic), per HD ship and HD part, and per combo's sounds; everything
the menu needs is in `core` plus a few `start-N` bundles. The browser side is
web/assetpacks.js. Standard library only.

startup_ships.txt lists the ship files the game loads on the way to the menu.
It is only an optimisation: a file missing from it is still served, from its
ship's bundle.
"""
import argparse, hashlib, json, shutil, sys, zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ASSETS = ROOT / "assets"
TYPES = {".png": "image/png", ".wav": "audio/wav", ".mp3": "audio/mpeg", ".ogg": "audio/ogg",
         ".wgsl": "text/plain", ".ttf": "font/ttf", ".json": "application/json",
         ".ini": "text/plain", ".txt": "text/plain"}
SKIP = ("legacy-dat/", "ai/")
LOOSE = ("music/", "ui/icon-")  # referenced by index.html, or long streams
START_CHUNK = 12_000_000


def pack_of(path, where):
    """Must match packOf() in web/assetpacks.js."""
    if path in where:
        return where[path]
    p = path.split("/")
    if p[0] == "ships" and len(p) > 2:
        return f"ships-{p[1]}"
    if p[0] == "ships_hd" and len(p) > 3:
        return f"hd-{p[1]}-{p[2]}"
    if p[0] == "ships_hd" and len(p) > 2:
        return f"hd-{p[1]}"
    if p[0] == "ultimate":
        return f"combos-{p[1][:5]}"
    if p[0] == "heist":
        return "heist"
    return "core"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dist", type=Path)
    ap.add_argument("--zip", type=Path)
    a = ap.parse_args()
    files = sorted(p.relative_to(ASSETS).as_posix() for p in ASSETS.rglob("*")
                   if p.is_file() and p.suffix.lower() in TYPES)
    files = [f for f in files if not f.startswith(SKIP)]

    where = {}
    startup = set((ROOT / "tools/pack/startup_ships.txt").read_text().split())
    where.update({f: "core" for f in files if f in startup})
    # Captain portraits and voices are all preloaded: a few mid-size bundles.
    n = size = 0
    for f in files:
        if f.startswith("ultimate/portrait_") or f.endswith("_voi.wav") or f == "ultimate/arisk_stinger.mp3":
            where[f] = f"start-{n}"
            size += (ASSETS / f).stat().st_size
            if size > START_CHUNK:
                n, size = n + 1, 0

    out = a.dist / "packs"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    loose = a.dist / "assets"
    if loose.is_symlink():  # tools/netharness/build.sh links the whole tree
        loose.unlink()
    elif loose.exists():
        shutil.rmtree(loose)
    groups = {}
    for f in files:
        if f.startswith(LOOSE):
            (loose / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ASSETS / f, loose / f)
        else:
            groups.setdefault(pack_of(f, where), []).append(f)

    packs, total = {}, 0
    for name, members in sorted(groups.items()):
        blobs = [(ASSETS / f).read_bytes() for f in members]
        head = json.dumps([[f, len(b), TYPES[Path(f).suffix.lower()]] for f, b in zip(members, blobs)],
                          separators=(",", ":")).encode()
        data = len(head).to_bytes(4, "little") + head + b"".join(blobs)
        (out / f"{name}.bin").write_bytes(data)
        packs[name] = hashlib.sha256(data).hexdigest()[:12]
        total += len(data)

    # Only paths the naming rule would place elsewhere need listing.
    where = {f: p for f, p in where.items() if pack_of(f, {}) != p}
    index = json.dumps({"packs": packs, "where": where}, separators=(",", ":"))
    js = (ROOT / "web/assetpacks.js").read_text().replace("__PACK_INDEX__", index)
    page = a.dist / "index.html"
    html = page.read_text()
    if html.count("<!-- ASSET_PACKS -->") != 1:
        sys.exit("index.html has no <!-- ASSET_PACKS --> marker (already packed?)")
    wasm = a.dist / "starcon_bg.wasm"  # for the loading bar
    html = html.replace("__WASM_SIZE__", str(wasm.stat().st_size if wasm.exists() else 0))
    page.write_text(html.replace("<!-- ASSET_PACKS -->", "<script>\n" + js + "</script>"))

    shipped = [p for p in a.dist.rglob("*") if p.is_file()]
    print(f"{len(files)} assets -> {len(packs)} bundles, {total/1e6:.0f} MB; "
          f"site is {len(shipped)} files, {sum(p.stat().st_size for p in shipped)/1e6:.0f} MB, "
          f"largest {max(p.stat().st_size for p in shipped)/1e6:.0f} MB")
    if a.zip:
        with zipfile.ZipFile(a.zip, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
            for p in sorted(shipped):
                z.write(p, p.relative_to(a.dist).as_posix())
        print(f"{a.zip}: {a.zip.stat().st_size/1e6:.0f} MB")


main()
