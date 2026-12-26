//! Slylandro hyper combo, drawing only: the asteroids glow as the Probe
//! gathers them, then streak away with burning tails, and the launch cracks
//! the air. No lightning: only the rocks hurt, so only the rocks are lit.
//! (The storm itself is simulated in `ultimate.rs`.)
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

fn draw(mut stage: Stage, mut fx: Local<Fx>, rocks: Query<(&SlylandroLaunched, &Position, &LinearVelocity)>, ships: Query<&Position, With<Ship>>) {
    let fx = &mut *fx;
    let phase = stage.state.phase;
    let charging = matches!(phase, UltimatePhase::SlylandroCharging | UltimatePhase::SlylandroPullback);
    let mut lit: Vec<(Vec2, f32, Vec2)> = rocks
        .iter()
        .map(|(l, p, v)| (stage.place(p.0), (l.remaining_s / l.total_s).clamp(0.0, 1.0), v.0))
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
    }
    if phase == UltimatePhase::SlylandroStorm {
        let t = stage.t();
        if let (Some(at), Some(key)) = (probe, stage.state.key()) {
            if fx.cues.first(key, 2) {
                stage.warp.shock(at, 1500.0, 1.0, 58.0);
                stage.light(at, STORM.core, 1000.0, 3.0, 0.25);
                stage.shake(0.7);
                for (i, (r, _, _)) in lit.iter().enumerate().take(4) {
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
    for (i, (r, power, vel)) in lit.iter().enumerate().take(16) {
        let k = (power * 5.0).min(1.0);
        // A burning tail behind each flying rock.
        let tail = (vel.length() * 0.28).min(260.0);
        if tail > 20.0 {
            let fwd = vel.normalize();
            stage.quad(&mut fx.pool, 40 + i as u32, &STORM, Quad {
                seed: i as f32 + 0.5,
                ..Quad::between(*r + fwd * 30.0, *r - fwd * tail, 0.28, 84.0, COMET, 0.8 * k)
            });
        }
        stage.quad(&mut fx.pool, 80 + i as u32, &STORM, Quad { seed: i as f32, ..Quad::round(*r, 0.3, 120.0, FLARE, 0.4 * k) });
        if i < 5 {
            stage.warp.lens(Kind::Haze, *r, 90.0, 5.0 * k, 0.0);
        }
    }
    stage.sweep(&mut fx.pool);
}
