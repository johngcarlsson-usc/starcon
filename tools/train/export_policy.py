"""Export a policy checkpoint (.npz from policy_np / ppo_torch) for the game.

    python tools/train/export_policy.py ckpt.npz assets/ai/spael_vs_kzedr.pol

The output name must be `<ship>_vs_<opp>.pol` with ship codes as in the
game (e.g. spael = Spathi, kzedr = Ur-Quan); `build.rs` embeds every
`assets/ai/*.pol` into the binary (src/ai_policy.rs reads it).

Only the actor is exported. Format, little endian:
  b"SCPL", u32 version=1, obs_dim, n_classes, hidden, emb_dim,
  ticks_per_step, max_ticks,
  f32 obs_mean[F], obs_std[F], emb[C, E], pi_W0[F+2E, H], pi_b0[H],
  pi_W1[H, H], pi_b1[H], pi_W2[H, 5], pi_b2[5]     (F = obs_dim - 2)

ticks_per_step / max_ticks come from the checkpoint's training args
(meta.args) unless given on the command line.
"""
from __future__ import annotations

import argparse
import json
import struct

import numpy as np


def export(npz_path, out_path, ticks_per_step=None, max_ticks=None):
    z = np.load(npz_path, allow_pickle=False)
    meta = json.loads(str(z["meta"]))
    args = meta.get("args", {}) or {}
    tps = ticks_per_step or args.get("ticks_per_step") or 8
    mt = max_ticks or (int(args["max_seconds"] * 64) if "max_seconds" in args else 64 * 300)
    obs_dim, n_classes, hidden, emb_dim = (int(meta[k]) for k in ("obs_dim", "n_classes", "hidden", "emb_dim"))
    n_feat = obs_dim - 2
    if "obs_var" in z:
        std = np.sqrt(z["obs_var"].astype(np.float64) + 1e-8)
    else:
        std = z["obs_std"].astype(np.float64)
    arrays = [
        ("obs_mean", z["obs_mean"], (n_feat,)),
        ("obs_std", std, (n_feat,)),
        ("emb", z["emb"], (n_classes, emb_dim)),
        ("pi_W0", z["pi_W0"], (n_feat + 2 * emb_dim, hidden)),
        ("pi_b0", z["pi_b0"], (hidden,)),
        ("pi_W1", z["pi_W1"], (hidden, hidden)),
        ("pi_b1", z["pi_b1"], (hidden,)),
        ("pi_W2", z["pi_W2"], (hidden, 5)),
        ("pi_b2", z["pi_b2"], (5,)),
    ]
    with open(out_path, "wb") as f:
        f.write(b"SCPL")
        f.write(struct.pack("<7I", 1, obs_dim, n_classes, hidden, emb_dim, int(tps), int(mt)))
        for name, a, shape in arrays:
            a = np.asarray(a)
            if a.shape != shape:
                raise SystemExit(f"{name}: shape {a.shape}, expected {shape}")
            f.write(np.ascontiguousarray(a, dtype="<f4").tobytes())
    print(f"wrote {out_path}: obs_dim={obs_dim} classes={n_classes} hidden={hidden} emb={emb_dim} "
          f"ticks_per_step={tps} max_ticks={mt}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("npz")
    p.add_argument("out")
    p.add_argument("--ticks-per-step", type=int, default=None)
    p.add_argument("--max-ticks", type=int, default=None)
    a = p.parse_args()
    export(a.npz, a.out, a.ticks_per_step, a.max_ticks)


if __name__ == "__main__":
    main()
