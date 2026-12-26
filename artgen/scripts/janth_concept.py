"""Janari Threshold (janth): new ship, no original sprite. Draws the layout from the
written brief, has Qwen turn it into a finished concept, and makes captain portraits.
    python scripts/janth_concept.py layout|ship|portrait [first_seed]"""
import sys, shutil
from pathlib import Path
from PIL import Image, ImageDraw
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, COMFY, WORK
D = WORK / "concepts" / "janth"
CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
RED, DRED, WHITE, GREY, BLACK, GLASS = (196, 22, 28), (140, 12, 20), (238, 240, 242), (130, 136, 142), (28, 29, 33), (38, 44, 54)

def layout():
    im = Image.new("RGB", (2048, 2048), "white"); d = ImageDraw.Draw(im)
    P = lambda pts, c: d.polygon([(x * 2, y * 2) for x, y in pts], fill=c)
    R = lambda x0, y0, x1, y1, c, r=0: d.rounded_rectangle((x0 * 2, y0 * 2, x1 * 2, y1 * 2), r * 2, fill=c)
    C = lambda x, y, r, c: d.ellipse(((x - r) * 2, (y - r) * 2, (x + r) * 2, (y + r) * 2), fill=c)
    # port arm and gun housings, reaching out from the rear quarter
    R(150, 660, 330, 742, RED, 14); R(214, 654, 236, 748, DRED)
    # long two-pronged rail gun, shorter twin gun
    R(112, 122, 128, 640, BLACK, 4); R(146, 122, 162, 640, BLACK, 4); R(108, 420, 166, 640, BLACK, 8)
    for y in (200, 290, 380): R(112, y, 162, y + 18, GREY)
    R(196, 330, 210, 640, BLACK, 4); R(222, 330, 236, 640, BLACK, 4); R(190, 500, 242, 650, BLACK, 8)
    R(92, 610, 250, 790, WHITE, 34)
    for y in (700, 722, 744): R(112, y, 160, y + 10, BLACK, 4)
    # pylon, pod, sphere
    P([(690, 440), (770, 465), (770, 545), (690, 590)], WHITE)
    P([(790, 90), (850, 90), (884, 200), (884, 700), (850, 830), (790, 830), (756, 700), (756, 200)], RED)
    P([(796, 130), (844, 130), (866, 215), (866, 345), (774, 345), (774, 215)], GLASS)
    R(802, 360, 838, 790, WHITE, 8)
    for y in (420, 520, 640, 720): R(808, y, 832, y + 26, GREY, 4)
    C(884, 470, 52, WHITE)
    # main hull
    P([(430, 112), (570, 112), (680, 250), (711, 330), (711, 880), (680, 912), (320, 912), (289, 880), (289, 330), (320, 250)], RED)
    P([(445, 128), (555, 128), (640, 246), (360, 246)], (214, 34, 38))
    P([(395, 197), (605, 197), (613, 208), (387, 208)], WHITE); P([(379, 220), (621, 220), (629, 231), (371, 231)], WHITE)
    R(480, 270, 520, 330, GREY, 6); R(488, 256, 512, 284, (30, 90, 230), 8)
    R(286, 640, 714, 706, WHITE)
    C(500, 545, 74, GREY); C(500, 545, 60, (92, 97, 104)); C(500, 545, 26, RED)
    R(340, 880, 660, 916, BLACK, 4); R(362, 898, 638, 914, (150, 240, 40), 3)
    im.resize((1024, 1024), Image.LANCZOS).save(D / "prep.png")

SHIP = ("Turn this simple flat layout drawing into a high-end 3D render of a real spaceship model, viewed from directly above, "
 "strict top-down orthographic view with the nose pointing up, isolated on a plain pure white background, soft even studio lighting, no cast shadow, no text. "
 "Keep exactly the same outline, the same asymmetric layout, and every part in the same place, size and colour. "
 "Centre: a chunky glossy saturated-red armoured main hull with a blunt faceted wedge nose crossed by two thin parallel white stripes, "
 "a round grey turbine hatch with a red centre on top, a small blue-tipped sensor near the front, a bold white armour band right across behind it, and a black stern frame with a dim lime-green engine glow at the bottom edge. "
 "Right: a slim red cockpit pod tapering at both ends, joined by a short white tapering pylon, smoked dark glass canopy on its front third, a white spine with small grey sensors, and one large glossy white sphere bulging from its outer side. "
 "Left: a thick red cylindrical arm reaching out from the rear of the hull to a rounded white gun housing with black vents, from which two black guns point straight forward: a long two-pronged rail gun and a shorter twin-barrel gun. "
 "Painted metal, bevelled armour plates, fine panel lines, subtle wear, smooth clean edges. Not a toy, no bricks, no studs, no logos.")
PORT = ("Vintage 1980s science-fiction paperback cover painting, richly detailed airbrush and oil illustration, dramatic saturated lighting, deep blacks, high contrast, portrait format. "
 "The captain of the Janari, an original two-faced alien like the god Janus: one single head with two faces, {v}. "
 "The left face is lit by a blazing orange ring-shaped portal at the left edge of the picture, the right face is lit by an electric blue ring-shaped portal at the right edge. {w} "
 "Behind is a dark ornate starship bridge with red and white armour panels. No text, no letters, no frame, no humans.")
V = [("one looking left and one looking right in opposite profiles, sharing the back of a tall ridged skull, smooth pale violet skin, long sly smiles, slanted glowing eyes",
      "It wears a high-collared crimson and white uniform, and its long six-fingered hand reaches into the orange portal while the same hand comes out of the blue portal."),
     ("fused side by side on one broad head and turned slightly outward, one smirking and one coldly calculating, slate-grey scaly skin with ivory brow ridges, four narrow glowing eyes",
      "It wears a high-collared crimson and white uniform and steeples its long clawed fingers knowingly in front of its chest.")]

def go(g, name):
    shutil.copy(run(g), D / name); print(name, flush=True)

if __name__ == "__main__":
    what = sys.argv[1]; s0 = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    if what == "layout": layout()
    if what == "ship":
        shutil.copy(D / "prep.png", COMFY / "input" / "artgen_janth.png")
        (D / "prompt.txt").write_text(SHIP + "\n")
        for s in range(s0, s0 + 4): go(graph("artgen_janth.png", SHIP, CK, s), f"s{s}.png")
    if what == "portrait":
        for i, (v, w) in enumerate(V):
            for s in range(s0, s0 + 2):
                g = graph("x", PORT.format(v=v, w=w), CK, s); del g["2"], g["6"]
                for n in "45": g[n]["inputs"].pop("image1")
                g["6"] = {"class_type": "EmptyLatentImage", "inputs": {"width": 1088, "height": 1456, "batch_size": 1}}
                g["7"]["inputs"].update(latent_image=["6", 0], steps=6)
                go(g, f"port{i}_{s}.png")
