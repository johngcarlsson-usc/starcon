"""Cyborg / near-anime captain portraits for bustr (Ogeretsu)."""
import sys, shutil
from pathlib import Path
from PIL import Image
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, WORK
D = WORK / "concepts" / "bustr"; CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
P = ("Richly painted anime character key art, late 1980s cyberpunk OVA poster and video game box art, detailed airbrush painting with fine ink lines, metallic reflections, strong rim light, dramatic saturated lighting, deep blacks, high contrast, portrait format, chest-up close portrait. "
 "{v} He has a huge cocky mischievous grin. He wears a rounded royal blue armoured helmet with panel lines, vents, cyan side pods with small antennae, and one small square red gem on the brow. "
 "His body is entirely robotic: hard angular royal blue and cyan armour plates over a dark mechanical skeleton, exposed hydraulic pistons, bundled cables, bolts, scratched paint, bulky mechanical shoulder joints, a round glowing cyan reactor in the chest. No muscles, no cloth. "
 "One whole arm is an enormous round mechanical cannon gauntlet of blue and grey metal with pistons and a glowing round amber barrel, raised proudly toward the viewer. "
 "In the dark behind, eight soft round glowing lights hang in a wide arc over the character, each a different colour from left to right: steel grey, sky blue, sea green, crimson, orange, violet, flame yellow, leaf green. "
 "Dark starship workshop with cables in the background. Original character. No text, no letters, no logo, no frame.")
V = {"half2": "An adult male cyborg captain in his forties, half man half machine: one half of his face is weathered human skin with a sharp anime eye, a thick black eyebrow and stubble, the other half is exposed blue-grey metal plating, gears and wires with a glowing cyan mechanical lens eye and bare metal teeth, and his neck is all cables and pistons.",
     "sleek2": "An adult male cyborg captain in his forties with a lean angular anime face, segmented pale synthetic skin with visible panel seams, two glowing cyan mechanical eyes with ring-shaped irises, a heavy segmented metal jaw, a scar, thick black eyebrows, and a throat of cables and pistons."}
if __name__ == "__main__":
    W = Image.new("RGB", (4 * 480, 2 * 640))
    for i, (k, s) in enumerate([(k, s) for k in V for s in (1, 2, 3, 4)]):
        g = graph("x", P.format(v=V[k]), CK, s); del g["2"], g["6"]
        for n in "45": g[n]["inputs"].pop("image1")
        g["6"] = {"class_type": "EmptyLatentImage", "inputs": {"width": 1088, "height": 1456, "batch_size": 1}}
        g["7"]["inputs"].update(latent_image=["6", 0], steps=6)
        f = D / f"cyb_{k}_{s}.png"; shutil.copy(run(g), f)
        W.paste(Image.open(f).convert("RGB").resize((480, 640), 3), (i % 4 * 480, i // 4 * 640))
    W.save(D / "cyb2_sheet.png")
