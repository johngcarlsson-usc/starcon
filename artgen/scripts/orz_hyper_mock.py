"""Game-view mock of the Orz hyper combo built only from the exported sprites
(assets/ships_hd/orzne: r*.png, shot_d/, hyper/roll, hyper/under, hyper/turret),
to show what the game will draw. Writes PNG frames to work/orz_hyper/mock/.

    .venv/bin/python scripts/orz_hyper_mock.py
"""
import math
from pathlib import Path

from PIL import Image, ImageDraw

ART = Path(__file__).resolve().parent.parent
HD = ART.parent / "assets" / "ships_hd" / "orzne"
OUT = ART / "work" / "orz_hyper" / "mock"
FPS = 60
Z = 3            # display zoom (HD px -> screen px)
W, H = 1280, 720
BG = (20, 22, 30)
HEADING = 5      # hull frame index (about 28 degrees)
T_ROLL, ROLL_S, T_AIM, T_FIRE, T_END = 0.4, 0.3, 0.75, 0.95, 3.4
RATE, SPEED = 15.0, 1500.0  # shots/s, screen px/s


def load(p):
    im = Image.open(p).convert("RGBA")
    return im.resize((im.width * Z, im.height * Z), Image.LANCZOS)


def frame_for(deg):
    return int(round((deg % 360) / 5.625)) % 64


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for f in OUT.glob("*.png"):
        f.unlink()
    hull = load(HD / f"r{HEADING:02}.png")
    turret_n = load(HD / "shot_d" / f"r{HEADING:02}.png")
    under = load(HD / "hyper" / "under" / f"r{HEADING:02}.png")
    roll = [Image.open(p).convert("RGBA") for p in sorted((HD / "hyper" / "roll").glob("f*.png"))]
    turrets = [load(HD / "hyper" / "turret" / f"r{i:02}.png") for i in range(64)]
    cx, cy = W // 2 - 140, H // 2 + 60
    hdg_deg = HEADING * 5.625

    def target(t):
        a = math.radians(-20 + 38 * t)
        return (cx + 430 * math.cos(a), cy - 120 - 210 * math.sin(a))

    def aim_deg(t):  # screen heading: 0 = up, clockwise
        tx, ty = target(t)
        return math.degrees(math.atan2(tx - cx, -(ty - cy)))

    shots = [T_FIRE + n / RATE for n in range(int((T_END - T_FIRE) * RATE))]
    n = int(T_END * FPS)
    for i in range(n + 1):
        t = i / FPS
        im = Image.new("RGBA", (W, H), BG + (255,))
        d = ImageDraw.Draw(im)
        tx, ty = target(t)
        d.ellipse([tx - 9, ty - 9, tx + 9, ty + 9], fill=(170, 40, 35), outline=(255, 120, 90), width=2)
        if t < T_ROLL:
            sprite = [hull, turret_n]
        elif t < T_ROLL + ROLL_S:
            k = min(len(roll) - 1, int((t - T_ROLL) * FPS))
            r = roll[k].resize((roll[k].width * Z, roll[k].height * Z), Image.LANCZOS)
            sprite = [r.rotate(-hdg_deg, resample=Image.BICUBIC)]  # ship-local -> heading
        else:
            u = min(1.0, max(0.0, (t - T_AIM) / 0.18))
            ang = hdg_deg + u * (((aim_deg(t) - hdg_deg + 180) % 360) - 180)
            sprite = [under, turrets[frame_for(ang)]]
        for sp in sprite:
            im.alpha_composite(sp, (int(cx - sp.width / 2), int(cy - sp.height / 2)))
        # tracers from the turret muzzle (about 30 HD px out along the barrel)
        last = None
        for ts in shots:
            if ts > t:
                break
            last = ts
            a = math.radians(aim_deg(ts))
            mx, my = cx + 30 * Z * math.sin(a), cy - 30 * Z * math.cos(a)
            dist = math.hypot(tx - mx, ty - my)
            travel = (t - ts) * SPEED
            if travel > dist:
                if travel - dist < SPEED / FPS * 1.5:
                    d.ellipse([tx - 16, ty - 16, tx + 16, ty + 16], fill=(255, 220, 140))
                continue
            ux, uy = (tx - mx) / dist, (ty - my) / dist
            px, py = mx + ux * travel, my + uy * travel
            d.line([px - ux * 22, py - uy * 22, px, py], fill=(255, 205, 110), width=4)
        if last is not None and t - last < 1.6 / FPS:
            a = math.radians(aim_deg(t))
            mx, my = cx + 30 * Z * math.sin(a), cy - 30 * Z * math.cos(a)
            d.ellipse([mx - 11, my - 11, mx + 11, my + 11], fill=(255, 235, 170))
        im.convert("RGB").save(OUT / f"m{i:04}.png")


if __name__ == "__main__":
    main()
