"""Three ship studies measured from the owner's reference photos (photos not in the repo).
    blender -b -P scripts/trio_ships.py -- hadrv|hadrv_a|hadrv_b|hadrv_c   (hadrv = hadrv_c, the owner's pick; or ship1|ship2|ship3)
ship1: long-nosed red and tan fighter. ship2: white and orange twin-pod gunship. ship3: white patrol craft.
Units: l = to starboard, p = along the hull (nose small), z = up."""
import os, sys
from pathlib import Path
H = (Path(__file__).resolve().parent / "hadrv_scout.py").read_text()
exec(H[:H.index("# ---- hull: two slabs")])

def P_(n, c, rough=.3, metal=0., glow=0., coat=.5):
    m = mat(n, c, rough, metal, glow); m.node_tree.nodes["Principled BSDF"].inputs["Coat Weight"].default_value = coat; return m
def glass(n, c, a):
    m = P_("bubble_" + n, c, .06, coat=1); m.node_tree.nodes["Principled BSDF"].inputs["Alpha"].default_value = a; m.surface_render_method = "BLENDED"; return m
WHT = P_("wht", (232, 233, 232)); OFF = P_("off", (206, 208, 208)); LINEW = P_("linew", (120, 124, 130), .6, coat=0)
INK = P_("ink", (20, 20, 24), .5, coat=.1); RUB = P_("rub", (30, 31, 35), .55, coat=.15); HOLE = P_("hole", (5, 5, 7), .8, coat=0)
GRY = P_("gry", (128, 134, 142), .35, .15); CHR = P_("chr", (214, 218, 224), .15, .25); FLESH = P_("flesh", (232, 184, 142), .5, coat=0)

def loftc(R, ms, pick, bev=1.6, sharp=25):
    """loft with several materials: pick(face index round the ring, segment index) -> index into ms."""
    bm = bmesh.new(); Q = [[bm.verts.new(V(*q)) for q in r] for r in R]; n = len(R[0])
    for j, (a, b) in enumerate(zip(Q, Q[1:])):
        for i in range(n): bm.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i])).material_index = pick(i, j)
    for r in (Q[0], Q[-1][::-1]): bm.faces.new(r)
    o = done(bm, ms[0], bev, sharp)
    for m in ms[1:]: o.data.materials.append(m)
    return o
def dome(rings, m, n=28, sharp=30):
    """Half-round shell: rings of (p, half width, base z, height, centre l)."""
    return loft([[(c + w * math.cos(t), p, z + h * math.sin(t)) for t in (math.pi * i / n for i in range(n + 1))] for p, w, z, h, c in rings], m, 0, sharp)
def hoop(p, w, z, h, m, th=.7, d=.6, n=28):
    """Canopy frame: a thin arch."""
    loft([[((w + g) * math.cos(t), q, z + (h + g) * math.sin(t)) for q, g in ((p - d, -th), (p - d, th), (p + d, th), (p + d, -th))] for t in (math.pi * i / n for i in range(n + 1))], m, 0)
def streak(rings, a0, a1, d=.35):
    """Painted highlight on a canopy: a tapered strip between two angles (degrees) along the rings."""
    out = []; m = len(rings) - 1
    for j, (p, w, z, h) in enumerate(rings):
        am = (a0 + a1) / 2; ha = (a1 - a0) / 2 * (.25 if j in (0, m) else 1)
        out.append([((w + e) * math.cos(math.radians(a)), p, z + (h + e) * math.sin(math.radians(a))) for a, e in ((am - ha, d), (am, d + .1), (am + ha, d), (am, -.2))])
    loft(out, SHEEN, 0)
def tube(l, z, prof, r_in, depth, m, inner=HOLE):
    """Round body along p, open at its far (last) end."""
    p1, r1 = prof[-1]; tubeP(l, z, prof + [(p1, r_in), (p1 - depth, r_in * .8)], m, 48); rod((l, p1 - depth - 1, z), (l, p1 - depth + .6, z), r_in * .82, inner, bev=0)
def slab(a, b, w, th, up, m, bev=2., w2=None):
    """Blade from a to b (l, p, z); width along the axis square to both the blade and `up`."""
    A0, B0 = V(*a), V(*b); d = (B0 - A0).normalized(); u = Vector((up[0], -up[1], up[2])); n = (u - d * u.dot(d)).normalized(); s = d.cross(n); bm = bmesh.new(); w2 = w if w2 is None else w2
    q = [[bm.verts.new(c + s * i * ww * K / 2 + n * j * th * K / 2) for i, j in ((-1, -1), (1, -1), (1, 1), (-1, 1))] for c, ww in ((A0, w), (B0, w2))]
    bm.faces.new(q[0]); bm.faces.new(q[1][::-1])
    for i in range(4): bm.faces.new((q[0][i], q[0][(i + 1) % 4], q[1][(i + 1) % 4], q[1][i]))
    return done(bm, m, bev)
def pilot(l, p, z, hel, suit, k=1.):
    ell(l, p, z, 7 * k, 5.5 * k, 8 * k, suit, 28); ell(l, p, z + 11 * k, 6.4 * k, 6.8 * k, 6.4 * k, hel, 32); ell(l, p - 2.6 * k, z + 10.6 * k, 5 * k, 5 * k, 3.8 * k, VIS, 24)

def ship1():
    RD = P_("red1", (206, 22, 24)); TN = P_("tan", (222, 200, 146)); TL = P_("tanl", (134, 114, 74), .6, coat=0); RL = P_("redl", (112, 8, 12), .6, coat=0)
    box = lambda p, w, z0, z1: octa(p, -w, w, z0, z1, .12)
    # hull: tan nose, red middle
    loft([box(0, 2.6, -4, 1), box(4, 3.4, -5, 2), box(27, 10.5, -11, 6), box(100, 16, -15, 13)], TN); rod((0, -3, -1.5), (0, 3, -1.5), 2.3, TN)
    loft([box(99.6, 16.2, -15.2, 13.2), box(150, 18, -16, 15), box(206, 18, -16, 15)], RD)
    loft([octa(34, -4.5, 4.5, 4, 9.6, .2), octa(112, -8, 8, 10, 18.5, .2)], TN); bx(0, 31, 6.5, 6, 7, 2, TL, .5)
    loft([octa(30, -8, 8, -13, -9, .2), octa(100, -13, 13, -16.6, -12, .2)], RD)
    for s in (1, -1): bx(s * 17.3, 128, 0, 1.6, .7, 26, RL, 0); bx(s * 18.1, 176, -2, .5, 40, .6, RL, 0)
    # cockpit
    dome([(114, 3, 14, 3, 0), (132, 14, 14, 15, 0), (150, 17, 14, 19.5, 0), (192, 18, 14, 22, 0)], glass("smoke", (30, 42, 62), .66))
    prism([(-14, 136), (14, 136), (16, 190), (-16, 190)], 14.6, 15.4, INK, 0); bx(0, 186, 22, 20, 6, 20, RUB, 3); bx(0, 146, 18, 16, 8, 7, GRY, 2); pilot(0, 174, 19, WHT, GRY, .95)
    # red collar, black motor
    dome([(191, 21, 8, 30, 0), (204, 22, 8, 31, 0)], RD, sharp=30); tubeP(0, 2, [(196, 20), (198, 22), (211, 22), (213, 20)], RD, 56)
    for s in (1, -1): bx(s * 20.5, 197, 8, 5, 12, 26, RD, 3); ell(s * 19, 205, 27, 4, 4, 4, CHR, 28); rod((s * 17, 209, 25), (s * 17, 204, 25), 2.6, CHR)
    tubeP(0, 2, [(208, 19), (210, 20.4), (222, 20.4), (225, 18.4)], INK, 56)
    tube(0, 2, [(223, 17), (225, 20.5), (229, 21.5), (232, 21.5), (232.6, 19.8), (234, 19.8), (234.6, 21), (239, 21), (239.6, 19.2), (241, 19.2), (241.6, 20.4), (253, 17.4)], 14, 11, RUB)
    tubeP(0, 2, [(236, 8), (246, 5)], GRY, 24); streak([(134, 14.8, 14, 15.6), (150, 17, 14, 19.5), (170, 17.5, 14, 20.8), (188, 17.9, 14, 21.8)], 112, 128)
    # tan spine over the motor
    loft([octa(200, -8, 8, 30, 41, .15), octa(224, -9, 9, 24, 41, .15), octa(247, -9.5, 9.5, 25, 38.5, .15)], TN)
    for p in (208, 219, 230): bx(0, p, 40.8, 6, 5, 1.4, INK, .5)
    for s in (1, -1):
        for z in (28.5, 32, 35.5): bx(s * 9.3, 236, z, 1, 19, 1.1, TL, 0)
    for s in (1, -1):
        S = lambda o: [(s * l, p) for l, p in o]
        # wing, red crescent tip
        prism(S([(12, 150), (42, 152), (45, 134), (59, 131), (59, 205), (55, 206), (38, 191), (12, 197)]), -9, 2, TN, 4)
        prism(S([(14, 152), (42, 154), (46, 136), (58, 133), (58, 203), (55, 204), (39, 189), (14, 195)]), -10.2, -8, RD, 1.5)
        arc = [(58 + 19.5 * math.sin(math.pi * (.13 + .87 * i / 16)) ** .75, 121 + 86 * i / 16) for i in range(17)]
        prism(S([(57, 121)] + arc[:-1] + [(58, 207), (57, 203)]), -10, 3.4, RD, 5)
        for p, w in ((142, 14), (164, 18), (186, 11.5)): bx(s * (58.5 + w / 2), p, 3.5, w, .6, .3, RL, 0)
        bx(s * 62.5, 164, 3.5, .6, 44, .3, RL, 0); bx(s * 35, 172, 2.05, 46, .6, .3, TL, 0); bx(s * 40, 172, 2.05, .6, 38, .3, TL, 0)
        rod((s * 27, 178, 1), (s * 27, 178, 3), 3, TL, bev=0); rod((s * 27, 178, 1), (s * 27, 178, 3.4), 1.7, TN, bev=0)
        # wing gun
        bx(s * 51, 130, -3, 10, 12, 9, TN, 3)
        tubeP(s * 51, -3, [(82, 3), (84, 3.4), (87, 2.5), (90, 3), (98, 5), (101, 4.4), (104, 2.6), (107, 4), (109, 4.6), (113, 4.6), (115, 3), (118, 3.4), (121, 5.2), (126, 5.2)], TN, 32); tubeP(s * 51, -3, [(75, 2.6), (76, 3), (83, 3)], INK, 24)
        for t in range(4): q = math.pi / 4 + t * math.pi / 2; rod((s * 51 + 4.6 * math.cos(q), 108, -3 + 4.6 * math.sin(q)), (s * 51 + 4.6 * math.cos(q), 114, -3 + 4.6 * math.sin(q)), 1.5, TN)
        # belly gun
        rod((s * 7, 160, -18), (s * 7, 116, -18), 5.6, RD, bev=2); tubeP(s * 7, -19, [(88, 3.6)] + [(90 + i * 4 + d, r) for i in range(7) for d, r in ((0, 4.6), (2.8, 4.6), (3.2, 4), (3.8, 4))], TN, 32)
        tubeP(s * 7, -19, [(68, 2.6), (69, 3.2), (74, 3.2), (75, 2.4), (77, 2.4), (78, 4), (84, 4), (85, 2.8), (90, 2.8)], INK, 24)
    loft([[(l * w, p, z) for l, z in ((-1, -14), (-1, -21), (-.55, zb), (.55, zb), (1, -21), (1, -14))] for p, w, zb in ((142, 5, -22), (152, 14, -28), (166, 19, -31), (196, 19, -31), (202, 17, -27))], RD, 5)
    return [(51, 75), (-51, 75), (7, 68), (-7, 68)], [(0, 253)]

def ship2():
    OR = P_("orange", (238, 96, 12)); NAVY = P_("navy", (16, 32, 92), .2); OL = P_("orangel", (140, 50, 6), .6, coat=0)
    for s in (1, -1):
        # main pod: eight-sided lens
        R = []; ps = [114, 119, 126, 132] + [132 + 122 * i / 14 for i in range(1, 14)] + [254, 260, 266, 271]
        for p in ps:
            u = max(0, 1 - ((p - 192.5) / 78.5) ** 2); w = 10.5 + 19.5 * min(1, (p - 114) / 18, (271 - p) / 17); f = 10.4
            zt, zs, zl, zb = 16 + 23 * u ** .75, 15 + 10 * u, -11 - 3 * u, -12 - 22 * u ** .75; zs = min(zs, zt)
            R.append([(s * (50 + a), p, z) for a, z in ((0, zt), (f, zt), (w, zs), (w, 0), (w, zl), (f, zb), (-f, zb), (-w, zl), (-w, zs), (-f, zt))])
        loftc(R, [WHT, OR, NAVY], lambda i, j: 1 if i < 3 else 2 if i in (4, 5, 6) else 0, 1.6, 30)
        bx(s * 50, 114.2, 7, 22, 1.4, 17, OFF, 1); bx(s * 55.4, 113.8, 7, 10, 1.6, 15, OR, 1)
        for z in (12, 2, -8):
            for a in (24, 32): bx(s * a, 123.6 + (32 - a) * .9, z, 3, 2, 2, INK, 0)
        bx(s * 50, 264, 2, 44, 13, 26, WHT, 3); bx(s * 50, 270.8, 2, 38, 1.4, 21, NAVY, 0)
        for a in (-9.5, 0, 9.5): bx(s * 50 + a, 271.6, 2, .7, .5, 21, INK, 0)
        bx(s * 50, 271.6, 2, 38, .5, .7, INK, 0)
        for a, b in ((74, 70.5), (22, 29)): rod((s * a, 256, 2), (s * b, 281, 2), 1.3, WHT)
        # roof vents
        bx(s * 45.8, 195, 40, 9.4, 45, 6, WHT, 2); bx(s * 56, 177, 40, 10, 10, 7, OR, 2); bx(s * 56, 211, 40, 10, 9, 6, OR, 2)
        for i in range(6): bx(s * 56, 184.2 + i * 3.8, 40, 9, 2.8, 6, GRY, 1)
        # under-slung rocket drum
        bx(s * 49, 192, -38, 18, 22, 12, WHT, 2); tubeP(s * 49, -56, [(162, 13), (163.5, 14.5), (219, 14.5), (220.5, 13)], OR, 48); bx(s * 49, 192, -69, 9, 40, 5, OR, 1.5); bx(s * 49, 192, -56, 31, 18, 8, OR, 1.5)
        for a in (-5, 5):
            for b in (-5, 5): rod((s * 49 + a, 159, b - 56), (s * 49 + a, 166, b - 56), 4.2, INK, bev=1); rod((s * 49 + a, 158.8, b - 56), (s * 49 + a, 160, b - 56), 2.6, HOLE, bev=0); tube(s * 49 + a, b - 56, [(216, 4.2), (224, 4.2)], 2.8, 3, GRY)
        # link to the outer gun
        bx(s * 84, 172, -3, 12, 34, 10, WHT, 2)
        for p in (147, 153, 159, 166): rod((s * 78, p, 1), (s * 93, p, -1), 2.6, WHT)
        for p0, p1, r in ((219, 227, 2.6), (228, 242, 1.9)): rod((s * 82.5, p0, 2), (s * 82.5, p1, 2), r, WHT)
        L, Z = s * 105, -12
        def gun():
            X = lambda a: L + s * a
            R = [[(X(a), p, Z + b) for a, _, b in octa(0, -wi, wo, b0, b1, .26)] for p, wi, wo, b0, b1 in ((29, 13, 13, -10, 9), (70, 15.5, 15, -13, 11), (120, 18.5, 18, -16, 13), (160, 20, 20, -17, 14), (190, 20, 20, -17, 14), (222, 13, 13, -11, 11))]
            loftc(R, [WHT, OR], lambda i, j: int(i in (2, 3)), 1.6)
            bx(X(12), 32, Z - 1, 8, 11, 17, OR, 2); bx(X(-10), 32, Z + 3, 11, 9, 12, WHT, 2); bx(X(0), 223, Z, 14, 6, 9, OFF, 2)
            for a in (-3, 5.4):
                for b in (-4, 4.2): rod((X(a), 9, Z + b), (X(a), 31, Z + b), 4.1, INK, bev=1.2); rod((X(a), 8.8, Z + b), (X(a), 10, Z + b), 2.4, HOLE, bev=0)
            for i in range(4):
                for d in (0, 4.6): p = 88.5 + i * 9.6 + d; bx(X(-.5), p, Z + 11 + (p - 70) * .04, 16, 1.7, 1, INK, 0); bx(X(-.5), p, Z - 13 - (p - 70) * .06, 16, 1.7, 1, INK, 0)
            for p in (60, 68, 77, 126, 134): bx(X(10), p, Z + 10.4 + (p - 70) * .04, 1.6, 3.6, 1, INK, 0); bx(X(-11), p, Z + 10.2 + (p - 70) * .04, 1.6, 3.6, 1, INK, 0)
            bx(X(0), 143, Z + 13.75, 21, .7, .6, LINEW, 0); bx(X(0), 181, Z + 14.1, 21, .7, .4, LINEW, 0)
            # tall fin and side fin
            bx(X(0), 196, Z + 15, 12, 24, 8, WHT, 3); slab((X(0), 197, Z + 15), (X(0), 219, Z + 82), 19, 6, (1, 0, 0), WHT, 2); slab((X(0), 219, Z + 82), (X(0), 220.6, Z + 87), 19, 6.2, (1, 0, 0), OR, 2)
            prism([(X(18), 144), (X(18), 182), (X(51), 173), (X(51), 153)], Z - 7, Z - 1, OR, 2.5); prism([(X(51), 153), (X(51), 173), (X(55), 173), (X(55), 153)], Z - 7.2, Z - .8, WHT, 2)
            bx(X(20.5), 164, Z + 2, 7, 25, 9, OR, 2)
            for p in (159.4, 168.6): ell(X(23.5), p, Z + 5, 4, 4, 4, CHR, 28)
            for p in (197, 206, 215): rod((X(0), p, Z - 13), (X(0), p, Z - 18), 4, GRY, bev=1); rod((X(0), p, Z - 17), (X(0), p, Z - 18.2), 2.5, HOLE, bev=0)
        turn(None, gun, -24 * s, L, Z)
    # middle: cabin, canopy, dish, chin gun
    loft([octa(158, -13, 13, -14, 14, .12), octa(172, -21, 21, -15, 15, .1), octa(236, -21, 21, -15, 15, .1)], WHT); loft([octa(170, -20, 20, -20, -13, .2), octa(228, -19, 19, -20, -13, .2)], NAVY); loft([octa(172, -10, 10, -32, -18, .3), octa(222, -10, 10, -32, -18, .3)], NAVY)
    bx(0, 163, 1, 20, 14, 29.4, OR, 2); bx(0, 164, 17, 16, 12, 5, OR, 2)
    dome([(166, 5, 14, 6, 0), (180, 11, 14, 15, 0), (200, 17.5, 14, 23, 0), (233, 20, 14, 27, 0)], glass("smoke", (44, 40, 34), .6)); streak([(182, 11.6, 14, 15.8), (200, 17.5, 14, 23), (216, 18.7, 14, 25), (229, 19.7, 14, 26.5)], 112, 126); dome([(169, 3.6, 18, 4, 0), (182, 5, 18, 14, 0), (207, 5.4, 18, 23, 0)], INK)
    prism([(-10, 180), (10, 180), (18, 200), (18, 231), (-18, 231), (-18, 200)], 14.6, 15.4, INK, 0); bx(0, 226, 24, 22, 8, 20, RUB, 3); pilot(0, 216, 20, FLESH, WHT)
    tubeP(0, 19, [(232.5, 20), (234, 21.5), (237, 21.5), (240, 18), (242, 11), (242.6, 4), (244.5, 3.6)], WHT, 64); rod((-9, 238, -7), (9, 238, -7), 3, OR)
    bx(0, 174, -36, 19, 52, 9, OFF, 2); bx(0, 140, -36, 18, 10, 10, OFF, 2)
    for a in (-4.3, 4.3):
        rod((a, 135, -36), (a, 113, -36), 4.2, WHT, bev=2)
        for p in (118, 124, 130): rod((a, p, -36), (a, p + 1, -36), 4.35, LINEW, bev=0)
        rod((a, 114, -36), (a, 84, -36), 2, WHT, bev=0); rod((a, 90, -36), (a, 80, -36), 2.9, WHT); rod((a, 81, -36), (a, 70, -36), 2, INK, bev=0)
    return [(108, 9), (-108, 9), (4.3, 70), (-4.3, 70)], [(50, 224), (-50, 224)]

def ship3():
    HEL = P_("helmet", (214, 26, 24)); RIM = P_("rim", (196, 208, 220), .4)
    # wide rim hull with a wedge front, lower lobe, upper barrel
    ol = [(8, 0), (16, 7), (21, 20), (23.5, 40), (24, 70), (22, 100), (16, 118)]; full = lambda k: [(l * k, 60 + (p - 60) * k) for l, p in ol] + [(-l * k, 60 + (p - 60) * k) for l, p in ol[::-1]]
    prism(full(1), -8, 6, WHT, 4); prism([(-7.5, -2), (7.5, -2), (7.5, 12), (-7.5, 12)], -9, 6.8, WHT, 3)
    tubeP(0, -12, [(9, 4), (10, 6), (13, 8), (26, 13.5), (46, 18), (70, 20), (98, 20), (112, 16), (118, 11)], HEL, 64); tubeP(0, -12, [(69.6, 20.05), (70.3, 20.05)], LINEW, 64)
    for s in (1, -1):
        for i in range(3): p = 25 + i * 4.4; r = 13.2 + i * 1.; q = math.radians(-52); rod((s * (r * math.cos(q) - 2), p, -12 + r * math.sin(q) - 2), (s * (r * math.cos(q) + 3), p, -12 + r * math.sin(q) + 1.6), 1.1, INK, bev=0)
    TOP = [(73, 20.4), (100, 20.4), (112, 18.4), (126, 13.8), (136, 9.4), (140, 7), (141, 4)]
    tubeP(0, 4, [(70.5, 19.4)] + TOP, WHT, 72, 20); tubeP(0, 4, [(71.8, 20.5), (72.6, 20.5)], LINEW, 72)
    dome([(8, 5, 5, 3, 0), (18, 12, 5, 9, 0), (34, 17.4, 5, 15.5, 0), (50, 19.6, 5, 18.6, 0), (72, 20.2, 5, 19.4, 0)], glass("amber", (84, 30, 14), .62))
    for p, w, h in ((34, 17.5, 15.6), (50, 19.7, 18.7)): hoop(p, w, 5, h, INK)
    streak([(20, 12.7, 5, 9.8), (34, 17.4, 5, 15.5), (50, 19.6, 5, 18.6), (68, 20.1, 5, 19.2)], 112, 126)
    prism([(-10, 16), (10, 16), (18, 40), (18, 70), (-18, 70), (-18, 40)], 6, 7, INK, 0); bx(0, 66, 12, 20, 6, 18, RUB, 3); bx(0, 34, 9, 16, 8, 6, GRY, 2); pilot(0, 55, 8, HEL, HEL, 1)
    # decals wrapped on the barrel
    rad = lambda p: next((a[1] + (b[1] - a[1]) * (p - a[0]) / (b[0] - a[0]) for a, b in zip(TOP, TOP[1:]) if a[0] <= p <= b[0]), 4)
    def decal(pts, h, m):  # polygon fan of (l, p) pressed onto the barrel top
        c = (sum(q[0] for q in pts) / len(pts), sum(q[1] for q in pts) / len(pts)); bm = bmesh.new(); N = 5; g = lambda l, p: bm.verts.new(V(l, p, 4 + math.sqrt(max(0, (rad(p) + h) ** 2 - l * l)))); n = len(pts)
        rows = [[g(c[0] + (x - c[0]) * k / N, c[1] + (y - c[1]) * k / N) for x, y in pts] for k in range(1, N + 1)]; o = g(*c)
        for i in range(n):
            bm.faces.new((o, rows[0][i], rows[0][(i + 1) % n]))
            for a, b in zip(rows, rows[1:]): bm.faces.new((a[i], b[i], b[(i + 1) % n], a[(i + 1) % n]))
        done(bm, m)
    # 宙 (chu, mid-air), first character of 宙返り, somersault
    cu = bpy.data.curves.new("kanji", "FONT"); cu.font = bpy.data.fonts.load("/usr/share/fonts/opentype/noto/NotoSansCJK-Black.ttc"); cu.body = "宙"; cu.size = 25; cu.resolution_u = 8
    ob = bpy.data.objects.new("kanji", cu); bpy.context.collection.objects.link(ob); bpy.context.view_layer.update(); me = bpy.data.meshes.new_from_object(ob.evaluated_get(bpy.context.evaluated_depsgraph_get())); bpy.data.objects.remove(ob)
    bm = bmesh.new(); bm.from_mesh(me); xs = [v.co.x for v in bm.verts]; ys = [v.co.y for v in bm.verts]; mx, my = (min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2; g = 25 / (max(ys) - min(ys))
    for v in bm.verts: v.co = ((v.co.x - mx) * g, (v.co.y - my) * g, 0)
    mx = my = 0
    for ax_, no in ((0, (1, 0, 0)), (1, (0, 1, 0))):
        for q in range(-15, 16): bmesh.ops.bisect_plane(bm, geom=bm.verts[:] + bm.edges[:] + bm.faces[:], plane_co=(mx + q, my + q, 0), plane_no=no)
    for v in bm.verts: l, q = v.co.x - mx, 104 - (v.co.y - my); v.co = V(l, q, 4 + math.sqrt(max(0, (rad(q) + .35) ** 2 - l * l)))
    done(bm, HEL)
    ln = lambda x0, x1, y0, y1: decal([(x0, y0), ((x0 + x1) / 2, y0), (x1, y0), (x1, (y0 + y1) / 2), (x1, y1), ((x0 + x1) / 2, y1), (x0, y1), (x0, (y0 + y1) / 2)], .15, LINEW)
    ln(-9, 9, 78, 78.6); ln(-9, 9, 88, 88.6); ln(-9, -8.4, 78, 88.6); ln(8.4, 9, 78, 88.6); ln(-3, 3, 85, 86.2)
    for a in (-6, 6): ln(a - 1.4, a + 1.4, 79, 80.2)
    # radiators between the pods
    bx(0, 124, -4, 44, 22, 14, GRY, 2)
    for i in range(6): bx(0, 115.6 + i * 3.6, -4, 45, 1.4, 15, RUB, 0)
    Z = -4
    for s in (1, -1):
        R = []
        for i in range(17):
            u = i / 16; p = 72 + 66 * u; l1 = 37 + 25 * math.sin(math.pi * min(1, .06 + .62 * u)) ** .8; h = 14.5 + 6.5 * math.sin(math.pi * min(.5, .08 + .7 * u))
            n = 14; hh = h * .42; ring = [(s * 23, p, Z - h), (s * 23, p, Z + h), (s * 36, p, Z + h)]
            ring += [(s * (36 + (l1 - 36) * math.sin(math.pi / 2 * k / 6)), p, Z + hh + (h - hh) * math.cos(math.pi / 2 * k / 6)) for k in range(1, 7)]
            ring += [(s * (36 + (l1 - 36) * math.cos(math.pi / 2 * k / 6)), p, Z - hh - (h - hh) * math.sin(math.pi / 2 * k / 6)) for k in range(7)]; R.append(ring)
        loft(R, WHT, 2, 40)
        for e in (1, -1):  # deck plates with dark slots
            loft([[(s * l, p, Z + e * (h + d)) for l, d in ((24, -1), (24, 1.6), (38, 1.6), (38, -1))] for p, h in ((77, 17), (90, 19.8), (105, 21), (133, 21))], OFF if e > 0 else HEL, 1.5)
            for p in (86, 95, 104, 113): bx(s * 38.6, p, Z + e * (20.2 if p < 90 else 21.2), 1.8, 4.4, 1.4, INK, 0)
        # nozzle
        c = s * 41; tubeP(c, Z, [(134, 20), (136, 22), (141, 22), (142, 20)], GRY, 64)
        for i in range(10): q = 2 * math.pi * (i + .5) / 10; bx(c + 21.6 * math.cos(q), 139.6, Z + 21.6 * math.sin(q), 2.6, 3.4, 2.6, INK, 0)
        tube(c, Z, [(140, 20.4), (142, 20.6), (168, 13), (170, 12.6)], 11, 16, WHT, GRY)
        # twin guns
        bx(s * 31, 74, Z, 12, 8, 22, OFF, 2)
        for z in (Z + 5.5, Z - 5.5): tubeP(s * 31, z, [(42, 2.6), (43, 3.3), (46, 3.3), (47, 2.2), (54, 2.6), (55, 3.6), (58, 3.6), (59, 4.4), (64, 4.4), (65, 3.2), (72, 3.2)], GRY, 28); rod((s * 31, 41.7, z), (s * 31, 43, z), 1.9, HOLE, bev=0)
        # splayed fins with thrusters behind
        for e in (1, -1):
            a = Vector((s * 40, 130, Z + e * 22)); d = Vector((s * .56, .52, e * .64)).normalized(); b = a + d * 6; t = a + d * 44; f = (0, -1, 0)
            rod(a - d * 4, a + d * 9, 2.6, GRY); slab(b, t, 11, 3.4, f, WHT, 2); n = Vector((0, 1, 0)); n = (n - d * n.dot(d)).normalized()
            for k in range(4): q = b + d * (5.5 + k * 9.2); rod(q + n * 1, q + n * 5.5, 3.6, GRY, bev=1.2); rod(q + n * 5, q + n * 5.7, 2.2, HOLE, bev=0)
    return [(31, 42), (-31, 42)], [(41, 170), (-41, 170)]

GUNS, JETS = {"hadrv_a": ship1, "hadrv_b": ship2, "hadrv_c": ship3, "hadrv": ship3}.get(CODE, globals().get(CODE))()
(A / f"work/inputs/{CODE}").mkdir(parents=True, exist_ok=True)
T = SRC[SRC.index("dg = bpy.context"):]; exec(T[:T.index("lo = [min")])
ax = lambda i: (min(q[i] for q in P), max(q[i] for q in P)); (x0, x1), (y0, y1), (z0, z1) = ax(0), ax(1), ax(2); c = Vector(((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2))
R = max(math.dist(q, c) if CODE in ("hadrv", "hadrv_c", "ship3") else math.dist(q[:2], c[:2]) for q in P); C = 72; k = (C / 2 - .7) / R; B = [C / 2 + (x0 - c.x) * k, C / 2 - (y1 - c.y) * k, C / 2 + (x1 - c.x) * k, C / 2 - (y0 - c.y) * k]
(A / f"work/inputs/{CODE}/info.json").write_text(json.dumps({"code": CODE, "name": CODE, "scale": 2, "orig_w": C, "orig_h": C, "hd_w": 2 * C, "hd_h": 2 * C, "single_sprite": False, "orig_bbox": B}, indent=2))
bpy.ops.export_scene.gltf(filepath=str(A / f"work/models/{CODE}.glb"), export_format="GLB")
at = lambda l, p: [round((v - q) * k * e, 2) for v, q, e in zip(V(l, p, 0)[:2], c, (1, -1))]
print("MODEL size px", round(B[2] - B[0], 1), round(B[3] - B[1], 1), "verts", len(P), "MUZZLES", [at(*g) for g in GUNS], "NOZZLES", [at(*g) for g in JETS])
