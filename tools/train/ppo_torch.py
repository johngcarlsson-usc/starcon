"""PPO with PyTorch (GPU or CPU), with optional self-play league.

Same network and checkpoint format as policy_np.py (it exports `.npz`
files that eval.py and a future Rust port read), so a run can be resumed
or evaluated with the numpy tools.

Against the builtin AI (like ppo_np.py, but faster on big batches):
  python tools/train/ppo_torch.py --ship-a kzedr --ship-b spael --envs 16 --steps 20000000

Self-play over all ships (opponent = current policy or a past checkpoint):
  python tools/train/ppo_torch.py --ship-a all --ship-b all --selfplay \
      --envs 32 --steps 500000000 --out runs/league

In self-play each env's slot 1 is driven in-process: with probability
`--p-latest` by the current weights, otherwise by a checkpoint sampled from
the league pool (`<out>/pool/*.npz`, a snapshot is added every
`--pool-every` updates), and with probability `--p-builtin` the env uses the
builtin AI instead. Opponent actions are computed in a batch on the
trainer, so the env processes only run the simulation.
"""
from __future__ import annotations

import argparse
import collections
import csv
import glob
import json
import os
import random
import sys
import time

import numpy as np
import torch
import torch.nn as nn

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from starcon_env import TrainEnvProcess, default_binary  # noqa: E402


# --------------------------------------------------------------------------
# Network (mirrors policy_np.ActorCritic)
# --------------------------------------------------------------------------
def ortho(layer, gain):
    nn.init.orthogonal_(layer.weight, gain)
    nn.init.zeros_(layer.bias)
    return layer


class TorchAC(nn.Module):
    def __init__(self, obs_dim, n_classes=256, hidden=128, emb_dim=8):
        super().__init__()
        self.obs_dim, self.n_classes, self.hidden, self.emb_dim = obs_dim, n_classes, hidden, emb_dim
        self.n_feat = obs_dim - 2
        d = self.n_feat + 2 * emb_dim
        self.emb = nn.Embedding(n_classes, emb_dim)
        nn.init.normal_(self.emb.weight, std=0.1)
        g = np.sqrt(2)
        self.pi = nn.Sequential(ortho(nn.Linear(d, hidden), g), nn.Tanh(),
                                ortho(nn.Linear(hidden, hidden), g), nn.Tanh(),
                                ortho(nn.Linear(hidden, 5), 0.01))
        self.v = nn.Sequential(ortho(nn.Linear(d, hidden), g), nn.Tanh(),
                               ortho(nn.Linear(hidden, hidden), g), nn.Tanh(),
                               ortho(nn.Linear(hidden, 1), 1.0))
        self.register_buffer("obs_mean", torch.zeros(self.n_feat, dtype=torch.float64))
        self.register_buffer("obs_var", torch.ones(self.n_feat, dtype=torch.float64))
        self.register_buffer("obs_count", torch.tensor(1e-4, dtype=torch.float64))

    @torch.no_grad()
    def update_obs_stats(self, obs):
        x = obs[:, : self.n_feat].double()
        bm, bv, bn = x.mean(0), x.var(0, unbiased=False), x.shape[0]
        delta = bm - self.obs_mean
        tot = self.obs_count + bn
        self.obs_mean += delta * bn / tot
        m2 = self.obs_var * self.obs_count + bv * bn + delta**2 * self.obs_count * bn / tot
        self.obs_var.copy_(m2 / tot)
        self.obs_count.copy_(tot)

    def features(self, obs):
        f = (obs[:, : self.n_feat].double() - self.obs_mean) / torch.sqrt(self.obs_var + 1e-8)
        f = f.clamp(-10, 10).float()
        ci = obs[:, -2:].long().clamp(0, self.n_classes - 1)
        return torch.cat([f, self.emb(ci[:, 0]), self.emb(ci[:, 1])], dim=1)

    def forward(self, obs):
        x = self.features(obs)
        return self.pi(x), self.v(x)[:, 0]

    # ---- npz interop -----------------------------------------------------
    def export_npz(self, path, meta=None):
        meta = dict(meta or {})
        meta.update(obs_dim=self.obs_dim, n_classes=self.n_classes, hidden=self.hidden, emb_dim=self.emb_dim)
        arrs = {"emb": self.emb.weight.detach().cpu().numpy()}
        for name, seq in (("pi", self.pi), ("v", self.v)):
            for i, idx in enumerate((0, 2, 4)):
                arrs[f"{name}_W{i}"] = seq[idx].weight.detach().cpu().numpy().T.copy()
                arrs[f"{name}_b{i}"] = seq[idx].bias.detach().cpu().numpy()
        var = self.obs_var.cpu().numpy()
        np.savez(path, obs_mean=self.obs_mean.cpu().numpy().astype(np.float32),
                 obs_std=np.sqrt(var + 1e-8).astype(np.float32), obs_var=var,
                 obs_count=np.array(float(self.obs_count)), meta=np.array(json.dumps(meta)), **arrs)

    @classmethod
    def from_npz(cls, path):
        z = np.load(path, allow_pickle=False)
        meta = json.loads(str(z["meta"]))
        m = cls(meta["obs_dim"], meta["n_classes"], meta["hidden"], meta["emb_dim"])
        with torch.no_grad():
            m.emb.weight.copy_(torch.from_numpy(z["emb"]))
            for name, seq in (("pi", m.pi), ("v", m.v)):
                for i, idx in enumerate((0, 2, 4)):
                    seq[idx].weight.copy_(torch.from_numpy(z[f"{name}_W{i}"].T.copy()))
                    seq[idx].bias.copy_(torch.from_numpy(z[f"{name}_b{i}"]))
            m.obs_mean.copy_(torch.from_numpy(z["obs_mean"].astype(np.float64)))
            if "obs_var" in z:
                m.obs_var.copy_(torch.from_numpy(z["obs_var"].astype(np.float64)))
                m.obs_count.fill_(float(z["obs_count"]))
        return m


# --------------------------------------------------------------------------
# Environment pool: N train_env processes stepped in parallel (the binaries
# run concurrently; Python only writes requests and reads replies).
# --------------------------------------------------------------------------
class EnvPool:
    def __init__(self, n, binary=None):
        self.procs = [TrainEnvProcess(binary) for _ in range(n)]
        info = self.procs[0].request({"cmd": "info"})
        self.obs_dim, self.classes = info["obs_dim"], info["classes"]

    def _send(self, i, msg):
        p = self.procs[i].proc
        p.stdin.write(json.dumps(msg) + "\n")
        p.stdin.flush()

    def _recv(self, i):
        line = self.procs[i].proc.stdout.readline()
        if not line:
            raise RuntimeError("train_env exited")
        r = json.loads(line)
        if "error" in r:
            raise RuntimeError(r["error"])
        return r

    def call(self, msgs):
        """msgs: {env index: request}; returns {env index: reply}."""
        for i, m in msgs.items():
            self._send(i, m)
        return {i: self._recv(i) for i in msgs}

    def close(self):
        for p in self.procs:
            p.close()


def parse():
    p = argparse.ArgumentParser()
    p.add_argument("--ship-a", default="kzedr", help="code(s), comma separated, or 'all'")
    p.add_argument("--ship-b", default="spael", help="code(s), comma separated, or 'all'")
    p.add_argument("--difficulty", default="medium")
    p.add_argument("--selfplay", action="store_true")
    p.add_argument("--no-mirror", action="store_true", help="never pair a ship against its own class")
    p.add_argument("--p-latest", type=float, default=0.5)
    p.add_argument("--p-builtin", type=float, default=0.1)
    p.add_argument("--pool-every", type=int, default=50)
    p.add_argument("--envs", type=int, default=16)
    p.add_argument("--steps", type=int, default=20_000_000)
    p.add_argument("--n-steps", type=int, default=256)
    p.add_argument("--epochs", type=int, default=4)
    p.add_argument("--minibatches", type=int, default=8)
    p.add_argument("--lr", type=float, default=3e-4)
    p.add_argument("--anneal-lr", action="store_true")
    p.add_argument("--gamma", type=float, default=0.995)
    p.add_argument("--lam", type=float, default=0.95)
    p.add_argument("--clip", type=float, default=0.2)
    p.add_argument("--ent", type=float, default=0.01)
    p.add_argument("--vf", type=float, default=0.5)
    p.add_argument("--max-grad", type=float, default=0.5)
    p.add_argument("--hidden", type=int, default=128)
    p.add_argument("--max-seconds", type=float, default=300.0)
    p.add_argument("--ticks-per-step", type=int, default=4,
                   help="sim ticks (1/64 s) each action is held: the agent decides every N ticks")
    p.add_argument("--arena-half", type=float, default=0.0,
                   help="training-only smaller arena, wraps at +-this (world units); 0 = normal (1920)")
    p.add_argument("--draw-penalty", type=float, default=0.8, help="reward for a timeout / double kill is -this")
    p.add_argument("--shaping", type=float, default=0.5, help="initial enemy-crew-lost shaping coefficient")
    p.add_argument("--shaping-until", type=float, default=0.5,
                   help="fraction of --steps over which shaping anneals linearly to 0")
    p.add_argument("--step-penalty", type=float, default=0.0)
    p.add_argument("--seed", type=int, default=0)
    p.add_argument("--save-every", type=int, default=50)
    p.add_argument("--resume", default=None, help=".npz or .pt checkpoint")
    p.add_argument("--device", default="cuda" if torch.cuda.is_available() else "cpu")
    p.add_argument("--out", default="runs/torch")
    return p.parse_args()


def main():
    args = parse()
    os.makedirs(os.path.join(args.out, "pool"), exist_ok=True)
    with open(os.path.join(args.out, "args.json"), "w") as f:
        json.dump(vars(args), f, indent=1)
    random.seed(args.seed)
    torch.manual_seed(args.seed)
    dev = torch.device(args.device)
    pool = EnvPool(args.envs, default_binary())
    all_codes = pool.classes
    ships_a = all_codes if args.ship_a == "all" else args.ship_a.split(",")
    ships_b = all_codes if args.ship_b == "all" else args.ship_b.split(",")
    N, T, D = args.envs, args.n_steps, pool.obs_dim

    if args.resume and args.resume.endswith(".npz"):
        model = TorchAC.from_npz(args.resume)
    else:
        model = TorchAC(D, hidden=args.hidden)
    model.to(dev)
    opt = torch.optim.Adam(model.parameters(), lr=args.lr, eps=1e-5)
    start_steps = 0
    if args.resume and args.resume.endswith(".pt"):
        ck = torch.load(args.resume, map_location=dev)
        model.load_state_dict(ck["model"])
        opt.load_state_dict(ck["opt"])
        # Continue the step count so the lr / shaping schedules and
        # checkpoint names pick up where the run left off.
        start_steps = ck.get("steps", 0)

    # Opponent per env: None = builtin AI, "latest", or a frozen model.
    opp_cache: dict[str, TorchAC] = {}
    opp = [None] * N

    def pick_opponent():
        if not args.selfplay or random.random() < args.p_builtin:
            return None
        files = sorted(glob.glob(os.path.join(args.out, "pool", "*.npz")))
        if not files or random.random() < args.p_latest:
            return "latest"
        f = random.choice(files)
        if f not in opp_cache:
            opp_cache[f] = TorchAC.from_npz(f).to(dev).eval()
        return f

    progress = {"total": start_steps}

    def reset_msg(i):
        opp[i] = pick_opponent()
        shaping = args.shaping * max(0.0, 1.0 - progress["total"] / max(args.shaping_until * args.steps, 1.0))
        a = random.choice(ships_a)
        b_choices = [s for s in ships_b if s != a] if args.no_mirror else ships_b
        return {"cmd": "reset", "ship_a": a, "ship_b": random.choice(b_choices or ships_b),
                "seed": random.getrandbits(32), "opponent": "builtin_ai" if opp[i] is None else "external",
                "difficulty": args.difficulty, "ticks_per_step": args.ticks_per_step,
                "arena_half": args.arena_half, "max_ticks": int(args.max_seconds * 64), "draw_penalty": args.draw_penalty,
                "shaping": shaping, "step_penalty": args.step_penalty}

    replies = pool.call({i: reset_msg(i) for i in range(N)})
    obs = np.stack([np.asarray(replies[i]["obs"], np.float32) for i in range(N)])  # [N, 2, D]

    @torch.no_grad()
    def opponent_actions(obs_b):
        acts = np.zeros((N, 5), np.int64)
        groups = collections.defaultdict(list)
        for i in range(N):
            if opp[i] is not None:
                groups[opp[i]].append(i)
        for key, idx in groups.items():
            m = model if key == "latest" else opp_cache[key]
            logits, _ = m(torch.as_tensor(obs_b[idx], device=dev))
            acts[idx] = torch.bernoulli(torch.sigmoid(logits)).long().cpu().numpy()
        return acts

    b_obs = torch.zeros((T, N, D), device=dev)
    b_act = torch.zeros((T, N, 5), device=dev)
    b_logp = torch.zeros((T, N), device=dev)
    b_val = torch.zeros((T, N), device=dev)
    b_rew = torch.zeros((T, N), device=dev)
    b_done = torch.zeros((T, N), device=dev)
    ep_ret = np.zeros(N)
    recent = collections.deque(maxlen=200)
    log_f = open(os.path.join(args.out, "log.csv"), "a", newline="")
    log = csv.writer(log_f)
    log.writerow(["update", "env_steps", "episodes", "ret", "win_builtin", "n_builtin", "win_self", "n_self",
                  "pg", "v", "ent", "kl", "sps", "draw_builtin", "loss_builtin"])
    total, update, episodes, t0 = start_steps, start_steps // (N * T), 0, time.time()
    n_updates = args.steps // (N * T)
    while total < args.steps:
        update += 1
        if args.anneal_lr:
            opt.param_groups[0]["lr"] = args.lr * max(0.05, 1 - update / max(n_updates, 1))
        for t in range(T):
            o_a = torch.as_tensor(obs[:, 0], device=dev)
            if t % 32 == 0:
                model.update_obs_stats(o_a)
            with torch.no_grad():
                logits, v = model(o_a)
                p = torch.sigmoid(logits)
                a = torch.bernoulli(p)
                logp = (a * logits - nn.functional.softplus(logits)).sum(1)
            a_b = opponent_actions(obs[:, 1])
            a_np = a.long().cpu().numpy()
            msgs = {}
            for i in range(N):
                m = {"cmd": "step", "a": a_np[i].tolist()}
                if opp[i] is not None:
                    m["b"] = a_b[i].tolist()
                msgs[i] = m
            replies = pool.call(msgs)
            rew = np.zeros(N, np.float32)
            done = np.zeros(N, np.float32)
            new_obs = np.zeros_like(obs)
            trunc_boot = []
            resets = {}
            for i in range(N):
                r = replies[i]
                rew[i] = r["reward"][0]
                ep_ret[i] += rew[i]
                new_obs[i] = np.asarray(r["obs"], np.float32)
                if r["done"] or r["truncated"]:
                    done[i] = 1.0
                    if r["truncated"] and not r["done"]:
                        trunc_boot.append((i, new_obs[i, 0].copy()))
                    w = r["info"]["winner"]
                    recent.append((ep_ret[i], "draw" if w is None else "win" if w == 0 else "loss",
                                   opp[i] is None))
                    ep_ret[i] = 0
                    episodes += 1
                    resets[i] = reset_msg(i)
            if trunc_boot:
                with torch.no_grad():
                    _, vb = model(torch.as_tensor(np.stack([x[1] for x in trunc_boot]), device=dev))
                for (i, _), vv in zip(trunc_boot, vb.cpu().numpy()):
                    rew[i] += args.gamma * vv
            if resets:
                for i, r in pool.call(resets).items():
                    new_obs[i] = np.asarray(r["obs"], np.float32)
            b_obs[t], b_act[t], b_logp[t], b_val[t] = o_a, a, logp, v
            b_rew[t] = torch.as_tensor(rew, device=dev)
            b_done[t] = torch.as_tensor(done, device=dev)
            obs = new_obs
        total += N * T
        progress["total"] = total
        with torch.no_grad():
            _, last_v = model(torch.as_tensor(obs[:, 0], device=dev))
            adv = torch.zeros_like(b_rew)
            gae = torch.zeros(N, device=dev)
            for t in reversed(range(T)):
                nv = last_v if t == T - 1 else b_val[t + 1]
                nonterm = 1.0 - b_done[t]
                delta = b_rew[t] + args.gamma * nv * nonterm - b_val[t]
                gae = delta + args.gamma * args.lam * nonterm * gae
                adv[t] = gae
            ret = adv + b_val
        f_obs, f_act = b_obs.reshape(N * T, D), b_act.reshape(N * T, 5)
        f_logp, f_adv, f_ret = b_logp.reshape(-1), adv.reshape(-1), ret.reshape(-1)
        mb = N * T // args.minibatches
        st = collections.defaultdict(list)
        for _ in range(args.epochs):
            perm = torch.randperm(N * T, device=dev)
            for s in range(0, N * T, mb):
                idx = perm[s : s + mb]
                logits, v = model(f_obs[idx])
                logp = (f_act[idx] * logits - nn.functional.softplus(logits)).sum(1)
                ratio = torch.exp(logp - f_logp[idx])
                a_mb = f_adv[idx]
                a_mb = (a_mb - a_mb.mean()) / (a_mb.std() + 1e-8)
                pg = torch.max(-a_mb * ratio, -a_mb * ratio.clamp(1 - args.clip, 1 + args.clip)).mean()
                pr = torch.sigmoid(logits)
                ent = (nn.functional.softplus(logits) - logits * pr).sum(1).mean()
                vl = 0.5 * ((v - f_ret[idx]) ** 2).mean()
                loss = pg - args.ent * ent + args.vf * vl
                opt.zero_grad()
                loss.backward()
                nn.utils.clip_grad_norm_(model.parameters(), args.max_grad)
                opt.step()
                with torch.no_grad():
                    st["pg"].append(pg.item())
                    st["v"].append(vl.item())
                    st["ent"].append(ent.item())
                    st["kl"].append(((ratio - 1) - torch.log(ratio)).mean().item())
        sps = (total - start_steps) / (time.time() - t0)
        rb = [x for x in recent if x[2]]
        rs = [x for x in recent if not x[2]]
        wr = lambda xs, k="win": sum(x[1] == k for x in xs) / max(len(xs), 1)  # noqa: E731
        row = [update, total, episodes, float(np.mean([x[0] for x in recent])) if recent else 0.0,
               wr(rb), len(rb), wr(rs), len(rs), *[float(np.mean(st[k])) for k in ("pg", "v", "ent", "kl")], sps,
               wr(rb, "draw"), wr(rb, "loss")]
        log.writerow([f"{x:.4g}" if isinstance(x, float) else x for x in row])
        log_f.flush()
        print(f"upd {update} steps {total} eps {episodes} ret {row[3]:+.3f} "
              f"win(builtin) {row[4]:.2f}/{row[5]} win(self) {row[6]:.2f}/{row[7]} "
              f"ent {row[10]:.2f} kl {row[11]:.4f} sps {sps:.0f}", flush=True)
        if update % args.save_every == 0 or total >= args.steps:
            meta = {"steps": total, "args": vars(args)}
            model.export_npz(os.path.join(args.out, f"ckpt_{total}.npz"), meta)
            model.export_npz(os.path.join(args.out, "latest.npz"), meta)
            torch.save({"model": model.state_dict(), "opt": opt.state_dict(), "steps": total},
                       os.path.join(args.out, "latest.pt"))
        if args.selfplay and update % args.pool_every == 0:
            model.export_npz(os.path.join(args.out, "pool", f"gen_{total:012d}.npz"), {"steps": total})
    pool.close()


if __name__ == "__main__":
    main()
