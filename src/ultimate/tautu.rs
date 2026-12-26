//! Lightspeed. Commit to a narrow lane, sweep it, then bank on contact.
//! All mutable flight data is part of the rollback-backed UltimateState.
use super::*;
use crate::physics::min_image;
use crate::ship::{hostile, Invisible, ShieldActive};

const PASSES: u32 = 4;
const BEAT: u32 = 50;
const WIND: u32 = 30;
const CROSS: u32 = WIND + 6;
const TURN: u32 = 5;
const WIDTH: f32 = 44.;
pub(super) const DURATION: f32 = (PASSES * BEAT) as f32 * DT;

#[derive(Debug, Default, Clone)]
pub(super) struct Run {
    target: Option<Entity>,
    origin: Vec2,
    dir: Vec2,
    length: f32,
    hit: Option<(u32, Vec2)>,
}
impl Run {
    fn lock(&mut self, start: Vec2, aim: Vec2) {
        let delta = min_image(aim - start);
        self.origin = start;
        self.dir = delta.normalize_or(Vec2::Y);
        self.length = (delta.length() + 92.).min(1150.);
        self.hit = None;
    }
    fn point(&self, t: u32) -> Vec2 {
        let progress = (t.saturating_sub(WIND) as f32 / (CROSS - WIND) as f32).min(1.);
        let out = t.saturating_sub(CROSS).min(TURN) as f32 / TURN as f32;
        let bend = if self.hit.is_some() {
            self.dir.perp() * 258. * out * out
        } else {
            Vec2::ZERO
        };
        self.origin + self.dir * (self.length * progress + out * 193.) + bend
    }
    fn touches(&self, p: Vec2, t: u32) -> bool {
        if self.hit.is_some() || !(WIND + 1..=CROSS).contains(&t) {
            return false;
        }
        // A fast pass can cross an entire ship in one tick.
        let v = min_image(p - self.point(t - 1));
        let step = self.length / (CROSS - WIND) as f32;
        let closest = self.dir * v.dot(self.dir).clamp(0., step);
        (v - closest).length_squared() <= WIDTH * WIDTH
    }
}

impl UltimateState {
    pub(crate) fn turbo_pass(&self) -> u32 {
        if self.phase == UltimatePhase::TurboRun {
            1 + self.phase_ticks / BEAT
        } else {
            0
        }
    }
}
pub(super) fn build(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        tick.after(crate::ship::apply_player_input)
            .after(crate::ship::handle_projectile_hits)
            .after(crate::twl::TwlSimSet)
            .run_if(crate::netcode::role_is_authoritative)
            .run_if(in_state(crate::AppState::InMatch)),
    )
    .add_plugins(Material2dPlugin::<Comet>::default())
    .add_systems(Update, draw.after(sync_ultimate_fx));
}

fn tick(
    mut commands: Commands,
    mut state: ResMut<UltimateState>,
    mut ships: Query<(
        Entity,
        &Ship,
        &mut Position,
        &mut Crew,
        Option<&ShieldActive>,
        Has<ColliderDisabled>,
        Has<Invisible>,
    )>,
    mut motion: Query<(&mut Rotation, &mut LinearVelocity)>,
) {
    if state.phase != UltimatePhase::TurboRun {
        return;
    }
    let Some(owner) = state.player_entity else {
        return;
    };
    let Ok((_, me, pos, ..)) = ships.get(owner) else {
        return;
    };
    let (slot, start) = (me.player_slot, pos.0);
    let n = state.phase_ticks;
    let t = n % BEAT;
    if n == 0 {
        state.comet.target = ships
            .iter()
            .filter(|(_, s, _, c, _, off, hidden)| {
                hostile(slot, s.player_slot) && c.current > 0 && !*off && !*hidden
            })
            .min_by_key(|(_, s, p, ..)| {
                (
                    min_image(p.0 - start).length_squared().to_bits(),
                    s.player_slot,
                    crate::rng::pos_key(p.0),
                )
            })
            .map(|x| x.0);
    }
    let run = &mut state.comet;
    let Some(target) = run.target else {
        exit_cinematic(&mut state, &mut commands);
        return;
    };
    if t == 0 {
        let Ok((_, s, p, c, _, false, false)) = ships.get(target) else {
            exit_cinematic(&mut state, &mut commands);
            return;
        };
        if !hostile(slot, s.player_slot) || c.current <= 0 {
            exit_cinematic(&mut state, &mut commands);
            return;
        }
        run.lock(start, p.0);
    }
    if let Ok((_, s, p, mut c, shield, false, _)) = ships.get_mut(target) {
        if hostile(slot, s.player_slot) && c.current > 0 && run.touches(p.0, t) {
            let dmg = (3. * shield.map_or(1., |s| s.damage_factor.max(0.))).round() as i32;
            c.current = (c.current - dmg).max(0);
            run.hit = Some((t, p.0));
        }
    }
    if let Ok((mut rot, mut vel)) = motion.get_mut(owner) {
        let dir = if t > CROSS && t <= CROSS + TURN {
            run.point(t) - run.point(t - 1)
        } else {
            run.dir
        };
        *rot = Rotation::radians(dir.to_angle() - std::f32::consts::FRAC_PI_2);
        vel.0 = Vec2::ZERO;
    }
    if let Ok((_, _, mut p, ..)) = ships.get_mut(owner) {
        p.0 = min_image(run.point(t));
    }
    if t == BEAT - 1 && run.hit.is_none() {
        exit_cinematic(&mut state, &mut commands);
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Comet {
    #[uniform(0)]
    lane: Vec4,
    #[uniform(1)]
    head: Vec4,
    #[uniform(2)]
    trail: Vec4,
    #[uniform(3)]
    shock: Vec4,
    #[uniform(4)]
    timing: Vec4,
}
impl Material2d for Comet {
    fn fragment_shader() -> ShaderRef {
        "shaders/turbo.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}
#[derive(Default)]
struct Visual {
    layer: Option<(Entity, Handle<Comet>, Entity)>,
    played: std::collections::VecDeque<(Entity, u64, u32)>,
}
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: Local<Visual>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Comet>>,
    assets: Res<AssetServer>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    if state.phase != UltimatePhase::TurboRun {
        if let Some((e, _, label)) = fx.layer.take() {
            commands.entity(e).try_despawn();
            commands.entity(label).try_despawn();
        }
        return;
    }
    let focus = camera.single().ok().map(|c| c.translation.truncate());
    let n = state.phase_ticks;
    let t = n % BEAT;
    let pass = n / BEAT;
    if let Some((ship, start)) = state.key() {
        let key = (ship, start, pass);
        if t >= WIND && !fx.played.contains(&key) {
            fx.played.push_back(key);
            if fx.played.len() > 32 {
                fx.played.pop_front();
            }
            commands.spawn((
                AudioPlayer::<AudioSource>(assets.load("ultimate/sypen_hurl.wav")),
                PlaybackSettings::DESPAWN,
            ));
        }
    }
    let (_, h, _) = fx.layer.get_or_insert_with(|| {
        let h = mats.add(Comet::default());
        let prompt = commands
            .spawn((
                Text::new("DODGE THE STREAK TO BREAK THE CHAIN"),
                Visibility::Hidden, // on-screen instruction text disabled (owner request)
                TextFont {
                    font_size: 18.,
                    ..default()
                },
                TextShadow::default(),
                TextLayout::new_with_justify(Justify::Center),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    bottom: px(8.),
                    ..default()
                },
                GlobalZIndex(2),
            ))
            .id();
        (
            screen::behind_ships(&mut commands, &meshes, h.clone()),
            h,
            prompt,
        )
    });
    let d = &state.comet;
    if let Some(m) = mats.get_mut(&*h) {
        let pos = render_pos(d.point(t), focus);
        let origin = pos + (d.origin - d.point(t));
        let end = origin + d.dir * d.length;
        let a = d.point(t.saturating_sub(2)) - d.point(t);
        let b = d.point(t.saturating_sub(6)) - d.point(t);
        let beat = render_phase_t(&state, &clock) / DT - (pass * BEAT) as f32;
        m.lane = Vec4::new(origin.x, origin.y, d.dir.x, d.dir.y);
        m.head = Vec4::new(pos.x, pos.y, end.x, end.y);
        m.trail = Vec4::new(a.x, a.y, b.x, b.y);
        m.shock = d.hit.map_or(Vec4::ZERO, |(tick, p)| {
            let at = render_pos(p, focus);
            Vec4::new(at.x, at.y, (beat - tick as f32) / 16., 1.)
        });
        m.timing = Vec4::new(
            beat / WIND as f32,
            (beat - WIND as f32) / (BEAT - WIND) as f32,
            WIDTH,
            pass as f32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contact_is_swept_and_cannot_repeat() {
        let mut r = Run::default();
        r.lock(Vec2::ZERO, Vec2::Y * 1000.);
        let p = Vec2::Y * 87.;
        assert!(!r.touches(p, WIND));
        assert!(r.touches(p, WIND + 1));
        assert!(!r.touches(p + Vec2::X * (WIDTH + 1.), WIND + 1));
        r.hit = Some((WIND + 1, p));
        assert!(!r.touches(r.point(WIND + 2), WIND + 2));
        assert!(r.point(BEAT - 1).x.abs() > 250.);
    }
    #[test]
    fn path_crosses_arena_seam_and_stays_straight_on_miss() {
        let x = crate::physics::arena_half();
        let mut r = Run::default();
        let p = Vec2::new(-x + 100., 0.);
        r.lock(Vec2::new(x - 220., 0.), p);
        assert!((0..BEAT).any(|t| r.touches(p, t)));
        assert_eq!(r.point(BEAT - 1).y, 0.);
    }
}
