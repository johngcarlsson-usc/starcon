"""Win rate of a checkpoint (or a baseline) against the builtin AI.

  python tools/train/eval.py runs/smoke/latest.npz --ship-a kzedr --ship-b spael -n 40
  python tools/train/eval.py random -n 40        # baselines: random, idle, fire
  python tools/train/eval.py ckpt.npz --opponent ckpt_old.npz   # policy vs policy

Episodes run in parallel (one train_env process per worker). Prints
wins/draws/losses, mean episode return and mean length.
"""
from __future__ import annotations

import argparse
import os
import sys
from concurrent.futures import ThreadPoolExecutor

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from policy_np import ActorCritic  # noqa: E402
from starcon_env import StarconEnv  # noqa: E402


def make_policy(spec, greedy, seed):
    rng = np.random.default_rng(seed)
    if spec == "random":
        return lambda o: (rng.random(5) < 0.5).astype(np.int8)
    if spec == "idle":
        return lambda o: np.zeros(5, np.int8)
    if spec == "fire":  # hold thrust + fire, never turn
        return lambda o: np.array([0, 0, 1, 1, 0], np.int8)
    ac = ActorCritic.load(spec)
    return lambda o: ac.act(o, rng, greedy=greedy)[0][0]


def run_worker(args, worker, episodes):
    pol = make_policy(args.policy, args.greedy, 1000 + worker)
    opp = make_policy(args.opponent, args.greedy, 2000 + worker) if args.opponent != "builtin_ai" else None
    env = StarconEnv(
        ship_a=args.ship_a.split(","), ship_b=args.ship_b.split(","),
        opponent="external" if opp else "builtin_ai", opponent_policy=opp,
        difficulty=args.difficulty, max_seconds=args.max_seconds, seed=args.seed * 100 + worker,
        draw_penalty=args.draw_penalty, shaping=0.0,
        ticks_per_step=args.ticks_per_step, arena_half=args.arena_half,
    )
    out = []
    for _ in range(episodes):
        o, _ = env.reset()
        ret, n, done = 0.0, 0, False
        presses = np.zeros(5)
        dist = 0.0
        crew_spent = 0
        prev_crew = None
        while not done:
            a = np.asarray(pol(o)).reshape(-1)[:5]
            presses += a
            dist += o[7] * 1000.0
            o, r, term, trunc, info = env.step(a)
            ret += r
            n += 1
            done = term or trunc
            # Own crew drops right after pressing special = crew spent on it
            # (Ur-Quan fighters); a rough per-episode indicator.
            c = info["crew"][0]
            if prev_crew is not None and a[4] and c < prev_crew:
                crew_spent += prev_crew - c
            prev_crew = c
        w = info["winner"]
        out.append(("draw" if w is None else "win" if w == 0 else "loss", ret, n, info["crew"],
                    presses / max(n, 1), dist / max(n, 1), bool(info.get("timeout")), crew_spent))
    env.close()
    return out


def main():
    p = argparse.ArgumentParser()
    p.add_argument("policy", help="checkpoint .npz, or random / idle / fire")
    p.add_argument("--opponent", default="builtin_ai", help="builtin_ai, or a checkpoint / baseline")
    p.add_argument("--ship-a", default="kzedr")
    p.add_argument("--ship-b", default="spael")
    p.add_argument("--difficulty", default="medium")
    p.add_argument("-n", "--episodes", type=int, default=40)
    p.add_argument("--workers", type=int, default=4)
    p.add_argument("--max-seconds", type=float, default=300.0)
    p.add_argument("--draw-penalty", type=float, default=0.8)
    p.add_argument("--ticks-per-step", type=int, default=4, help="match the training run's value")
    p.add_argument("--arena-half", type=float, default=0.0, help="match the training run's value; 0 = normal")
    p.add_argument("--greedy", action="store_true", help="threshold probabilities instead of sampling")
    p.add_argument("--seed", type=int, default=12345)
    args = p.parse_args()
    per = [args.episodes // args.workers + (i < args.episodes % args.workers) for i in range(args.workers)]
    with ThreadPoolExecutor(args.workers) as ex:
        results = [r for rs in ex.map(lambda i: run_worker(args, i, per[i]), range(args.workers)) for r in rs]
    n = len(results)
    res = [r[0] for r in results]
    print(f"{args.policy} vs {args.opponent} ({args.ship_a} vs {args.ship_b}, {args.difficulty}): "
          f"{n} episodes  win {res.count('win') / n:.2f}  draw {res.count('draw') / n:.2f}  "
          f"loss {res.count('loss') / n:.2f}  mean return {np.mean([r[1] for r in results]):+.3f}  "
          f"mean length {np.mean([r[2] for r in results]) * args.ticks_per_step / 64:.1f} s  timeouts {np.mean([r[6] for r in results]):.2f}")
    pr = np.mean([r[4] for r in results], axis=0)
    print(f"  button duty [left right thrust fire special] = {np.round(pr, 3).tolist()}  "
          f"mean enemy distance {np.mean([r[5] for r in results]):.0f} wu  "
          f"crew lost while pressing special {np.mean([r[7] for r in results]):.1f}/episode")


if __name__ == "__main__":
    main()
