"""Captain Mai as a drawn alien acrobat, features and hair after a reference photo given by the owner (photo not in the repo).
    python scripts/hadrv_portrait_ref.py <photo>"""
import sys, shutil
from pathlib import Path
from PIL import Image
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, WORK, COMFY
D = WORK / "concepts" / "hadrv"; CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
P = ("Create a hand-drawn anime character portrait inspired by the woman in the photo: keep her facial features, face shape, eyes, warm smile and her layered hairstyle with the tied tuft on top, but turn her into a fictional humanoid alien in 1990s Japanese sci-fi OVA poster style, "
 "clearly a painted illustration with fine ink lines and airbrush shading, not a photo. {v} Her hair is glowing neon: bright golden blonde on the crown, vivid neon red-pink at the sides and tips. "
 "She is an adult champion acrobat and stunt pilot. She wears a zipped-up, loose, cream-white stunt pilot jacket with a high collar, silver glitter shoulder panels and neon red-pink piping, fully covering her. "
 "Head and shoulders only, face large and exactly in the centre, dark empty margins on every side. Behind her, out of focus, curved reflections of a smoky glass bubble cockpit, stage lights and stars. Deep blacks, strong rim light, high contrast. No text, no letters, no logo, no frame.")
V = {"lilac": "Her skin is pale lilac with a pearly sheen, with long pointed ears, luminous amber eyes and a row of small glowing pink dots under each eye.",
     "aqua": "Her skin is pale aqua blue, with two slim curved antennae ending in glowing pink beads, finned ears and bright magenta eyes.",
     "kabuki": "Her skin is porcelain white with pale blue shading, with elegant red markings sweeping from the corners of her eyes, two small smooth ivory horns and glowing cyan eyes."}
if __name__ == "__main__":
    im = Image.open(sys.argv[1]).convert("RGB"); im.crop((60, 0, 250, 254)).resize((1088, 1456), 3).save(COMFY / "input" / "mai_ref.png")
    W = Image.new("RGB", (3 * 480, 3 * 640))
    for i, (k, s) in enumerate([(k, s) for k in V for s in (1, 2, 3)]):
        g = graph("mai_ref.png", P.format(v=V[k]), CK, s)
        g["6"] = {"class_type": "EmptyLatentImage", "inputs": {"width": 1088, "height": 1456, "batch_size": 1}}
        g["7"]["inputs"].update(latent_image=["6", 0], steps=6)
        f = D / f"mai3_{k}_{s}.png"; shutil.copy(run(g), f)
        W.paste(Image.open(f).convert("RGB").resize((480, 640), 3), (i % 3 * 480, i // 3 * 640))
    W.save(D / "mai3_sheet.png")
