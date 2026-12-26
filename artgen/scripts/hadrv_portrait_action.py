"""Captain Mai in action on gymnastics rings, from the chosen calm portrait (work/concepts/hadrv/mai3_lilac_3.png)."""
import sys, shutil
from pathlib import Path
from PIL import Image
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, WORK, COMFY
D = WORK / "concepts" / "hadrv"; CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
P = ("Redraw the same alien woman from the image in an intense action scene: same face, pale lilac skin, long pointed ears, amber eyes, glowing pink dots under the eyes, same neon blonde and red-pink hair with a tied tuft, same art style. "
 "{v} Her expression is fierce and exhilarated: brows drawn down, eyes blazing at the viewer, mouth open in a battle shout with clenched determination. Her hair whips hard in the wind. "
 "She wears a cream-white long-sleeved stunt jumpsuit with a high zipped collar, silver glitter shoulder panels and neon red-pink piping, fully covering her, and cream gloves. "
 "Dynamic late 1980s anime key art, dramatic foreshortening, strong rim light, neon red-pink motion trails and speed lines radiating outward, sparks, dark starfield and stage lights blurred by motion. "
 "Her face is large and near the centre of the picture, both hands and both rings are fully inside the frame. Correct anatomy, two arms, five fingers on each hand. No text, no letters, no logo, no frame.")
V = {"swing": "She swings straight toward the viewer from two wooden gymnastics rings on straps, both arms raised and bent, gripping one ring in each hand beside and above her head, body arched and legs trailing behind her into the distance.",
     "cross": "She holds a powerful iron cross on two gymnastics rings, arms stretched out to both sides gripping the rings, torso leaning forward toward the viewer as she whirls around.",
     "kick": "She flies toward the viewer in a spinning release from gymnastics rings, one hand still gripping a ring above her head, the other arm thrown forward with a clenched fist, body twisted diagonally, one knee drawn up."}
if __name__ == "__main__":
    shutil.copy(D / "mai3_lilac_3.png", COMFY / "input" / "mai_pick.png")
    W = Image.new("RGB", (4 * 480, 3 * 640))
    for i, (k, s) in enumerate([(k, s) for k in V for s in (1, 2, 3, 4)]):
        g = graph("mai_pick.png", P.format(v=V[k]), CK, s)
        g["6"] = {"class_type": "EmptyLatentImage", "inputs": {"width": 1088, "height": 1456, "batch_size": 1}}
        g["7"]["inputs"].update(latent_image=["6", 0], steps=6)
        f = D / f"act_{k}_{s}.png"; shutil.copy(run(g), f)
        W.paste(Image.open(f).convert("RGB").resize((480, 640), 3), (i % 4 * 480, i // 4 * 640))
    W.save(D / "act_sheet.png")
