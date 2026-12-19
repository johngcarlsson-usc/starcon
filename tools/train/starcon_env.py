"""Gymnasium wrapper around the headless `train_env` binary.

One `StarconEnv` owns one `train_env` subprocess and talks to it with one
JSON object per line (see docs/AI_TRAINING.md for the protocol). The agent
always flies slot 0 (`ship_a`). The opponent (slot 1) is either the game's
builtin AI or a Python callable (`opponent_policy`, for self-play): it is
given the slot-1 observation and returns 5 buttons.

`make_vec_env(n, ...)` runs n processes in parallel (gymnasium AsyncVectorEnv).
"""
from __future__ import annotations

import json
import os
import random
import subprocess
from pathlib import Path
from typing import Callable, Optional, Sequence

import gymnasium as gym
import numpy as np

REPO = Path(__file__).resolve().parents[2]
OBS_DIM = 80  # checked against the binary's `info` reply
BUTTONS = ("left", "right", "thrust", "fire", "special")


def default_binary() -> str:
    env = os.environ.get("STARCON_TRAIN_ENV")
    if env:
        return env
    exe = "train_env.exe" if os.name == "nt" else "train_env"
    for profile in ("release", "debug"):
        p = REPO / "target" / profile / exe
        if p.exists():
            return str(p)
    raise FileNotFoundError(
        "train_env binary not found; build it with "
        "`cargo build --release --features train --bin train_env` "
        "or set STARCON_TRAIN_ENV"
    )


class TrainEnvProcess:
    """Raw protocol client (no gym semantics)."""

    def __init__(self, binary: Optional[str] = None):
        self.proc = subprocess.Popen(
            [binary or default_binary()],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL if not os.environ.get("STARCON_TRAIN_STDERR") else None,
            text=True,
            bufsize=1,
        )

    def request(self, msg: dict) -> dict:
        assert self.proc.stdin and self.proc.stdout
        self.proc.stdin.write(json.dumps(msg) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            raise RuntimeError("train_env exited (run with STARCON_TRAIN_STDERR=1 to see why)")
        reply = json.loads(line)
        if "error" in reply:
            raise RuntimeError(f"train_env: {reply['error']}")
        return reply

    def close(self):
        if self.proc.poll() is None:
            try:
                self.proc.stdin.write('{"cmd":"close"}\n')
                self.proc.stdin.flush()
                self.proc.wait(timeout=5)
            except Exception:
                self.proc.kill()


class StarconEnv(gym.Env):
    """Single 1v1 duel. Observation: float32[OBS_DIM]; action: MultiBinary(5).

    ships: (ship_a, ship_b) codes, or lists to sample from each episode.
    opponent: "builtin_ai" or "external" (then `opponent_policy` drives slot 1;
      with no policy the opponent idles).
    """

    metadata = {"render_modes": []}

    def __init__(
        self,
        ship_a: str | Sequence[str] = "kzedr",
        ship_b: str | Sequence[str] = "spael",
        opponent: str = "builtin_ai",
        opponent_policy: Optional[Callable[[np.ndarray], np.ndarray]] = None,
        difficulty: str = "medium",
        ticks_per_step: int = 4,
        max_seconds: float = 300.0,
        draw_penalty: float = 0.8,
        shaping: float = 0.0,
        step_penalty: float = 0.0,
        arena_half: float = 0.0,
        seed: Optional[int] = None,
        binary: Optional[str] = None,
    ):
        super().__init__()
        self.p = TrainEnvProcess(binary)
        info = self.p.request({"cmd": "info"})
        self.obs_dim = int(info["obs_dim"])
        self.n_classes = int(info["n_classes"])
        self.classes = list(info["classes"])
        self.observation_space = gym.spaces.Box(-np.inf, np.inf, (self.obs_dim,), np.float32)
        self.action_space = gym.spaces.MultiBinary(5)
        self.ship_a, self.ship_b = ship_a, ship_b
        self.opponent = opponent
        self.opponent_policy = opponent_policy
        self.difficulty = difficulty
        self.ticks_per_step = ticks_per_step
        self.max_ticks = int(max_seconds * 64)
        self.draw_penalty = draw_penalty
        # Enemy-crew-lost shaping coefficient; trainers anneal it with
        # `vec_env.set_attr("shaping", x)` (takes effect at the next reset).
        self.shaping = shaping
        self.step_penalty = step_penalty
        self.arena_half = arena_half
        self.rng = random.Random(seed)
        self._opp_obs = None

    def _pick(self, s):
        return s if isinstance(s, str) else self.rng.choice(list(s))

    def reset(self, *, seed=None, options=None):
        if seed is not None:
            self.rng.seed(seed)
        options = options or {}
        msg = {
            "cmd": "reset",
            "ship_a": options.get("ship_a", self._pick(self.ship_a)),
            "ship_b": options.get("ship_b", self._pick(self.ship_b)),
            "seed": options.get("seed", self.rng.getrandbits(32)),
            "opponent": self.opponent,
            "difficulty": options.get("difficulty", self.difficulty),
            "ticks_per_step": self.ticks_per_step,
            "max_ticks": self.max_ticks,
            "step_penalty": self.step_penalty,
            "draw_penalty": self.draw_penalty,
            "shaping": self.shaping,
            "arena_half": self.arena_half,
        }
        r = self.p.request(msg)
        obs = np.asarray(r["obs"], dtype=np.float32)
        self._opp_obs = obs[1]
        return obs[0], r["info"]

    def step(self, action):
        msg = {"cmd": "step", "a": [int(x) for x in np.asarray(action).reshape(-1)[:5]]}
        if self.opponent == "external" and self.opponent_policy is not None:
            msg["b"] = [int(x) for x in np.asarray(self.opponent_policy(self._opp_obs)).reshape(-1)[:5]]
        r = self.p.request(msg)
        obs = np.asarray(r["obs"], dtype=np.float32)
        self._opp_obs = obs[1]
        info = r["info"]
        info["reward_b"] = r["reward"][1]
        return obs[0], float(r["reward"][0]), bool(r["done"]), bool(r["truncated"]), info

    def close(self):
        self.p.close()


def make_vec_env(n: int, seed: int = 0, asynchronous: bool = True, **kwargs) -> gym.vector.VectorEnv:
    """n environments, each in its own train_env process (and, when
    asynchronous, its own Python worker so the simulations run in parallel)."""

    def thunk(i):
        return lambda: StarconEnv(seed=seed * 1000 + i, **kwargs)

    fns = [thunk(i) for i in range(n)]
    if asynchronous and n > 1:
        return gym.vector.AsyncVectorEnv(fns, autoreset_mode=gym.vector.AutoresetMode.SAME_STEP)
    return gym.vector.SyncVectorEnv(fns, autoreset_mode=gym.vector.AutoresetMode.SAME_STEP)
