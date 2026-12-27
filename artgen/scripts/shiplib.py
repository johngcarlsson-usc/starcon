"""Shared helpers: locate the repo, list ships, read their info, and find each
ship's original rotation frames (mirrors `rotation_frame_filename` in
src/ship.rs, with a pattern-based fallback for ships whose naming the
table doesn't cover)."""

from __future__ import annotations

import configparser
import json
import re
from pathlib import Path

ARTGEN = Path(__file__).resolve().parent.parent
REPO = ARTGEN.parent
SHIPS = REPO / "assets" / "ships"
HD = REPO / "assets" / "ships_hd"
WORK = ARTGEN / "work"

# HD output scale: HD frames are SCALE x the original canvas, and the game
# draws them at 1/SCALE. The one place to change it; export_inputs.py writes
# it into info.json, which the renderer and checks read back.
SCALE = 2

# Ships that carry one hull image the game rotates at runtime.
SINGLE_SPRITE = {
    "neodr", "iceco", "leimu", "uxjba", "vioge", "hubde", "neccr", "yurpa",
    "glacr", "lyrwa", "vezba", "koapa", "sclfr", "ulzin", "alhdr", "gahmo",
    "rogsq", "arkpi", "kolfl",
}
# TW-Light ships with a single hull image (see `twl::single_sprite_file`).
SINGLE_SPRITE_FILE = {
    **{c: "ship_s01.png" for c in (
        "aktgu artem ayrbs batde clofl crapl djila fopsl fweav garty gerhe klidr korsn mekpi "
        "moisp panav phepa quawr samat sefna staba telno tougr uosli venke xilcr yevme zeksh "
        "nisha deees ducla koaja oliha quasi radfi xxxas xxxma").split()},
    "qlore": "ship_x00_bmp.png", "rekas": "ship_x00_bmp.png", "geror": "ship_s0_00_bmp.png",
    "ostor": "ship_s0_00_bmp.png", "plala": "ship_s00_bmp.png",
}


def _table_name(code: str, i: int) -> str | None:
    if code in ("chebr", "orzne"):
        return f"ship_s_{i:02}_tga.png"
    if code == "alabc":
        # 128 frames (2.8125 deg steps) for a full turn: take every second
        return f"ship_s_{2 * i:03}_tga.png"
    if code == "druma":
        return "ship_s00.png" if i == 0 else f"ship_s{i:02}_bmp.png"
    if code == "vuxin":
        return f"ship_s{i:02}.png" if i <= 1 else f"ship_x{i:02}_bmp.png"
    if code == "tauar":
        return f"ship_s0_{i:02}.png"
    if code == "tauem":
        return f"ship_s00_{i:02}.png"
    if code in ("taule", "hydcr"):
        return f"ship_s_{i:04}.png"
    if code == "taumc":
        return f"ship_s{i:02}.png"
    if code == "taust":
        return f"ship_s_{i:02}.png"
    if code == "dajem":
        return f"ship_s5_{i:04}.png"
    return None


# Extra sprite sets the game draws for a ship besides its hull frames
# (src/ship.rs overlay_frames_for / modes_for, src/sc3.rs AltLook).
# Pipeline code "<ship>@<set>"; HD output in assets/ships_hd/<ship>/<set>/.
# Value: (filename pattern, first index, role). One file = rotated at runtime.
PARTS = {
    "orzne@shot_d": ("shot_d_{:02}_tga.png", 0, "turret drawn on top of the hull"),
    "taumc@shot_e": ("shot_e{:02}.png", 0, "swivelling turret drawn on top of the hull"),
    "chmav@shot_b": ("shot_b{:02}.png", 1, "orbiting satellite (three per ship)"),
    # Alary: three twin-barrel turrets, one per hull corner, 128 frames each
    # (every second used). t0 = idle, t1 = firing (orange glow). shot_t00.png
    # is a single copy of the idle turret, not a separate object.
    "alabc@shot_t0": ("shot_t0_{:03}_tga.png", 0, "corner turret, idle (three per ship)", 2),
    "alabc@shot_t1": ("shot_t1_{:03}_tga.png", 0, "corner turret, firing (three per ship)", 2),
    "mmrxf@shot_b": ("shot_b{:02}.png", 1, "alternate form (Y-wing)"),
    "andgu@shot_c": ("shot_c{:02}.png", 1, "alternate form (Blazer comet)"),
    "plopl@shot_b": ("shot_b{:02}.png", 1, "alternate look"),
    "dakvi@shot_a": ("shot_a{:02}.png", 1, "alternate look"),
    "harra@shot_b": ("shot_b{:02}.png", 1, "alternate look"),
    "bipka@shot_b": ("shot_b{:02}.png", 1, "second (right) hull, tethered to the first"),
    "sefn2@ship_x": ("ship_x{:02}.png", 1, "left tentacle arm, drawn over the hull"),
    "sefn2@ship_y": ("ship_y{:02}.png", 1, "right tentacle arm, drawn over the hull"),
    # Rogue Squadron: the game draws an invisible leader plus 11 fighters with
    # SHOT_A01, which is the sprite staged here as ship_base.png (one image,
    # rotated at runtime). The fighter is what shows in play.
    "rogsq@shot_a01": ("ship_base.png", None, "squadron fighter (11 per ship), single sprite"),
    # Arkanoid Pincer: two grabbers, one image each, rotated at runtime by the
    # game (src/twl/b9.rs). Originals are in artgen/sources/ (SOURCE_OVERRIDE).
    "arkpi@shot_a01": ("arkpi_shot_a01.png", None, "left grabber, single sprite"),
    "arkpi@shot_a02": ("arkpi_shot_a02.png", None, "right grabber, single sprite"),
}


def base_code(code: str) -> str:
    return code.split("@")[0]


def hd_dir(code: str) -> Path:
    """Output folder: assets/ships_hd/<ship>/ or, for a part, .../<ship>/<set>/."""
    return HD / base_code(code) / code.split("@")[1] if "@" in code else HD / code


def part_codes() -> list[str]:
    return sorted(PARTS)


def ship_codes() -> list[str]:
    return sorted(
        p.name for p in SHIPS.iterdir()
        if p.is_dir() and (p / "sprites").is_dir() and (SHIPS / f"{p.name}.ini").exists()
    )


def ship_info(code: str) -> dict:
    if "@" in code:
        info = ship_info(base_code(code))
        info.update(code=code, part=code.split("@")[1], role=PARTS[code][2],
                    name=f"{info['name']}: {PARTS[code][2]}")
        return info
    cp = configparser.ConfigParser(inline_comment_prefixes=(";",), strict=False)
    cp.optionxform = str
    try:
        cp.read(SHIPS / f"{code}.ini", encoding="latin-1")
    except configparser.Error:
        pass
    info = cp["Info"] if cp.has_section("Info") else {}
    ship = cp["Ship"] if cp.has_section("Ship") else {}
    name = info.get("Name") or " ".join(
        x for x in (info.get("Name1"), info.get("Name2")) if x
    ) or code
    desc_path = SHIPS / f"{code}.txt"
    desc = desc_path.read_text(encoding="utf-8", errors="replace").strip() if desc_path.exists() else ""

    def num(k):
        try:
            return float(str(ship.get(k, "")).split()[0])
        except (ValueError, IndexError):
            return None

    return {
        "code": code,
        "name": name,
        "origin": info.get("Origin", ""),
        "description": desc,
        "crew": num("CrewMax"),
        "battery": num("BattMax"),
        "mass": num("Mass"),
        "speed": num("SpeedMax"),
    }


# Ships whose staged sprite in assets/ships is wrong. iceco's ship_base.png
# is a 55x30 captain-panel picture (SHIP_P01); the real hull is SHIP_S01 in
# assets/legacy-dat/timewarp-2006/ships/shpiceco.dat, extracted with
# artgen/tools/read_dat.py into artgen/sources/.
ARTGEN_DIR = Path(__file__).resolve().parent.parent
# lyrwa/vezba/rogsq/kolfl: ship_base.png is a weapon shot (SHOT_C00, SHOT_E01,
# SHOT_A01, SHOT_A0x); the hull is SHIP_S01 in the same dat (audit 2026-12-13).
SOURCE_OVERRIDE = {c: f"sources/{c}/ship_base.png" for c in ("iceco", "lyrwa", "vezba", "rogsq", "kolfl")}
SOURCE_OVERRIDE.update({f"arkpi@{s}": f"sources/arkpi/arkpi_{s}.png" for s in ("shot_a01", "shot_a02")})


def rotation_frames(code: str) -> list[Path]:
    """Original frames, index 0 = north, then clockwise on screen (as the game indexes them). A single-sprite
    ship returns one frame."""
    sprites = SHIPS / base_code(code) / "sprites"
    if code in SOURCE_OVERRIDE:
        return [ARTGEN_DIR / SOURCE_OVERRIDE[code]]
    if code in PARTS:
        pat, first = PARTS[code][0], PARTS[code][1]
        step = PARTS[code][3] if len(PARTS[code]) > 3 else 1
        if first is None:
            return [sprites / pat]
        return [sprites / pat.format(first + i * step) for i in range(64)]
    if code in SINGLE_SPRITE:
        return [sprites / "ship_base.png"]
    if code in SINGLE_SPRITE_FILE:
        return [sprites / SINGLE_SPRITE_FILE[code]]
    names = [_table_name(code, i) for i in range(64)]
    if names[0] is None:
        names = [f"ship_s{i + 1:02}.png" for i in range(64)]
    paths = [sprites / n for n in names]
    if all(p.exists() for p in paths):
        return paths
    # Fallback: the largest family of `ship_*` files sharing one name
    # pattern apart from the final number, sorted by that number.
    groups: dict[str, list[tuple[int, Path]]] = {}
    for p in sprites.glob("ship_*.png"):
        m = re.match(r"^(.*?)(\d+)([^\d]*)$", p.stem)
        if not m:
            continue
        key = m.group(1) + "#" + m.group(3)
        groups.setdefault(key, []).append((int(m.group(2)), p))
    if not groups:
        return []
    best = max(groups.values(), key=lambda g: (len(g) == 64, len(g)))
    best.sort()
    return [p for _, p in best]


def load_json(path: Path, default):
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return default


def hd_canvas(code: str) -> tuple[int, int]:
    """(hd_w, hd_h) for a ship, from work/inputs/<code>/info.json."""
    info = load_json(WORK / "inputs" / code / "info.json", None)
    if info is None:
        raise SystemExit(f"run `python scripts/export_inputs.py {code}` first")
    if info.get("scale", 4) != SCALE:
        raise SystemExit(f"{code}: info.json is for scale {info.get('scale', 4)}, SCALE is {SCALE}: "
                         "re-run scripts/export_inputs.py")
    return info["hd_w"], info["hd_h"]


def original_frame(code: str, frames, i: int):
    """Original frame i as an RGBA image on the HD canvas size / SCALE, pivot
    centred. Single-sprite ships are rotated clockwise, matching the game."""
    from PIL import Image
    w, h = hd_canvas(code)
    w, h = w // SCALE, h // SCALE
    src = Image.open(frames[0] if len(frames) == 1 else frames[i]).convert("RGBA")
    canvas = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    canvas.alpha_composite(src, ((w - src.width) // 2, (h - src.height) // 2))
    if len(frames) == 1:
        canvas = canvas.rotate(-i * 360 / 64, resample=Image.BICUBIC)
    return canvas
