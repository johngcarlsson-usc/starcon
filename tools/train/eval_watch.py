"""Evaluate new checkpoints of a training run on fixed matchups vs the builtin AI.

  python tools/train/eval_watch.py runs/sc12_league --ticks-per-step 8 --arena-half 1200

Polls <run>/ckpt_*.npz; whenever a checkpoint newer than the last evaluated one
appears, runs eval.py on each matchup (only the newest checkpoint: ones that
appeared while an eval was running are skipped) and appends a row per matchup
to <run>/eval.csv. Use the training run's --ticks-per-step, --arena-half,
--max-seconds and --difficulty.
"""
from __future__ import annotations

import argparse
import csv
import glob
import os
import re
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
LINE = re.compile(r"win ([\d.]+)\s+draw ([\d.]+)\s+loss ([\d.]+)\s+mean return ([-+\d.]+)\s+"
                  r"mean length ([\d.]+) s\s+timeouts ([\d.]+)")


def steps_of(path):
    return int(re.search(r"ckpt_(\d+)\.npz$", path).group(1))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("run")
    p.add_argument("--matchups", default="kzedr:spael,earcr:chmav,arisk:arisk")
    p.add_argument("-n", "--episodes", type=int, default=100)
    p.add_argument("--workers", type=int, default=4)
    p.add_argument("--ticks-per-step", type=int, default=8)
    p.add_argument("--arena-half", type=float, default=1200.0)
    p.add_argument("--max-seconds", type=float, default=300.0)
    p.add_argument("--difficulty", default="medium")
    p.add_argument("--poll", type=float, default=60.0)
    args = p.parse_args()
    out = os.path.join(args.run, "eval.csv")
    done = set()
    if os.path.exists(out):
        with open(out) as f:
            done = {int(r["steps"]) for r in csv.DictReader(f)}
    else:
        with open(out, "w", newline="") as f:
            csv.writer(f).writerow(["time", "steps", "ship_a", "ship_b", "win", "draw", "loss",
                                    "ret", "len_s", "timeouts"])
    while True:
        ckpts = sorted(glob.glob(os.path.join(args.run, "ckpt_*.npz")), key=steps_of)
        if not ckpts or steps_of(ckpts[-1]) in done or (done and steps_of(ckpts[-1]) < max(done)):
            time.sleep(args.poll)
            continue
        ck = ckpts[-1]
        steps = steps_of(ck)
        for m in args.matchups.split(","):
            a, b = m.split(":")
            cmd = [sys.executable, os.path.join(HERE, "eval.py"), ck, "--ship-a", a, "--ship-b", b,
                   "-n", str(args.episodes), "--workers", str(args.workers),
                   "--ticks-per-step", str(args.ticks_per_step), "--arena-half", str(args.arena_half),
                   "--max-seconds", str(args.max_seconds), "--difficulty", args.difficulty]
            r = subprocess.run(cmd, capture_output=True, text=True)
            g = LINE.search(r.stdout)
            if not g:
                print(f"eval failed for {ck} {m}:\n{r.stdout}\n{r.stderr}", flush=True)
                continue
            row = [time.strftime("%Y-%m-%d %H:%M"), steps, a, b, *g.groups()]
            with open(out, "a", newline="") as f:
                csv.writer(f).writerow(row)
            print(" ".join(map(str, row)), flush=True)
        done.add(steps)


if __name__ == "__main__":
    main()
