"""Captain portraits for bustr (Ogeretsu).  python scripts/bustr_portrait.py"""
import sys, shutil
from pathlib import Path
from PIL import Image
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, WORK
D = WORK / "concepts" / "bustr"; CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
P = ("Late 1980s video game box art painting, richly detailed airbrush and oil illustration, dramatic saturated lighting, deep blacks, high contrast, portrait format, waist-up. "
 "{v} The character has a huge cocky mischievous grin and wears a rounded royal blue aviator flight helmet with padded cyan ear cups and one small square red gem on the brow, brass-rimmed goggles pushed up on the helmet, "
 "and a worn blue and cyan flight jacket with tool straps. On one arm is an enormous round mechanical gauntlet of blue and grey metal with pistons and a glowing round barrel, raised proudly toward the viewer. "
 "In the dark behind, eight soft round glowing lights hang in a wide arc over the character, each a different colour from left to right: steel grey, sky blue, sea green, crimson, orange, violet, flame yellow, leaf green. "
 "Dim starship workshop with tools and cables in the background. Original character. No text, no letters, no logo, no frame.")
V = {"human": "A wiry grown man, a pilot-engineer in his forties with a crooked nose, bushy black eyebrows, a stubbly chin, a gold tooth and oil smudges on his cheeks.",
     "alien": "A wiry adult alien goblin-like pilot-engineer with teal-grey skin, long pointed ears poking out under the helmet, sharp yellow eyes, a wide mouth full of small crooked teeth and oil smudges on the cheeks."}
if __name__ == "__main__":
    W = Image.new("RGB", (6 * 400, 534))
    for i, (k, s) in enumerate([(k, s) for k in V for s in (1, 2, 3)]):
        g = graph("x", P.format(v=V[k]), CK, s); del g["2"], g["6"]
        for n in "45": g[n]["inputs"].pop("image1")
        g["6"] = {"class_type": "EmptyLatentImage", "inputs": {"width": 1088, "height": 1456, "batch_size": 1}}
        g["7"]["inputs"].update(latent_image=["6", 0], steps=6)
        f = D / f"port_{k}_{s}.png"; shutil.copy(run(g), f)
        W.paste(Image.open(f).convert("RGB").resize((400, 534), 3), (i * 400, 0))
    W.save(D / "port_sheet.png")
