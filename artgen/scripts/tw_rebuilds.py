"""Hand-built models for TimeWarp ships whose first HD pass still looked primitive.
    blender -b -P scripts/tw_rebuilds.py -- lyrwa|koapa|arkpi|arkpi@shot_a01|arkpi@shot_a02
Units: original sprite pixels. l = right of the canvas centre, p = down the sprite (nose small), z = up. Render with --px.
arkpi@shot_a01 / shot_a02 are the left and right grabbers, which the game draws and moves separately from the hull."""
import os, sys
from pathlib import Path
H = (Path(__file__).resolve().parent / "trio_ships.py").read_text()
exec(H[:H.index("def ship1()")])
import numpy as np
SHIP = CODE.split("@")[0]; HALF = {"lyrwa": 42, "koapa": 24, "arkpi": 48}[SHIP]
V = lambda l, p, z: Vector((l * K, -(p - HALF) * K, z * K))

def curve(pts, n):
    """Smooth curve through points (any dimension), n samples, even in chord length."""
    P0 = np.array(pts, float); d = np.r_[0, np.cumsum(np.linalg.norm(np.diff(P0[:, :2], axis=0), axis=1))]; m = np.gradient(P0, d, axis=0); out = []
    for t in np.linspace(0, d[-1], n):
        i = min(np.searchsorted(d, t, "right") - 1, len(d) - 2); h = d[i + 1] - d[i]; u = (t - d[i]) / h
        out.append((2 * u**3 - 3 * u**2 + 1) * P0[i] + (u**3 - 2 * u**2 + u) * h * m[i] + (-2 * u**3 + 3 * u**2) * P0[i + 1] + (u**3 - u**2) * h * m[i + 1])
    return np.array(out)
def blade(pts, inward, mo, mi, s=1, ridge=.36, hz=.42, z=0, n=56, bev=.5, hmin=.35):
    """Curved blade: pts = (l, p, width) along the outer edge; a ridge splits the outer (mo) from the inner face (mi)."""
    C = curve(pts, n); T = np.gradient(C[:, :2], axis=0); T /= np.linalg.norm(T, axis=1)[:, None]; N = np.c_[-T[:, 1], T[:, 0]] * inward; R = []
    for (l, p, w), nn in zip(C, N):
        w = max(w, .35); h = max(hmin, w * hz); f = lambda t, zz: (s * (l + nn[0] * w * t), p + nn[1] * w * t, z + zz)
        R.append([f(0, h * .15), f(.12, h * .55), f(ridge, h), f(1, 0), f(ridge, -h), f(.12, -h * .55), f(0, -h * .15)])
    return loftc(R, [mo, mi], lambda i, j: int(i in (2, 3)), bev, 22)
def plate(l0, l1, p0, p1, z0, z1, m, s=1, nose=3., tail=2., c=.22, slant=0., bev=1.2):
    """Armour strip along the hull with a sloped front and back; slant moves the outer edge of the front back."""
    a, b = sorted((s * l0, s * l1)); w = b - a; zz = z1 - z0; R = []
    for p, k, q in ((p0, .3, .35), (p0 + nose * .5, .12, .75), (p0 + nose, 0, 1), (p1 - tail, 0, 1), (p1, .15, .6)): R.append(octa(p, a + w * k, b - w * k, z0, z0 + zz * q, c))
    if slant:
        for r in R[:3]:
            for i, (l, p, zc) in enumerate(r): r[i] = (l, p + slant * abs(abs(l) - min(l0, l1)) / (l1 - l0), zc)
    return loft(R, m, bev)
def nozzle(l, z, p0, p1, r, m, glow): tube(l, z, [(p0, r * .8), (p0 + (p1 - p0) * .35, r), (p1, r * .82)], r * .6, (p1 - p0) * .55, m, glow)

WHITE = P_("white", (214, 217, 222), .34); GREYL = P_("greyl", (160, 165, 173), .36, .15); STEEL = P_("steel2", (104, 109, 118), .36, .35); DKG = P_("dkg", (50, 53, 60), .5, .2); LN = P_("ln", (34, 35, 40), .6, coat=0)

def lyrwa():
    RD = P_("red1", (200, 26, 22)); RD2 = P_("red2", (128, 14, 14)); ORG = P_("org", (240, 118, 34)); ORG2 = P_("org2", (168, 78, 26)); YL = P_("yel", (248, 200, 16)); YL2 = P_("yel2", (178, 142, 12)); GL = P_("glow_eng", (255, 150, 60), .5, 0, 1.6); WIN = P_("win", (120, 225, 255), .2, 0, 1.1)
    for s in (1, -1):
        # wing: overlapping armour strips, highest at the root; darker second row behind the brace
        for l0, l1, p0, p1, z, a, b in ((13.6, 17, 28.5, 69.5, 5.4, GREYL, STEEL), (16.4, 20, 24.6, 69, 7.4, RD, RD2), (19.4, 23, 22.6, 67.4, 6.2, ORG, ORG2), (22.4, 27.6, 20.6, 65.4, 5., YL, YL2)):
            plate(l0, l1, p0, 44.6, -3.2, z, a, s, 4.5, .8, slant=-1.2); plate(l0 + .15, l1 - .1, 46.4, p1, -3, z - 1., b, s, .8, 3.2)
        plate(14, 27.5, 26, 66, -4.4, 1.2, DKG, s, 4, 3)
        # brace, seams, vents
        bx(s * 20.6, 45.5, 1.6, 14.6, 2.6, 9.6, STEEL, 1.2)
        for l, z in ((18.2, 6.6), (21.2, 5.4), (25, 4.2)): rod((s * l, 45.5, z - .8), (s * l, 45.5, z + .5), .75, CHR, bev=.5)
        for p in (30, 37): bx(s * 25, p, 5.02, 4.4, .35, .18, LN, 0); bx(s * 21.2, p + 1, 6.22, 3, .35, .18, LN, 0); bx(s * 18.2, p + 2, 7.42, 3, .35, .18, LN, 0)
        for i in range(4): bx(s * 25, 51 + i * 2.1, 4.02, 3.4, 1., .25, LN, 0)
        bx(s * 21.2, 56, 5.22, 2.2, 7, .2, LN, 0); bx(s * 18.2, 57, 6.42, 2.2, .35, .2, LN, 0)
        # outer gun nacelle
        l = s * 29.6; plate(27.2, 32, 18.8, 63.6, -3.4, 4.2, WHITE, s, 5, 3.4, .3); bx(l, 45.5, .6, 5.1, 2.6, 8.2, STEEL, 1); bx(l, 54, 4.25, 1.5, 11, .3, GREYL, .3); bx(l, 33, 4.25, .35, 16, .15, LN, 0)
        tubeP(l, .6, [(12.4, 1.1), (12.8, 1.45), (15.4, 1.45), (15.8, 1.05), (20, 1.05)], STEEL, 24); rod((l, 12.2, .6), (l, 13, .6), .7, HOLE, bev=0); tubeP(l, .6, [(17.4, 1.9), (21.5, 2.2)], GREYL, 24)
        nozzle(s * 29.6, .4, 62.4, 67, 1.9, STEEL, GL); nozzle(s * 24.8, .2, 64, 68.2, 1.9, STEEL, GL); nozzle(s * 20.2, .4, 66, 69.6, 1.6, STEEL, GL)
        # root machinery and the small forward guns
        bx(s * 13.4, 56, .6, 5, 19, 7, DKG, 1.2)
        for p in (49, 53, 57, 61): rod((s * 11, p, 3.6), (s * 16, p, 3.4), .8, STEEL)
        rod((s * 12.2, 26.5, 1), (s * 12.2, 47, 1), .8, GREYL, bev=.3); tubeP(s * 12.2, 1, [(25, .9), (25.3, 1.25), (29.5, 1.25), (30, .8)], WHITE, 20); rod((s * 12.2, 36, 1), (s * 12.2, 47, 1), 1.5, STEEL)
    # command section
    loft([octa(42.6, -7, 7, -4, 4, .3), octa(46, -11, 11, -5, 5.6, .3), octa(64, -12.4, 12.4, -5, 5.6, .3), octa(70, -9, 9, -4, 4, .3)], STEEL, 1.6)
    ell(0, 56, 4, 10.2, 11.4, 9.6, WHITE, 64); tubeP(0, 4, [(67, 5.2), (68.6, 4.6)], GREYL, 40)
    n = 60; loft([[((10.2 + a) * 1.02 * math.cos(t), 56 + (11.4 + a) * 1.02 * math.sin(t), z) for t in (2 * math.pi * i / n for i in range(n))] for a, z in ((0, 3.6), (.9, 4.2), (.9, 5.4), (-.2, 6.2))], GREYL, .6)
    arch = [math.radians(a) for a in range(12, 169, 6)]; loft([[(l, 56 - (11.4 + e) * math.cos(t), 4 + (9.6 + e) * math.sin(t)) for l, e in ((-3, -.3), (-2.3, .75), (2.3, .75), (3, -.3))] for t in arch], GREYL, .5, 40)
    for l0, l1 in ((-7.4, -3.6), (3.6, 7.4)):  # windows wrapped on the front of the dome
        g = lambda l, q: (l, 56 - 11.55 * math.sqrt(max(0, 1 - (l / 10.35) ** 2)) * math.cos(q), 4 + 9.75 * math.sqrt(max(0, 1 - (l / 10.35) ** 2)) * math.sin(q)); bm = bmesh.new(); G_ = [[bm.verts.new(V(*g(l0 + (l1 - l0) * i / 8, math.radians(q)))) for i in range(9)] for q in (38, 43, 48, 53)]
        for a, b in zip(G_, G_[1:]):
            for i in range(8): bm.faces.new((a[i], a[i + 1], b[i + 1], b[i]))
        done(bm, WIN)
    bx(0, 60.5, 13.7, 2.2, 5, 1.4, STEEL, .6); rod((0, 63, 13), (0, 63, 15), 1.1, CHR, bev=.4)
    # main gun
    tubeP(0, 2.4, [(34, 2.8), (35, 3.6), (43, 4.4), (46, 4.4)], STEEL, 36); tubeP(0, 2.4, [(13, 2.05), (36, 2.5)], WHITE, 32)
    for p in (17.5, 20.5, 23.5, 26.5, 29.5): rod((0, p, 2.4), (0, p + 1, 2.4), 2.75, GREYL, bev=.4)
    tubeP(0, 2.4, [(7.2, 2.3), (7.8, 2.8), (13, 2.8), (13.8, 2.1)], STEEL, 32); rod((0, 7, 2.4), (0, 8, 2.4), 1.6, HOLE, bev=0)
    for s in (1, -1): bx(s * 2.5, 9.2, 2.4, 1.2, 4, 2, GREYL, .5); nozzle(s * 5, .4, 67, 70, 2.2, DKG, GL)

def koapa():
    CY_ = P_("cyan", (24, 186, 204), .32); CY2 = P_("cyan2", (10, 120, 136), .4); TEAL = P_("teal", (8, 70, 80), .5); BLU = P_("blu", (28, 48, 196), .3); GRN = P_("glow_grn", (40, 240, 60), .4, 0, 1.3); WT = P_("wt", (206, 210, 216), .34); GL = P_("glow_eng", (120, 255, 170), .5, 0, 1.4)
    # spine: probe, blue collar, wedge nose
    rod((0, 1, 1), (0, 8, 1), .62, WT, bev=.3); ell(0, 1.5, 1, .8, .8, .8, CY_, 20); bx(0, 4.4, 1, 4, .9, .8, CY2, .5); tubeP(0, 1, [(5.6, 1.1), (6.4, 1.9), (8.6, 2.6)], BLU, 32)
    loft([octa(7.6, -2.2, 2.2, -.6, 2.6, .34), octa(10, -4.2, 4.2, -1.4, 4, .34), octa(13.5, -6.2, 6.2, -1.8, 5, .34), octa(16.6, -6.6, 6.6, -1.8, 5, .34)], CY_, 1.2)
    loft([octa(8.4, -.7, .7, 2, 3.6, .3), octa(12, -1.3, 1.3, 3, 5.8, .3), octa(15.4, -1.3, 1.3, 3, 6, .3)], WT, .6)
    ell(0, 11.6, 4.7, 1.5, 2.7, 1.5, P_("canopy_k", (16, 26, 70), .08, coat=1), 28)
    for s in (1, -1):
        bx(s * 3.6, 12.2, 4.75, 1.7, .3, .4, TEAL, 0)
        # arm down to the pod, dark inner bay wall, white outer rim
        loft([[(s * l, p, z) for l, _, z in octa(p, a, b, -1.7, zt, .3)] for p, a, b, zt in ((15.4, 2.4, 6.9, 5), (19, 3.4, 7.5, 4.8), (23, 4.2, 8, 4.2), (26.4, 4.8, 8.2, 3.2))], CY_, 1.)
        loft([[(s * l, p, z) for l, _, z in octa(p, a, b, -1.5, zt, .2)] for p, a, b, zt in ((15, 1.7, 4, 2.8), (20, 1.9, 4.6, 2.6), (25.6, 3.2, 5.4, 1.6))], TEAL, .6)
        for p in (17.4, 19.4, 21.4, 23.4): bx(s * 3.3, p, 2.75, 1.8, .7, .5, CY2, .3)
        blade([(2.7, 8, 1.1), (5.4, 10.8, 1.5), (7.8, 14.8, 1.7), (8.5, 18.6, 1.8), (10, 21.4, 2), (11.9, 23.6, 2.2)], -1 if False else 1, WT, WT, s, .5, 1.5, 1.4, 40, .4)
        # engine pod
        c = 8; loft([[(s * l, p, z) for l, _, z in octa(p, c - w, c + w, -zz, zz + .6, .3)] for p, w, zz in ((21.4, 2.1, 1.8), (23.6, 3.5, 3), (27, 3.95, 3.5), (36, 3.95, 3.5), (38.4, 3.3, 2.8))], WT, 1.2)
        bx(s * c, 30.4, 4.1, 2.7, 13, .5, LN, .3); rod((s * c, 24.8, 4.1), (s * c, 36, 4.1), .85, GRN, bev=.5)
        for p in (27.4, 30.4, 33.4): bx(s * c, p, 4.7, 2.9, .5, .9, GREYL, .3)
        bx(s * c, 23.2, 3.1, 3, 1.1, 1, CY_, .4)
        for p in (26, 35): bx(s * c, p, .3, 8.15, .35, 6.9, LN, 0) if p == 35 else bx(s * 11.6, p, 2.6, .7, 3, 1.6, CY_, .3)
        bx(s * 11.9, 31, .2, .5, 6, 2, GREYL, .4)
        for q in (-1.9, 1.9): nozzle(s * c + q, .3, 37.6, 40, 1.75, STEEL, GL)
    # missile hanging in the open bay
    tubeP(0, .8, [(15.6, .25), (16.6, .85), (17.6, 1.15), (24.2, 1.15), (24.8, .8)], WT, 24); tubeP(0, .8, [(18, 1.2), (19, 1.2)], P_("mred", (214, 36, 30)), 24); bx(0, 24, .8, 3.4, 1.8, .35, BLU, .2); bx(0, 24, .8, .35, 1.8, 3.4, BLU, .2); bx(0, 20.4, 2, 4.4, .8, .7, STEEL, .3)

def arkpi():
    ORG = P_("org", (238, 92, 30)); ORL = P_("orgl", (255, 152, 66), .36); ORD = P_("orgd", (150, 44, 14)); PUR = P_("pur", (84, 26, 118)); PUL = P_("purl", (64, 44, 196), .3); PNK = P_("pnk", (240, 120, 116)); GRN = P_("grn", (30, 120, 44), .3); RD = P_("red1", (206, 26, 22)); YL = P_("yel", (246, 196, 40)); GL = P_("glow_eng", (255, 176, 70), .5, 0, 1.6)
    # keel
    loft([octa(18, -4, 4, -4, 4, .3), octa(68, -4.2, 4.2, -4, 4, .3)], PUR, 1.2); loft([octa(20, -1.5, 1.5, 2, 5, .3), octa(67, -1.5, 1.5, 2, 5, .3)], PUL, .6)
    for p in (24, 29, 34, 60, 64): bx(0, p, 0, 8.7, 1, 8.5, STEEL, .5)
    # nose
    loft([octa(2.4, -.8, .8, -.8, 1, .3), octa(6, -3, 3, -2.6, 3.2, .3), octa(11, -4.4, 4.4, -4, 4.6, .3), octa(20, -5, 5, -4.6, 5, .3)], WHITE, 1.2); loft([octa(3, -.45, .45, .4, 1.5, .2), octa(11, -.9, .9, 3, 5.3, .2), octa(20.3, -.9, .9, 3, 5.7, .2)], GRN, .3)
    # beam with collars and hub
    for s in (1, -1):
        loft([[(s * l, 48 + 6 * r * math.cos(t), 5 * r * math.sin(t)) for t in (2 * math.pi * i / 40 for i in range(40))] for l, r in ((0, 1), (34, 1), (36, .9), (37.4, .6))], ORG, 0, 30)
        loft([[(s * l, 48 + 2.1 * math.cos(t), 4.2 + 1.3 * math.sin(t)) for t in (2 * math.pi * i / 24 for i in range(24))] for l in (7, 34)], ORL, .4)
        for l, w, m in ((10.5, 2, STEEL), (22, 1.4, ORD), (31.5, 2.4, STEEL)): loft([[(s * (l + d), 48 + 6.6 * math.cos(t), 5.6 * math.sin(t)) for t in (2 * math.pi * i / 40 for i in range(40))] for d in (0, w)], m, .8)
        # end hooks: clean crescent blades
        blade([(33.8, 25.6, .4), (37.2, 32.6, 2.6), (39.4, 40, 4.6), (40, 48, 6), (39.4, 56, 4.6), (37.2, 63.4, 2.6), (33.8, 70.4, .4)], 1, ORL, ORG, s, .34, .62, 0, 64, .5); ell(s * 36.4, 48, 1.4, 3, 4.4, 4.4, STEEL, 32); rod((s * 36.4, 48, 4), (s * 36.4, 48, 6.4), 1.7, CHR, bev=.6)
        for e in (1, -1): loft([[(s * l, 48 + e * q, z) for l, q in ((3.6, 5), (9, 5), (3.6, 11))] for z in (-2, 2.4)], GREYL, .8)
        # tail prongs
        loft([[(s * l, p, z) for l, _, z in octa(p, a, b, -2.4, 2.6, .28)] for p, a, b in ((70, 3.4, 7.2), (76, 4.2, 7.6), (83, 4.4, 7.4), (86, 4.8, 6.4))], ORG, .8); bx(s * 6, 79, 2.7, 1.2, 6, .5, ORL, .3)
    ell(0, 48, 1.4, 6.6, 6.6, 6, STEEL, 48); rod((0, 48, 6.6), (0, 48, 8), 3.2, GREYL, bev=1); rod((0, 48, 7.6), (0, 48, 8.4), 1.6, PUL, bev=.6)
    loft([octa(65, -4.6, 4.6, -4.4, 4.6, .3), octa(68, -7, 7, -5, 5.4, .3), octa(73, -7, 7, -5, 5.4, .3), octa(75.5, -5, 5, -4, 4.4, .3)], RD, 1.2); bx(0, 70.4, 5.5, 7, 1.4, .5, YL, .3); nozzle(0, 0, 74, 81, 3.8, YL, GL)

def grabber(s):
    """One claw: three nested blades and a red barb on a knuckle. s = 1: the left one (shot_a01)."""
    OUT, WID = (float(x) for x in os.environ.get("GRAB", "1.5,1").split(","))
    def fat(pts):  # move the outer edge OUT px outward (the original has a 1 px dark outline there); widths x WID
        P0 = np.array(pts, float); T = np.gradient(P0[:, :2], axis=0); T /= np.linalg.norm(T, axis=1)[:, None]
        return [(l + t[1] * OUT, p - t[0] * OUT, w * WID) for (l, p, w), t in zip(P0, T)]
    YL = P_("yel", (248, 202, 20), .3); BL = P_("blu", (22, 112, 236), .28); GR = P_("gr", (112, 117, 126), .32, .3); RD = P_("red1", (214, 26, 24), .3)
    blade(fat([(-1, 94.2, 8), (-14, 91.8, 8.4), (-26, 85.4, 9), (-36, 75.6, 10.4), (-43.2, 62.6, 11), (-46.4, 48, 8.4), (-44, 33, 5.6), (-37, 19.6, 4.2), (-26, 9.6, 3.4), (-13, 3.4, 2.4), (.5, 1.6, .5)]), 1, WHITE, YL, s, .34, .5, 0, 90, .5, .8)
    blade(fat([(-14, 89.6, 6), (-22, 84.6, 7.4), (-28.6, 76.6, 8.8), (-32, 66, 9.4), (-32.2, 55, 7.6), (-29, 45, 5.2), (-22, 35.6, 3.6), (-12, 29.2, 2.6), (-.5, 27, .5)]), 1, WHITE, BL, s, .32, .56, 1.6, 80, .5, .8)
    blade(fat([(-1, 93.4, 10.6), (-11, 91, 11.6), (-18.4, 85, 11), (-21.6, 76, 8.4), (-21, 66, 5.8), (-17, 58, 4), (-9, 52, 2.8), (4.6, 49.4, .5)]), 1, WHITE, GR, s, .3, .6, 3.2, 80, .5, .8)
    blade([(-12, 5.6, 3.4), (-5, 8, 3), (4, 9.6, 2.2), (10, 9.2, 1.4), (15.4, 7.4, .4)], -1, RD, RD, s, .5, .6, .6, 40, .3)
    # knuckle
    bx(s * -5, 88.6, 2.6, 8.4, 11.6, 10.4, STEEL, 1.6); rod((s * -9.6, 87.6, 1), (s * -9.6, 87.6, 10.4), 4.6, GREYL, bev=1.4); rod((s * -9.6, 87.6, 9.6), (s * -9.6, 87.6, 11.4), 2.2, CHR, bev=.7)
    for q in (-2, -4.4): bx(s * q, 88.6, 7.9, .7, 8, .4, LN, 0)
    for l, p, a in ((-30, 81.5, 0), (-21.5, 87.6, 0)): rod((s * l, p, 1.6), (s * l, p, 5.4), 1.3, CHR, bev=.5)

{"lyrwa": lyrwa, "koapa": koapa, "arkpi": arkpi, "arkpi@shot_a01": lambda: grabber(1), "arkpi@shot_a02": lambda: grabber(-1)}[CODE]()
bpy.context.view_layer.update(); root = bpy.data.objects.new("px", None); bpy.context.collection.objects.link(root); root.scale = (1 / K,) * 3
for o in list(bpy.data.objects):
    if o.type == "MESH": o.parent = root
bpy.context.view_layer.update(); dg = bpy.context.evaluated_depsgraph_get(); Z = [o.matrix_world @ v.co for o in bpy.data.objects if o.type == "MESH" for v in o.evaluated_get(dg).data.vertices]
print("MODEL px box", [round(v, 1) for v in (min(q.x for q in Z) + HALF, HALF - max(q.y for q in Z), max(q.x for q in Z) + HALF, HALF - min(q.y for q in Z))], "verts", len(Z))
bpy.ops.export_scene.gltf(filepath=str(A / f"work/models/{CODE}.glb"), export_format="GLB", export_apply=True)
