//! Duel. The ring is a visual cue. Each pass commits to a straight path.
//! All mutable combat data lives inside the rollback snapshot of UltimateState.
use super::*;
use crate::physics::min_image;
use crate::ship::{hostile, Invisible, ShieldActive};

const BEAT: u32 = 64;
const WIND: u32 = 34;
const DASH: u32 = 19;
const REACH: f32 = 132.;
pub(super) const DURATION: f32 = (3 * BEAT) as f32 * DT;

#[derive(Debug, Default, Clone)]
pub(super) struct Duel {
    crew: i32,
    center: Vec2,
    radius: f32,
    origin: Vec2,
    dir: Vec2,
    length: f32,
    struck: Vec<usize>,
}

impl Duel {
    fn lock(&mut self, origin: Vec2, target: Vec2, first: bool) {
        let delta = min_image(target - origin);
        self.origin = origin;
        self.dir = delta.normalize_or(Vec2::Y);
        self.length = (delta.length() + 185.).min(920.);
        self.struck.clear();
        if first {
            self.center = origin + delta * 0.5;
            self.radius = (delta.length() * 0.5 + 243.).max(370.);
        }
    }
    fn travel(&self, t: u32) -> f32 {
        let a = (t.saturating_sub(WIND) as f32 / DASH as f32).min(1.);
        self.length * a * a * (3. - 2. * a)
    }
    fn point(&self, t: u32) -> Vec2 {
        self.origin + self.dir * self.travel(t)
    }
    fn connects(&self, p: Vec2, t: u32) -> bool {
        if !(WIND + 1..=WIND + DASH).contains(&t) {
            return false;
        }
        // Sweep the forward half-disc between consecutive ship positions.
        let v = min_image(p - self.point(t - 1));
        let along = v.dot(self.dir);
        let step = self.travel(t) - self.travel(t - 1);
        along >= 0. && (v - self.dir * along.min(step)).length_squared() <= REACH * REACH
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
    .add_plugins(Material2dPlugin::<Gold>::default())
    .add_systems(Update, draw.after(sync_ultimate_fx));
}

fn tick(
    mut commands: Commands,
    mut state: ResMut<UltimateState>,
    mut ships: Query<(
        &Ship,
        &mut Position,
        &mut Crew,
        Option<&ShieldActive>,
        Has<ColliderDisabled>,
        Has<Invisible>,
    )>,
    mut motion: Query<(&mut Rotation, &mut LinearVelocity)>,
) {
    if state.phase != UltimatePhase::DuelLunges {
        return;
    }
    let Some(owner) = state.player_entity else {
        return;
    };
    let Ok((me, pos, crew, ..)) = ships.get(owner) else {
        return;
    };
    let (slot, start, hp) = (me.player_slot, pos.0, crew.current);
    let n = state.phase_ticks;
    let t = n % BEAT;
    if n == 0 {
        state.duel.crew = hp;
    }
    if hp < state.duel.crew {
        exit_cinematic(&mut state, &mut commands);
        return;
    }
    state.duel.crew = hp;
    let duel = &mut state.duel;
    if t == 0 {
        let aim = ships
            .iter()
            .filter(|(s, _, c, _, off, hidden)| {
                hostile(slot, s.player_slot) && c.current > 0 && !*off && !*hidden
            })
            .min_by_key(|(s, p, ..)| {
                (
                    min_image(p.0 - start).length_squared().to_bits(),
                    s.player_slot,
                    crate::rng::pos_key(p.0),
                )
            })
            .map(|(_, p, ..)| p.0);
        let Some(aim) = aim else {
            exit_cinematic(&mut state, &mut commands);
            return;
        };
        duel.lock(start, aim, n == 0);
    }
    if let Ok((mut rot, mut vel)) = motion.get_mut(owner) {
        *rot = Rotation::radians(duel.dir.to_angle() - std::f32::consts::FRAC_PI_2);
        vel.0 = Vec2::ZERO;
    }
    if let Ok((_, mut pos, ..)) = ships.get_mut(owner) {
        pos.0 = min_image(duel.point(t));
    }
    // All ships in a slot share its single pass hit. Collect slots after
    // damage so query order cannot decide which overlapping hull is struck.
    let mut hits = Vec::new();
    for (s, p, mut c, shield, off, _) in &mut ships {
        if off
            || !hostile(slot, s.player_slot)
            || duel.struck.contains(&s.player_slot)
            || !duel.connects(p.0, t)
        {
            continue;
        }
        let damage = (4. * shield.map_or(1., |s| s.damage_factor.max(0.))).round() as i32;
        c.current = (c.current - damage).max(0);
        hits.push(s.player_slot);
    }
    hits.sort_unstable();
    hits.dedup();
    duel.struck.extend(hits);
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
struct Gold {
    #[uniform(0)]
    ring: Vec4,
    #[uniform(1)]
    blade: Vec4,
    #[uniform(2)]
    path: Vec4,
    #[uniform(3)]
    timing: Vec4,
}
impl Material2d for Gold {
    fn fragment_shader() -> ShaderRef {
        "shaders/duel.wgsl".into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}
#[derive(Default)]
struct Visual {
    layer: Option<(Entity, Handle<Gold>, Entity)>,
    played: std::collections::VecDeque<(Entity, u64, u32)>,
}
fn draw(
    state: Res<UltimateState>,
    clock: Res<UltRenderClock>,
    mut commands: Commands,
    mut fx: Local<Visual>,
    meshes: Res<UltimateMeshes>,
    mut mats: ResMut<Assets<Gold>>,
    assets: Res<AssetServer>,
    camera: Query<&Transform, With<crate::starfield::PrimaryCamera>>,
) {
    if state.phase != UltimatePhase::DuelLunges {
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
                AudioPlayer::<AudioSource>(assets.load("ultimate/schwing.mp3")),
                PlaybackSettings::DESPAWN,
            ));
        }
    }
    let (_, h, _) = fx.layer.get_or_insert_with(|| {
        let h = mats.add(Gold::default());
        let prompt = commands
            .spawn((
                Text::new("HIT GLADIUS TO INTERRUPT"),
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
    let d = &state.duel;
    if let Some(m) = mats.get_mut(&*h) {
        let center = render_pos(d.center, focus);
        let pos = render_pos(d.point(t), focus);
        let time = render_phase_t(&state, &clock) / DT;
        let beat = time - (pass * BEAT) as f32;
        m.ring = Vec4::new(center.x, center.y, d.radius, time);
        m.blade = Vec4::new(pos.x, pos.y, d.dir.x, d.dir.y);
        m.path = Vec4::new(d.travel(t), d.length, REACH, pass as f32);
        m.timing = Vec4::new(
            beat / WIND as f32,
            (beat - WIND as f32) / DASH as f32,
            beat,
            DURATION / DT - time,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn three_passes_commit_and_cross() {
        let mut d = Duel::default();
        let target = Vec2::new(0., 450.);
        let mut p = Vec2::ZERO;
        for pass in 0..3 {
            d.lock(p, target, pass == 0);
            assert!(!(0..=WIND).any(|t| d.connects(target, t)));
            assert!((0..BEAT).any(|t| d.connects(target, t)));
            assert!(!(0..BEAT).any(|t| d.connects(target + Vec2::X * (REACH + 1.), t)));
            p = d.point(BEAT - 1);
        }
    }
    #[test]
    fn lunge_crosses_wrap_seam() {
        let mut d = Duel::default();
        let x = crate::physics::arena_half();
        let target = Vec2::new(-x + 180., 0.);
        d.lock(Vec2::new(x - 180., 0.), target, true);
        assert!((0..BEAT).any(|t| d.connects(target, t)));
    }
}
