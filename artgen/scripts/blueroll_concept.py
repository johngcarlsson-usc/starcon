"""Concepts for an original helmet-shaped arm-cannon ship with two paint areas (no code yet)."""
import sys, shutil
from pathlib import Path
from PIL import Image
sys.path.insert(0, str(Path(__file__).parent))
from concept import graph, run, WORK
D = WORK / "concepts" / "blueroll"; CK = "Qwen-Rapid-AIO-NSFW-v23.safetensors"
P = ("High-end 3D render of an original toy-like spaceship, a vehicle and not a character, seen from directly above in a strict top-down orthographic view, nose pointing straight up, "
 "left-right symmetrical apart from its gun, whole ship inside the frame, isolated on a plain pure white background, soft even studio lighting, no cast shadow. "
 "Rounded, chunky, simple bold shapes with clean smooth panels, inspired by 8-bit era Japanese robot video game box art. {v} "
 "Exactly two paint colours in large separate areas with crisp borders: dark cobalt blue as the main colour and light cyan as the second colour. Everything else is neutral: grey gunmetal, dark glass, white lights. "
 "Compact stocky outline that reads clearly at tiny size. No face, no eyes, no head, no arms or legs, no humanoid robot, no logo, no text.")
V = {
 "A_center": "The front is a big smooth dome shaped like a helmet with a raised centre ridge and a small square red gem on its brow, a round disc thruster on each side of the dome like ear discs. One huge round cannon barrel sticks forward from the middle of the nose. Two fat boot-shaped engine pods with round nozzles at the back.",
 "B_side": "The hull is a big smooth helmet-like dome with a raised centre ridge and a small square red gem on its brow, round disc thrusters on both sides. One oversized round arm-cannon barrel, fat and tapered like a jar, is mounted along the right side pointing forward, balanced on the left by a short stubby rounded wing pod. Two fat boot-shaped engine pods at the back.",
 "C_wide": "A wide low ship: a central helmet-like dome cockpit with a raised centre ridge and a small square red gem on its brow, large round disc intakes on both sides joined by short thick rounded shoulders, one large round cannon barrel under the nose pointing forward, and two very big bulbous boot-shaped engine pods spread apart at the back.",
 "D_sleek": "A teardrop fighter: a long smooth helmet-like dome with a raised fin ridge running from nose to tail and a small square red gem on its brow, round disc thrusters on both sides, a big round cannon barrel forming the whole nose with a glowing white muzzle, and two flared bell-bottom boot-shaped engine pods hugging the tail.",
}
if __name__ == "__main__":
    W = Image.new("RGB", (4 * 520, 3 * 520), "white")
    for i, (k, v) in enumerate(V.items()):
        for s in (1, 2, 3):
            g = graph("x", P.format(v=v), CK, s); del g["2"], g["6"]
            for n in "45": g[n]["inputs"].pop("image1")
            g["6"] = {"class_type": "EmptyLatentImage", "inputs": {"width": 1024, "height": 1024, "batch_size": 1}}
            g["7"]["inputs"].update(latent_image=["6", 0], steps=6)
            f = D / f"{k}_{s}.png"; shutil.copy(run(g), f)
            W.paste(Image.open(f).convert("RGB").resize((520, 520)), (i * 520, (s - 1) * 520))
    W.save(D / "sheet.png")
