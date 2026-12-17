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
| `kzedr_vs_spael.npz` | `kzedr_vs_spael_a1920_hard` (Ur-Quan vs Spathi builtin on hard at arena 1920; started from the Ur-Quan side of `spael_kzedr_selfplay2` at 2.05M, step counted from that restart) | 2,048,000 | 1920 | 8 | sampled 1.00 @1920; greedy 0.98 @1920 (0.01 timeouts), greedy 0.99 @1200 |

Notes:

* `kzedr_vs_spael.npz` replaced an earlier self-play checkpoint that timed
  out in 19% of games at arena 1920 (greedy 0.81 there); the fine-tuned one
  closes in fast (mean match ~18 s).
* The Spathi policy wins mostly by spamming its homing B.U.T.T. missiles
  (about 30 per match), not by tail-first retreating.

## League checkpoints at runtime (native only)

A league checkpoint is one network for every class. Export it as
`league_<steps>.pol` and either drop it in `assets/ai/league/` (ignored by
git) or point `STARCON_POLICY` at a `.pol` file or a folder of them. The AI
difficulty button then cycles Easy, Medium, Hard, Trained, then
"Trained (league 13.1M)" for each checkpoint, oldest first. With
`STARCON_POLICY` set, the newest checkpoint is selected at startup (pick
Trained to use it). The active checkpoint flies every AI ship; online
matches ignore it and use the embedded policies, since peers don't share
the file. No rebuild is needed to change checkpoints.
