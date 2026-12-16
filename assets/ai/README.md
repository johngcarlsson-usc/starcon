# Trained AI policies

PPO checkpoints from `tools/train/ppo_torch.py`, in the `policy_np.py` `.npz`
format (2x128 tanh MLP + 8-dim ship-class embedding; W stored `[in, out]`;
`obs_mean`/`obs_std` normalise observation entries 0-77, entries 78-79 are the
own/enemy class indices into the embedding; `meta` is JSON). Load with
`policy_np.ActorCritic.load`. See `docs/AI_TRAINING.md`.

All were trained and evaluated with `ticks_per_step` 8 (one decision every 8
sim ticks), a 150 s match cap and draw penalty 0.8, against the builtin AI.
"Greedy" = buttons thresholded at sigmoid > 0.5 (what the game will do);
"sampled" = buttons drawn from the policy (what the training-time evals use).
Every eval is 100 games vs the builtin AI on **hard**.

| file | run | step | arena_half (train) | ticks_per_step | eval win rate |
|---|---|---|---|---|---|
| `spael_vs_kzedr.npz` | `spael_vs_kzedr_hard` (Spathi vs Ur-Quan builtin; medium at arena 1200 to 2.87M, then hard) | 3,276,800 | 1200 | 8 | sampled 1.00 @1200; greedy 1.00 @1200, greedy 1.00 @1920 |
| `arisk_vs_kzedr.npz` | `arisk_vs_kzedr_a1920_hard` (Arilou vs Ur-Quan builtin; medium at arena 1920 to 5.32M, then hard) | 6,144,000 | 1920 | 8 | sampled 0.98 @1920; greedy 1.00 @1920 |
| `kzedr_vs_spael.npz` | `spael_kzedr_selfplay2` (Spathi/Ur-Quan self-play, 30% builtin-AI games on hard, started from the `spael_vs_kzedr` net at 3.69M; step counted from that restart) | 2,048,000 | 1200 | 8 | sampled 0.95 @1200; greedy 0.98 @1200, greedy 0.81 @1920 (0.19 timeouts) |

Notes:

* `kzedr_vs_spael.npz` is a self-play network, so it also flies the Spathi
  (sampled 0.88 vs the hard Ur-Quan AI at 1200), but `spael_vs_kzedr.npz` is
  better for that side.
* At the full-size arena (1920) the Ur-Quan policy sometimes fails to close in
  on the Spathi and runs out the clock (19% timeouts); it was trained at 1200.
* The Spathi policy wins mostly by spamming its homing B.U.T.T. missiles
  (about 30 per match), not by tail-first retreating.
