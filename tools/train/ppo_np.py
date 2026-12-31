"""PPO in plain numpy: CPU smoke training against the builtin AI.

  python tools/train/ppo_np.py --ship-a kzedr --ship-b spael --envs 4 \
      --steps 1000000 --out runs/smoke

Reward (see docs/AI_TRAINING.md): +1 win, -1 loss, -draw_penalty on a
timeout or double kill, plus an enemy-crew-lost shaping term whose
coefficient anneals from --shaping to 0 over the first --shaping-until of
the run.

Writes `<out>/ckpt_<N>.npz` checkpoints (format: policy_np.py) and
`<out>/log.csv` (one row per update: env steps, episodes, mean episode
return, win/draw/loss rates over the last 50 episodes, losses, steps/s).

This is deliberately dependency-light (numpy + gymnasium) so it runs
anywhere; `ppo_torch.py` is the same algorithm for long GPU runs.
"""
from __future__ import annotations

import argparse
import collections
import csv
import json
import os
import sys
import time

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from policy_np import ActorCritic, Adam, sigmoid, softplus  # noqa: E402
from starcon_env import make_vec_env  # noqa: E402


def parse():
    p = argparse.ArgumentParser()
    p.add_argument("--ship-a", default="kzedr", help="agent ship code(s), comma separated")
    p.add_argument("--ship-b", default="spael", help="opponent ship code(s), comma separated")
    p.add_argument("--difficulty", default="medium")
    p.add_argument("--envs", type=int, default=4)
    p.add_argument("--steps", type=int, default=300_000, help="total agent steps (1 step = 4 ticks)")
    p.add_argument("--n-steps", type=int, default=256, help="rollout length per env")
    p.add_argument("--epochs", type=int, default=4)
    p.add_argument("--minibatch", type=int, default=256)
    p.add_argument("--lr", type=float, default=3e-4)
    p.add_argument("--gamma", type=float, default=0.995)
    p.add_argument("--lam", type=float, default=0.95)
    p.add_argument("--clip", type=float, default=0.2)
    p.add_argument("--ent", type=float, default=0.01)
    p.add_argument("--vf", type=float, default=0.5)
    p.add_argument("--max-grad", type=float, default=0.5)
    p.add_argument("--hidden", type=int, default=128)
    p.add_argument("--max-seconds", type=float, default=300.0, help="episode cap (sim seconds)")
    p.add_argument("--draw-penalty", type=float, default=0.8, help="reward for a timeout / double kill is -this")
    p.add_argument("--shaping", type=float, default=0.5, help="initial enemy-crew-lost shaping coefficient")
    p.add_argument("--shaping-until", type=float, default=0.5,
                   help="fraction of --steps over which shaping anneals linearly to 0")
    p.add_argument("--step-penalty", type=float, default=0.0)
    p.add_argument("--seed", type=int, default=0)
    p.add_argument("--save-every", type=int, default=20, help="updates between checkpoints")
    p.add_argument("--resume", default=None)
    p.add_argument("--out", default="runs/smoke")
    return p.parse_args()


def compute_grads(ac, obs, act, old_logp, adv, ret, args):
    B = obs.shape[0]
    x, ci = ac.features(obs)
    logits, cpi = ac.pi.forward(x)
    v, cv = ac.v.forward(x)
    v = v[:, 0]
    s = sigmoid(logits)
    logp = (act * logits - softplus(logits)).sum(1)
    ratio = np.exp(logp - old_logp)
    pg1 = -adv * ratio
    pg2 = -adv * np.clip(ratio, 1 - args.clip, 1 + args.clip)
    pg_loss = np.maximum(pg1, pg2).mean()
    ent = (softplus(logits) - logits * s).sum(1).mean()
    v_loss = 0.5 * ((v - ret) ** 2).mean()
    use1 = pg1 >= pg2
    dlogp = np.where(use1, -adv * ratio, 0.0) / B
    dl = dlogp[:, None] * (act - s) + args.ent * logits * s * (1 - s) / B
    dv = (args.vf * (v - ret) / B)[:, None]
    gpi, dxp = ac.pi.backward(cpi, dl.astype(np.float32))
    gv, dxv = ac.v.backward(cv, dv.astype(np.float32))
    dx = dxp + dxv
    nf, E = ac.n_feat, ac.emb_dim
    gemb = np.zeros_like(ac.emb)
    np.add.at(gemb, ci[:, 0], dx[:, nf : nf + E])
    np.add.at(gemb, ci[:, 1], dx[:, nf + E : nf + 2 * E])
    grads = {"emb": gemb}
    grads.update({f"pi_{k}": g for k, g in gpi.items()})
    grads.update({f"v_{k}": g for k, g in gv.items()})
    approx_kl = ((ratio - 1) - np.log(ratio)).mean()
    clipfrac = (np.abs(ratio - 1) > args.clip).mean()
    return grads, dict(pg=pg_loss, v=v_loss, ent=ent, kl=approx_kl, clipfrac=clipfrac)


def main():
    args = parse()
    os.makedirs(args.out, exist_ok=True)
    with open(os.path.join(args.out, "args.json"), "w") as f:
        json.dump(vars(args), f, indent=1)
    ships_a = args.ship_a.split(",")
    ships_b = args.ship_b.split(",")
    envs = make_vec_env(
        args.envs, seed=args.seed, ship_a=ships_a, ship_b=ships_b,
        opponent="builtin_ai", difficulty=args.difficulty, max_seconds=args.max_seconds,
        draw_penalty=args.draw_penalty, shaping=args.shaping, step_penalty=args.step_penalty,
    )
    obs_dim = envs.single_observation_space.shape[0]
    if args.resume:
        ac = ActorCritic.load(args.resume)
    else:
        ac = ActorCritic(obs_dim, 256, hidden=args.hidden, seed=args.seed)
    opt = Adam(ac.param_dict(), lr=args.lr)
    rng = np.random.default_rng(args.seed)

    N, T = args.envs, args.n_steps
    obs, _ = envs.reset(seed=args.seed)
    ep_ret = np.zeros(N)
    ep_len = np.zeros(N, dtype=np.int64)
    recent = collections.deque(maxlen=50)  # (return, result)
    log_f = open(os.path.join(args.out, "log.csv"), "w", newline="")
    log = csv.writer(log_f)
    log.writerow(["update", "env_steps", "episodes", "ret50", "win50", "draw50", "loss50",
                  "len50", "pg", "v", "ent", "kl", "clipfrac", "sps", "shaping", "special_frac"])
    total, episodes, update = 0, 0, 0
    t0 = time.time()
    while total < args.steps:
        update += 1
        shaping = args.shaping * max(0.0, 1.0 - total / max(args.shaping_until * args.steps, 1.0))
        envs.set_attr("shaping", shaping)
        b_obs = np.zeros((T, N, obs_dim), np.float32)
        b_act = np.zeros((T, N, 5), np.float32)
        b_logp = np.zeros((T, N), np.float32)
        b_val = np.zeros((T, N), np.float32)
        b_rew = np.zeros((T, N), np.float32)
        b_done = np.zeros((T, N), np.float32)
        ac.update_obs_stats(obs)
        for t in range(T):
            a, logp, v = ac.act(obs, rng)
            b_obs[t], b_act[t], b_logp[t], b_val[t] = obs, a, logp, v
            obs, r, term, trunc, info = envs.step(a)
            r = np.asarray(r, np.float64)
            done = np.logical_or(term, trunc)
            ep_ret += r
            ep_len += 1
            if done.any():
                fin = info["final_info"]
                final_obs = info["final_obs"]
                for i in np.nonzero(done)[0]:
                    if trunc[i] and not term[i]:
                        # Time limit: bootstrap from the final state's value.
                        _, vf = ac.logits_value(np.asarray(final_obs[i], np.float32))
                        r[i] += args.gamma * vf[0]
                    w = fin["winner"][i]
                    res = "draw" if (w is None or (isinstance(w, float) and np.isnan(w))) else ("win" if int(w) == 0 else "loss")
                    recent.append((ep_ret[i], res, ep_len[i]))
                    episodes += 1
                    ep_ret[i], ep_len[i] = 0, 0
            b_rew[t], b_done[t] = r, done
            if t % 64 == 0:
                ac.update_obs_stats(obs)
        total += T * N
        # GAE
        _, last_v = ac.logits_value(obs)
        adv = np.zeros((T, N), np.float32)
        gae = np.zeros(N, np.float32)
        for t in reversed(range(T)):
            nv = last_v if t == T - 1 else b_val[t + 1]
            nonterm = 1.0 - b_done[t]
            delta = b_rew[t] + args.gamma * nv * nonterm - b_val[t]
            gae = delta + args.gamma * args.lam * nonterm * gae
            adv[t] = gae
        ret = adv + b_val
        f_obs, f_act = b_obs.reshape(T * N, -1), b_act.reshape(T * N, 5)
        f_logp, f_adv, f_ret = b_logp.reshape(-1), adv.reshape(-1), ret.reshape(-1)
        stats = collections.defaultdict(list)
        for _ in range(args.epochs):
            idx = rng.permutation(T * N)
            for s in range(0, T * N, args.minibatch):
                mb = idx[s : s + args.minibatch]
                a_mb = f_adv[mb]
                a_mb = (a_mb - a_mb.mean()) / (a_mb.std() + 1e-8)
                grads, st = compute_grads(ac, f_obs[mb], f_act[mb], f_logp[mb], a_mb, f_ret[mb], args)
                gn = np.sqrt(sum(float((g.astype(np.float64) ** 2).sum()) for g in grads.values()))
                if gn > args.max_grad:
                    grads = {k: g * (args.max_grad / gn) for k, g in grads.items()}
                for k, v in opt.step(ac.param_dict(), grads).items():
                    ac.set_param(k, v)
                for k, v in st.items():
                    stats[k].append(v)
        sps = total / (time.time() - t0)
        rets = [x[0] for x in recent]
        res = [x[1] for x in recent]
        n = max(len(res), 1)
        row = [update, total, episodes,
               float(np.mean(rets)) if rets else 0.0,
               res.count("win") / n, res.count("draw") / n, res.count("loss") / n,
               float(np.mean([x[2] for x in recent])) if recent else 0.0,
               *[float(np.mean(stats[k])) for k in ("pg", "v", "ent", "kl", "clipfrac")], sps,
               shaping, float(b_act[:, :, 4].mean())]
        log.writerow([f"{x:.4g}" if isinstance(x, float) else x for x in row])
        log_f.flush()
        print(f"upd {update} steps {total} eps {episodes} ret50 {row[3]:+.3f} "
              f"W/D/L {row[4]:.2f}/{row[5]:.2f}/{row[6]:.2f} len {row[7]:.0f} "
              f"ent {row[10]:.2f} kl {row[11]:.4f} sps {sps:.0f} shaping {shaping:.3f} "
              f"special {row[15]:.2f}", flush=True)
        if update % args.save_every == 0 or total >= args.steps:
            ac.save(os.path.join(args.out, f"ckpt_{total}.npz"), meta={"steps": total, "args": vars(args)})
            ac.save(os.path.join(args.out, "latest.npz"), meta={"steps": total, "args": vars(args)})
    envs.close()


if __name__ == "__main__":
    main()
