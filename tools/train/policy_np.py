"""Small actor-critic MLP in plain numpy (no torch needed).

The same network shape is used by `ppo_torch.py`, and both save the same
`.npz` checkpoint format, which is also what a Rust port would read:

  obs[:-2]  continuous features  -> (x - obs_mean) / obs_std, clipped to +-10
  obs[-2:]  own / enemy class index -> rows of `emb` (n_classes x E)
  input     = concat(normalised features, emb[own], emb[enemy])
  actor     = tanh(W0 x + b0) -> tanh(W1 h + b1) -> W2 h + b2 = 5 logits
  critic    = same shape, 1 output
  buttons   = sigmoid(logits) > 0.5 (greedy) or Bernoulli samples

Arrays in the npz: obs_mean, obs_std, emb, pi_W0, pi_b0, pi_W1, pi_b1,
pi_W2, pi_b2, v_W0, ... v_b2 (W stored as [in, out]), plus `meta` (json).
"""
from __future__ import annotations

import json

import numpy as np


def softplus(x):
    return np.logaddexp(0.0, x)


def sigmoid(x):
    return 0.5 * (1.0 + np.tanh(0.5 * x))


class MLP:
    """tanh MLP with a linear output; manual backprop."""

    def __init__(self, sizes, rng, out_gain=0.01):
        self.params = {}
        for i, (a, b) in enumerate(zip(sizes[:-1], sizes[1:])):
            gain = out_gain if i == len(sizes) - 2 else np.sqrt(2.0)
            # Orthogonal init (as in the usual PPO implementations).
            q, _ = np.linalg.qr(rng.standard_normal((max(a, b), min(a, b))))
            w = q if a >= b else q.T
            self.params[f"W{i}"] = (gain * w[:a, :b]).astype(np.float32)
            self.params[f"b{i}"] = np.zeros(b, np.float32)
        self.n = len(sizes) - 1

    def forward(self, x):
        cache = [x]
        h = x
        for i in range(self.n):
            h = h @ self.params[f"W{i}"] + self.params[f"b{i}"]
            if i < self.n - 1:
                h = np.tanh(h)
            cache.append(h)
        return h, cache

    def backward(self, cache, dout):
        grads = {}
        d = dout
        for i in reversed(range(self.n)):
            if i < self.n - 1:
                d = d * (1.0 - cache[i + 1] ** 2)
            grads[f"W{i}"] = cache[i].T @ d
            grads[f"b{i}"] = d.sum(0)
            d = d @ self.params[f"W{i}"].T
        return grads, d


class ActorCritic:
    def __init__(self, obs_dim, n_classes, hidden=128, emb_dim=8, seed=0):
        rng = np.random.default_rng(seed)
        self.obs_dim, self.n_classes, self.hidden, self.emb_dim = obs_dim, n_classes, hidden, emb_dim
        self.n_feat = obs_dim - 2
        in_dim = self.n_feat + 2 * emb_dim
        self.emb = (rng.standard_normal((n_classes, emb_dim)) * 0.1).astype(np.float32)
        self.pi = MLP([in_dim, hidden, hidden, 5], rng, out_gain=0.01)
        self.v = MLP([in_dim, hidden, hidden, 1], rng, out_gain=1.0)
        self.obs_mean = np.zeros(self.n_feat, np.float64)
        self.obs_var = np.ones(self.n_feat, np.float64)
        self.obs_count = 1e-4

    # --- observation normalisation -------------------------------------
    def update_obs_stats(self, obs):
        x = obs[:, : self.n_feat].astype(np.float64)
        bm, bv, bn = x.mean(0), x.var(0), x.shape[0]
        delta = bm - self.obs_mean
        tot = self.obs_count + bn
        self.obs_mean = self.obs_mean + delta * bn / tot
        m2 = self.obs_var * self.obs_count + bv * bn + delta**2 * self.obs_count * bn / tot
        self.obs_var = m2 / tot
        self.obs_count = tot

    def obs_std(self):
        return np.sqrt(self.obs_var + 1e-8)

    def features(self, obs):
        f = (obs[:, : self.n_feat] - self.obs_mean) / self.obs_std()
        f = np.clip(f, -10, 10).astype(np.float32)
        ci = obs[:, -2:].astype(np.int64).clip(0, self.n_classes - 1)
        x = np.concatenate([f, self.emb[ci[:, 0]], self.emb[ci[:, 1]]], axis=1)
        return x, ci

    # --- inference -------------------------------------------------------
    def logits_value(self, obs):
        x, _ = self.features(np.atleast_2d(obs))
        logits, _ = self.pi.forward(x)
        v, _ = self.v.forward(x)
        return logits, v[:, 0]

    def act(self, obs, rng=None, greedy=False):
        logits, v = self.logits_value(obs)
        p = sigmoid(logits)
        if greedy:
            a = (p > 0.5).astype(np.int8)
        else:
            a = ((rng or np.random).random(p.shape) < p).astype(np.int8)
        logp = (a * logits - softplus(logits)).sum(1)
        return a, logp, v

    # --- parameters ------------------------------------------------------
    def param_dict(self):
        d = {"emb": self.emb}
        d.update({f"pi_{k}": v for k, v in self.pi.params.items()})
        d.update({f"v_{k}": v for k, v in self.v.params.items()})
        return d

    def set_param(self, name, value):
        if name == "emb":
            self.emb = value
        elif name.startswith("pi_"):
            self.pi.params[name[3:]] = value
        else:
            self.v.params[name[2:]] = value

    def save(self, path, meta=None):
        meta = dict(meta or {})
        meta.update(obs_dim=self.obs_dim, n_classes=self.n_classes, hidden=self.hidden, emb_dim=self.emb_dim)
        np.savez(
            path,
            obs_mean=self.obs_mean.astype(np.float32),
            obs_std=self.obs_std().astype(np.float32),
            obs_var=self.obs_var,
            obs_count=np.array(self.obs_count),
            meta=np.array(json.dumps(meta)),
            **self.param_dict(),
        )

    @classmethod
    def load(cls, path):
        z = np.load(path, allow_pickle=False)
        meta = json.loads(str(z["meta"]))
        ac = cls(meta["obs_dim"], meta["n_classes"], meta["hidden"], meta["emb_dim"])
        for k in ac.param_dict():
            ac.set_param(k, z[k].astype(np.float32))
        ac.obs_mean = z["obs_mean"].astype(np.float64)
        if "obs_var" in z:
            ac.obs_var = z["obs_var"].astype(np.float64)
            ac.obs_count = float(z["obs_count"])
        else:
            ac.obs_var = z["obs_std"].astype(np.float64) ** 2
        ac.meta = meta
        return ac


class Adam:
    def __init__(self, params, lr=3e-4, b1=0.9, b2=0.999, eps=1e-5):
        self.lr, self.b1, self.b2, self.eps = lr, b1, b2, eps
        self.m = {k: np.zeros_like(v) for k, v in params.items()}
        self.v = {k: np.zeros_like(v) for k, v in params.items()}
        self.t = 0

    def step(self, params, grads):
        self.t += 1
        out = {}
        for k, g in grads.items():
            self.m[k] = self.b1 * self.m[k] + (1 - self.b1) * g
            self.v[k] = self.b2 * self.v[k] + (1 - self.b2) * g * g
            mh = self.m[k] / (1 - self.b1**self.t)
            vh = self.v[k] / (1 - self.b2**self.t)
            out[k] = (params[k] - self.lr * mh / (np.sqrt(vh) + self.eps)).astype(np.float32)
        return out
