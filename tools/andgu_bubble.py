"""Make assets/ultimate/andgu_bubble.png: the glowing acid bubble of the
Androsynth hyper combo. Needs numpy and Pillow. Run from the repository root."""
import numpy as np
from PIL import Image

N, SS = 96, 3
n = N * SS
y, x = np.mgrid[0:n, 0:n] / (n - 1) * 2 - 1
y = -y
r = np.hypot(x, y)
R = 0.72
rim = np.exp(-(((r - R + 0.05) / 0.075) ** 2))
inside = np.clip((R - r) / 0.03, 0, 1)
halo = np.exp(-np.clip(r - R, 0, None) / 0.07) * (r > R) * np.clip((1 - r) / 0.2, 0, 1)
body = inside * (0.16 + 0.30 * (r / R) ** 3)
spot = np.exp(-(((x + 0.28) / 0.15) ** 2 + ((y - 0.33) / 0.10) ** 2))
low = 0.5 * np.exp(-(((x - 0.30) / 0.13) ** 2 + ((y + 0.38) / 0.08) ** 2))
# Violet towards the lower right of the rim, acid green elsewhere.
v = np.clip(0.5 + 0.6 * (x - y) / 1.4, 0, 1)[..., None] ** 2 * 0.6
green, violet, white = np.array([0.45, 1.0, 0.30]), np.array([0.62, 0.42, 1.0]), np.ones(3)
colour = green * (1 - v) + violet * v
w = np.clip(spot + low + 0.35 * rim, 0, 1)[..., None]
colour = colour * (1 - w) + white * w
alpha = np.clip(body + 0.95 * rim + 0.45 * halo + spot + low, 0, 1)
im = np.dstack([colour, alpha])
im = Image.fromarray((im * 255).astype("uint8"), "RGBA").resize((N, N), Image.LANCZOS)
im.save("assets/ultimate/andgu_bubble.png", optimize=True)
