//! Slylandro hyper combo, drawing only: lightning leaps from the Probe into
//! the asteroids and between them, and the launch cracks the air. (The storm
//! itself is simulated in `ultimate.rs`.)
use super::stage::*;
use super::warp::Kind;
use super::*;

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, draw.after(super::sync_ultimate_fx));
}

#[derive(Default)]
struct Fx {
    pool: Pool,
    cues: Cues,
}

const REACH: f32 = 1000.0;

fn draw(mut stage: Stage, mut fx: Local<Fx>, rocks: Query<(&SlylandroLaunched, &Position)>, ships: Query<&Position, With<Ship>>) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let charging = matches!(phase, UltimatePhase::SlylandroCharging | UltimatePhase::SlylandroPullback);
    let mut lit: Vec<(Vec2, f32)> = rocks
        .iter()
        .map(|(l, p)| (stage.place(p.0), (l.remaining_s / l.total_s).clamp(0.0, 1.0)))
        .collect();
    lit.sort_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.0.y.total_cmp(&b.0.y)));
    let probe = stage.state.player_entity.and_then(|e| ships.get(e).ok()).map(|p| stage.place(p.0));
    if let (true, Some(at), Some(key)) = (charging, probe, stage.state.key()) {
        if fx.cues.first(key, 1) {
            stage.warp.shock(at, 900.0, 0.8, 34.0);
            stage.burst(at, 80, 700.0, &STORM, 3);
        }
        stage.warp.grade(Vec3::new(0.6, 0.78, 1.45), 0.5, 0.5);
        stage.warp.lens(Kind::Swirl, at, 340.0, 0.5, 0.0);
        stage.shake(0.35);
        stage.quad(&mut fx.pool, 0, &STORM, Quad::round(at, 0.6, 240.0, FLARE, 0.6));
        for (i, (r, _)) in lit.iter().enumerate().take(10) {
            stage.quad(&mut fx.pool, 1 + i as u32, &STORM, Quad {
                seed: i as f32,
                ..Quad::between(at, *r, 0.58, 150.0, BOLT, 1.3)
            });
        }
    }
    if phase == UltimatePhase::SlylandroStorm {
        let t = stage.t();
        if let (Some(at), Some(key)) = (probe, stage.state.key()) {
            if fx.cues.first(key, 2) {
                stage.warp.shock(at, 1500.0, 1.0, 58.0);
                stage.light(at, STORM.core, 1000.0, 3.0, 0.25);
                stage.shake(0.7);
                for (i, (r, _)) in lit.iter().enumerate().take(4) {
                    stage.warp.shock(*r, 260.0, 0.5, 18.0);
                    stage.burst(*r, 24, 500.0, &STORM, 40 + i as u32);
                }
            }
        }
        let fade = (1.0 - t / 1.2).max(0.0);
        stage.warp.grade(Vec3::new(0.7, 0.84, 1.35), 0.12 + 0.38 * fade, 0.2 + 0.3 * fade);
        stage.warp.flash(0.2 * (1.0 - t / 0.15).max(0.0));
        stage.warp.split(7.0 * fade);
    }
    // Arcs between neighbouring rocks: each to its nearest, once a pair.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for i in 0..lit.len() {
        let near = (0..lit.len())
            .filter(|j| *j != i)
            .min_by(|a, b| lit[*a].0.distance_squared(lit[i].0).total_cmp(&lit[*b].0.distance_squared(lit[i].0)));
        if let Some(j) = near.filter(|j| lit[*j].0.distance(lit[i].0) < REACH) {
            let pair = (i.min(j), i.max(j));
            if !pairs.contains(&pair) {
                pairs.push(pair);
            }
        }
    }
    for (n, (i, j)) in pairs.iter().enumerate().take(14) {
        let power = lit[*i].1.min(lit[*j].1);
        stage.quad(&mut fx.pool, 40 + n as u32, &STORM, Quad {
            seed: n as f32 + 0.5,
            ..Quad::between(lit[*i].0, lit[*j].0, 0.56, 120.0, BOLT, (power * 5.0).min(1.0))
        });
    }
    for (i, (r, power)) in lit.iter().enumerate().take(16) {
        let k = (power * 5.0).min(1.0);
        stage.quad(&mut fx.pool, 80 + i as u32, &STORM, Quad { seed: i as f32, ..Quad::round(*r, 0.3, 120.0, FLARE, 0.4 * k) });
        if i < 5 {
            stage.warp.lens(Kind::Haze, *r, 90.0, 5.0 * k, 0.0);
        }
    }
    stage.sweep(&mut fx.pool);
}
