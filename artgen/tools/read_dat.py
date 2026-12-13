"""Minimal Allegro 4 .dat reader: dumps BMP/RLE objects as PNG (magenta = transparent).
   python read_dat.py file.dat outdir"""
import os, struct, sys
from PIL import Image

def lzss(src):
    N, F, TH = 4096, 18, 2
    buf = bytearray(N); r = N - F; out = bytearray(); i = 0; flags = 0
    while i < len(src):
        flags >>= 1
        if not flags & 0x100:
            flags = src[i] | 0xFF00; i += 1
            if i >= len(src): break
        if flags & 1:
            c = src[i]; i += 1; out.append(c); buf[r] = c; r = (r + 1) & (N - 1)
        else:
            if i + 1 >= len(src): break
            a, b = src[i], src[i + 1]; i += 2
            a |= (b & 0xF0) << 4; b = (b & 0x0F) + TH
            for k in range(b + 1):
                c = buf[(a + k) & (N - 1)]; out.append(c); buf[r] = c; r = (r + 1) & (N - 1)
    return bytes(out)

def unpack(raw):
    if raw[:4] == b"slh!": return lzss(raw[4:])
    if raw[:4] == b"slh.": return raw[4:]
    raise SystemExit("unknown magic %r" % raw[:4])

def pixels(bits, w, h, d, o):
    im = Image.new("RGBA", (w, h))
    px = im.load()
    for y in range(h):
        for x in range(w):
            if bits in (15, 16):
                v = struct.unpack_from(">H", d, o)[0]; o += 2
                if bits == 16: r, g, b = (v >> 11) << 3, ((v >> 5) & 63) << 2, (v & 31) << 3
                else: r, g, b = ((v >> 10) & 31) << 3, ((v >> 5) & 31) << 3, (v & 31) << 3
                a = 0 if (bits == 16 and v == 0xF81F) or (bits == 15 and v == 0x7C1F) else 255
            elif bits == 24:
                r, g, b = d[o], d[o + 1], d[o + 2]; o += 3; a = 0 if (r, g, b) == (255, 0, 255) else 255
            elif bits in (32, -32):
                r, g, b, a2 = d[o], d[o + 1], d[o + 2], d[o + 3]; o += 4
                a = a2 if bits == -32 else (0 if (r, g, b) == (255, 0, 255) else 255)
            else:
                v = d[o]; o += 1; r = g = b = v; a = 0 if v == 0 else 255
            px[x, y] = (r, g, b, a)
    return im

def rle(bits, w, h, d):
    """Allegro RLE sprite: per line, counts (>0 pixels follow, <0 skip), line
    end = mask colour. 24/32-bit: little-endian 32-bit words."""
    size = struct.unpack_from(">I", d, 6)[0]; o = 10
    if bits == 24:
        # file: counts as little-endian 32-bit, pixels as 3 bytes
        im = Image.new("RGBA", (w, h)); px = im.load()
        for y in range(h):
            x = 0
            while o + 4 <= len(d):
                c = struct.unpack_from("<i", d, o)[0]; o += 4
                if c == 0xFF00FF: break
                if c > 0:
                    for _ in range(c):
                        if x < w: px[x, y] = (d[o], d[o + 1], d[o + 2], 255)
                        o += 3; x += 1
                else:
                    x -= c
        return im
    if bits in (32, -32):
        words = struct.unpack_from("<%di" % (size // 4), d, o); eol = 0xFF00FF
        conv = lambda v: ((v >> 16) & 255, (v >> 8) & 255, v & 255, 255)
    elif bits in (15, 16):
        words = struct.unpack_from("<%dh" % (size // 2), d, o); eol = 0xF81F - 65536 if bits == 16 else 0x7C1F
        conv = lambda v: (((v & 0xFFFF) >> 11) << 3, (((v & 0xFFFF) >> 5) & 63) << 2, (v & 31) << 3, 255)
    else:
        words = struct.unpack_from("%db" % size, d, o); eol = 0
        conv = lambda v: (v & 255,) * 3 + (255,)
    im = Image.new("RGBA", (w, h)); px = im.load(); i = 0
    for y in range(h):
        x = 0
        while i < len(words):
            c = words[i]; i += 1
            if c == eol: break
            if c > 0:
                for _ in range(c):
                    if x < w: px[x, y] = conv(words[i])
                    i += 1; x += 1
            else:
                x -= c
    return im

def objects(d, o, prefix, outdir):
    n = struct.unpack_from(">I", d, o)[0]; o += 4
    for _ in range(n):
        props = {}
        while d[o:o + 4] == b"prop":
            t = d[o + 4:o + 8].decode("latin1"); sz = struct.unpack_from(">I", d, o + 8)[0]
            props[t] = d[o + 12:o + 12 + sz].decode("latin1", "replace"); o += 12 + sz
        typ = d[o:o + 4].decode("latin1"); csz, usz = struct.unpack_from(">II", d, o + 4); o += 12
        body = d[o:o + csz]; o += csz
        name = props.get("NAME", "obj")
        if typ == "FILE":
            objects(body, 0, prefix + name + "/", outdir)
        elif typ in ("BMP ", "RLE "):
            bits, w, h = struct.unpack_from(">hHH", body, 0)
            try:
                im = rle(bits, w, h, body) if typ == "RLE " else pixels(bits, w, h, body, 6)
                p = os.path.join(outdir, (prefix + name).replace("/", "__") + ".png")
                im.save(p); print("BMP", prefix + name, bits, w, h)
            except Exception as e:
                print("fail", name, e)
        else:
            print(typ, prefix + name, csz)
    return o

raw = open(sys.argv[1], "rb").read()
d = unpack(raw)
assert d[:4] == b"ALL.", d[:8]
os.makedirs(sys.argv[2], exist_ok=True)
objects(d, 4, "", sys.argv[2])
