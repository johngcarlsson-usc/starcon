//! Open battle: a fight that is always on. Tap an invite link
//! (`?battle=CODE`) and you are flying; there is no lobby, no start button
//! and nobody to wait for.
//!
//! Everyone starts in a battlefield of their own the moment the lobby server
//! answers. As soon as two battles are linked to each other, the stronger
//! one (more players, then the one that has been here longest) takes the
//! others in: every ship keeps its place, crew and battery, newcomers warp
//! in near the fight, and the match goes on in a new GGRS session. A GGRS
//! session can't change its players, so each arrival or departure is a quick
//! regroup:
//!
//! 1. the battle's host (its first member) offers a [`Plan`] listing the
//!    members in slot order; each checks its links and accepts;
//! 2. the host notes where every ship is ([`Seat`]) and says [`Msg::Enter`];
//! 3. everyone clears the field, forgets old simulation state
//!    (`rollback::restore_pristine`) and rebuilds it from those seats.
//!
//! The host's word is final for step 3, so peers needn't agree beforehand:
//! this also repairs a match that fell out of sync. A player who goes quiet
//! (closed tab, phone locked) is dropped from the battle, carries on alone,
//! and is taken back in when they return. If the host goes, the next member
//! takes over.
//!
//! The host can add an AI ship (a button in the panel, or `&ai=1`), to try
//! things alone or to have one more in the fight. It takes the slot after the
//! players and makes room when a fourth player comes.

use std::sync::{Arc, Mutex};

use avian2d::prelude::{LinearVelocity, Position, Rotation};

use super::*;
use crate::melee::FleetMatch;
use crate::rollnet::{Mux, NetNotice, RollChannel, SessionBroken};
use crate::ship::{Battery, Crew, Ship, ShipCatalog, ShipClass};

/// How long everyone has to answer an offer.
const OFFER_S: f64 = 4.0;
/// How long to leave someone alone who refused or didn't answer.
const SNUB_S: f64 = 4.0;
/// Don't repair a broken session more often than this at first.
const REPAIR_S: f64 = 3.0;
/// Wait at most this long for a hyper combo to finish before regrouping.
const COMBO_WAIT_S: f64 = 12.0;

/// Where a ship is and how it moves.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pos: [f32; 2],
    vel: [f32; 2],
    rot: f32,
}

/// One player's part of the battle, as it is carried over a regroup.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Seat {
    /// Class, crew, battery; None while choosing a ship.
    ship: Option<(u8, i32, i32)>,
    /// None: warp in near the fight.
    place: Option<Place>,
    cursor: u8,
    lost: u16,
    /// Hyper meter (`hypermeter`).
    meter: u16,
}

/// What a player tells the others about the battle they are in.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BattleInfo {
    /// In slot order; the first one is its host.
    members: Vec<PeerId>,
    epoch: u32,
    broken: bool,
    /// Us, as a newcomer elsewhere.
    seat: Seat,
}

#[derive(Resource, Default)]
pub struct Battle {
    /// The invite code; None outside this mode.
    pub code: Option<String>,
    members: Vec<PeerId>,
    epoch: u32,
    since: f64,
    /// Regroups in a row that only repaired the session.
    repairs: u32,
    /// Seats to rebuild the field from at the next match start.
    seats: Vec<Seat>,
    /// Between two sessions of the same battle.
    hopping: bool,
    /// An agreed regroup waiting for the current one to finish.
    queued: Option<(Plan, u32, Vec<Seat>)>,
    next_try: f64,
    snubbed: BTreeMap<PeerId, f64>,
    /// Since when a hyper combo has been holding up a regroup.
    held: Option<f64>,
    /// AI ships in this battle (0 or 1), and their difficulty.
    ai: u8,
    ai_level: u8,
    /// The host wants an AI ship.
    want_ai: bool,
}

impl Battle {
    pub fn active(&self) -> bool {
        self.code.is_some()
    }

    /// AI ships to go with this many players.
    fn ai_for(&self, humans: usize) -> u8 {
        (self.want_ai && humans < MAX_PLAYERS) as u8
    }
}

pub fn active(battle: Res<Battle>) -> bool {
    battle.active()
}

pub fn hopping(battle: Res<Battle>) -> bool {
    battle.hopping
}

pub(super) fn build(app: &mut App) {
    app.init_resource::<Battle>()
        .add_systems(OnEnter(AppState::MainMenu), leave)
        .add_systems(OnEnter(AppState::LobbyOnline), waiting_screen.run_if(active).after(enter_lobby))
        .add_systems(OnEnter(AppState::Resetting), forget_old_state.run_if(active).after(crate::ship::teardown_match))
        .add_systems(
            OnEnter(AppState::InMatch),
            (
                take_seats
                    .after(crate::ship::spawn_match)
                    .after(crate::melee::init_fleet_pools)
                    .before(crate::rollback::scope_off)
                    .before(crate::rollnet::start_session)
                    .run_if(active),
                spawn_panel.run_if(active),
            ),
        )
        .add_systems(OnExit(AppState::InMatch), drop_panel)
        .add_systems(
            Update,
            (open_when_ready.run_if(not(in_state(AppState::LobbyOnline))), tick, back_button, panel_buttons, update_panel)
                .chain()
                .run_if(active),
        );
}

fn leave(mut battle: ResMut<Battle>) {
    if battle.active() {
        *battle = Battle::default();
        show_code(None);
    }
}

fn forget_old_state(world: &mut World) {
    crate::rollback::restore_pristine(world);
}

/// The ships on offer: every Star Control 1 and 2 ship.
fn fleet(catalog: &ShipCatalog) -> Vec<ShipClass> {
    use crate::ship_select::{origin_of, ShipOrigin};
    let of = |o: ShipOrigin| crate::ship::ALL_CLASSES.iter().copied().filter(move |c| origin_of(*c, catalog) == o);
    of(ShipOrigin::Sc1).chain(of(ShipOrigin::Sc2)).collect()
}

/// Every ship as it is now, by slot.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct Field<'w, 's> {
    ships: Query<'w, 's, (&'static Ship, &'static ShipClass, &'static Crew, &'static Battery, &'static Position, &'static Rotation, &'static LinearVelocity)>,
    fleet: Res<'w, FleetMatch>,
    meter: Res<'w, crate::hypermeter::HyperMeter>,
}

impl Field<'_, '_> {
    fn seat(&self, slot: usize) -> Seat {
        let slot = slot.min(3);
        let mut seat = Seat { cursor: self.fleet.cursor[slot] as u8, lost: self.fleet.lost[slot], meter: self.meter.level[slot], ..default() };
        // Clones share a slot: the real ship is the one with the most crew.
        let ship = self.ships.iter().filter(|s| s.0.player_slot == slot && s.2.current > 0).max_by_key(|s| s.2.current);
        if let Some((_, class, crew, batt, pos, rot, vel)) = ship {
            seat.ship = Some((crate::ship::class_to_index(*class), crew.current, batt.current));
            seat.place = Some(Place { pos: pos.0.to_array(), vel: vel.0.to_array(), rot: rot.as_radians() });
        }
        seat
    }
}

/// Which battle takes the other in: more players, then longer here, then id.
fn rank(size: usize, age_ms: u32, head: PeerId) -> (usize, u32, std::cmp::Reverse<PeerId>) {
    (size, age_ms, std::cmp::Reverse(head))
}

#[allow(clippy::too_many_arguments)]
fn tick(
    mut commands: Commands,
    socket: Option<ResMut<MatchboxSocket>>,
    mut lobby: ResMut<Lobby>,
    mut battle: ResMut<Battle>,
    mut log: ResMut<NetLog>,
    time: Res<Time<Real>>,
    state: Res<State<AppState>>,
    mut handoff: netplay::Handoff,
    chan: Option<Res<RollChannel>>,
    broken: Res<SessionBroken>,
    ultimate: Res<crate::ultimate::UltimateState>,
    field: Field,
    catalog: Option<Res<ShipCatalog>>,
    colliders: Res<crate::collider::ShipColliders>,
) {
    let now = time.elapsed_secs_f64();
    let (lobby, battle) = (&mut *lobby, &mut *battle);
    let Some(catalog) = catalog else { return };
    if !matches!(state.get(), AppState::LobbyOnline | AppState::InMatch | AppState::Resetting) || lobby.open_since.is_some() {
        return;
    }
    let Some(mut socket) = socket else { return };
    let ships = fleet(&catalog);

    // The lobby server. While we have company a lost server doesn't matter
    // (the links are direct); alone, come back until it answers.
    let d = diag::snapshot();
    let closed = socket.try_update_peers().is_err();
    if (closed || d.signaling_lost) && battle.members.len() <= 1 {
        if !lobby.failed {
            lobby.failed = true;
            lobby.opened_at = now;
            log.add(now, if d.signaling_up { "Lost the lobby server, rejoining" } else { "Can't reach the lobby server, trying again" });
        } else if now - lobby.opened_at > 1.5 {
            commands.remove_resource::<MatchboxSocket>();
            lobby.reopen(now);
        }
        return;
    }

    // Everyone must build ships from the same collider shapes.
    if !ships.iter().all(|c| colliders.polys.contains_key(c)) {
        return;
    }

    let Some(me) = lobby.my_id.or_else(|| socket.id()) else { return };
    if lobby.my_id.is_none() {
        lobby.my_id = Some(me);
        lobby.id_at = now;
        log.add(now, "In the room");
        let Ok(channel) = socket.take_channel(0) else {
            lobby.reopen(now);
            return;
        };
        let channel = Arc::new(Mutex::new(Mux::new(channel)));
        battle.members = vec![me];
        battle.queued = None;
        if let Some(c) = &chan {
            // Rejoined while flying alone: same battle, new connection.
            commands.insert_resource(RollChannel {
                channel,
                peers: vec![me],
                names: vec![lobby.name.clone()],
                local_handle: 0,
                netsim: c.netsim,
                epoch: c.epoch,
                open: true,
            });
        } else {
            let (canon_arena, steering, ai_level) = handoff.my_rules();
            battle.want_ai = handoff.launch.ai.unwrap_or(0) > 0;
            (battle.ai, battle.ai_level) = (battle.ai_for(1), ai_level);
            let plan = Plan { id: fastrand::u32(..), members: vec![me], mode: MODE_BATTLE, ai: battle.ai, ai_level, canon_arena, steering };
            battle.epoch = 1;
            battle.since = now;
            battle.seats = vec![Seat { meter: handoff.launch.meter * (crate::hypermeter::FULL / 100), ..default() }];
            handoff.begin_battle(&mut commands, channel, true, &plan, 1, vec![lobby.name.clone()], me, ships);
        }
        return;
    }
    sync_links(lobby, &mut log, now, &d);

    // ---- messages
    for (from, msg) in receive(&mut socket) {
        match msg {
            None => hear(lobby, &mut log, now, from, None),
            Some(Msg::Hello(p)) => hear(lobby, &mut log, now, from, Some(&p)),
            Some(Msg::Start(plan)) => {
                let missing =
                    plan.members.iter().find(|m| **m != me && !lobby.remotes.get(m).is_some_and(|r| r.linked && r.hello.is_some())).copied();
                let refuse = if lobby.pending.is_some() || battle.queued.is_some() {
                    "is busy joining".to_string()
                } else if plan.mode != MODE_BATTLE || !plan.members.contains(&me) {
                    "isn't in that battle".to_string()
                } else if let Some(m) = missing {
                    format!("can't reach {}", lobby.name_of(m))
                } else {
                    String::new()
                };
                if refuse.is_empty() {
                    lobby.pending = Some(Pending { plan: plan.clone(), at: now, accepted: Vec::new(), ours: false });
                }
                send(&mut socket, [from], &Msg::Answer { id: plan.id, refuse });
            }
            Some(Msg::Answer { id, refuse }) => {
                let Some(p) = lobby.pending.as_mut().filter(|p| p.ours && p.plan.id == id) else { continue };
                if refuse.is_empty() {
                    if !p.accepted.contains(&from) {
                        p.accepted.push(from);
                    }
                } else {
                    let to = p.plan.members.clone();
                    lobby.pending = None;
                    send(&mut socket, to.into_iter().filter(|m| *m != me), &Msg::Cancel(id));
                    log.add(now, format!("Regroup put off: {} {refuse}", lobby.name_of(from)));
                    if !battle.members.contains(&from) {
                        battle.snubbed.insert(from, now + SNUB_S * 0.5);
                    }
                    battle.next_try = now + 0.3 + fastrand::f64();
                }
            }
            Some(Msg::Enter { id, epoch, seats }) => {
                if lobby.pending.as_ref().is_some_and(|p| !p.ours && p.plan.id == id) {
                    battle.queued = lobby.pending.take().map(|p| (p.plan, epoch, seats));
                }
            }
            Some(Msg::Cancel(id)) => {
                if lobby.pending.as_ref().is_some_and(|p| !p.ours && p.plan.id == id) {
                    lobby.pending = None;
                }
            }
            Some(Msg::Go(_)) => {}
        }
    }

    // ---- our own offer
    if let Some(p) = &lobby.pending {
        let others: Vec<PeerId> = p.plan.members.iter().copied().filter(|m| *m != me).collect();
        if p.ours && others.iter().all(|m| p.accepted.contains(m)) {
            let seats: Vec<Seat> = p
                .plan
                .members
                .iter()
                .map(|m| match battle.members.iter().position(|b| b == m) {
                    Some(slot) => field.seat(slot),
                    None => newcomer(lobby, *m),
                })
                .chain((0..p.plan.ai).map(|k| if k < battle.ai { field.seat(battle.members.len() + k as usize) } else { Seat::default() }))
                .collect();
            let epoch = next_epoch(lobby, battle, &p.plan.members);
            send(&mut socket, others, &Msg::Enter { id: p.plan.id, epoch, seats: seats.clone() });
            battle.queued = lobby.pending.take().map(|p| (p.plan, epoch, seats));
        } else if now - p.at > OFFER_S + if p.ours { 0.0 } else { 2.0 } {
            if p.ours {
                for m in others.iter().filter(|m| !p.accepted.contains(m)) {
                    log.add(now, format!("No answer from {}", lobby.name_of(*m)));
                    battle.snubbed.insert(*m, now + SNUB_S);
                }
                send(&mut socket, others, &Msg::Cancel(p.plan.id));
            }
            lobby.pending = None;
        }
    }

    // ---- enter an agreed battle
    if *state.get() != AppState::InMatch {
        return;
    }
    if let (Some((plan, epoch, seats)), Some(c)) = (battle.queued.take(), &chan) {
        let who = |ids: &[PeerId], not: &[PeerId]| -> Vec<String> {
            ids.iter().filter(|m| **m != me && !not.contains(m)).map(|m| lobby.name_of(*m)).collect()
        };
        let (came, went) = (who(&plan.members, &battle.members), who(&battle.members, &plan.members));
        let same = came.is_empty() && went.is_empty();
        let (ai_moved, ai_tuned) = (plan.ai != battle.ai, plan.ai_level != battle.ai_level);
        battle.repairs = if same && !ai_moved && !ai_tuned { battle.repairs + 1 } else { 0 };
        let news = if !came.is_empty() {
            format!("{} in the battle", came.join(", "))
        } else if !went.is_empty() {
            format!("{} left", went.join(", "))
        } else if ai_moved {
            if plan.ai > 0 { "An AI ship joins the battle" } else { "The AI ship left" }.into()
        } else if ai_tuned && plan.ai > 0 {
            "AI difficulty changed".into()
        } else {
            "Back in sync".into()
        };
        commands.insert_resource(NetNotice::new(&news, now + 3.0));
        let names: Vec<String> = plan.members.iter().map(|m| lobby.name_of(*m)).collect();
        log.add(now, format!("Battle now: {} (epoch {epoch})", names.join(", ")));
        if plan.ai > 0 {
            log.add(now, format!("With an AI ship, difficulty {}", plan.ai_level));
        }
        (battle.ai, battle.ai_level) = (plan.ai, plan.ai_level);
        // Should the host go, whoever takes over keeps the AI ship.
        if plan.members.first() != Some(&me) {
            battle.want_ai = plan.ai > 0;
        }
        battle.members = plan.members.clone();
        battle.epoch = epoch;
        battle.since = now;
        battle.seats = seats;
        battle.hopping = true;
        battle.held = None;
        handoff.begin_battle(&mut commands, c.channel.clone(), false, &plan, epoch, names, me, ships);
        lobby.last_hello = 0.0;
        return;
    }

    // ---- hello
    let greeting = |lobby: &Lobby, battle: &Battle| {
        let slot = battle.members.iter().position(|m| *m == me).unwrap_or(0);
        let mut seat = field.seat(slot);
        seat.place = None;
        let mut hello = lobby.presence(now, true);
        hello.battle = Some(BattleInfo { members: battle.members.clone(), epoch: battle.epoch, broken: broken.0, seat });
        Msg::Hello(hello)
    };
    if now - lobby.last_hello >= HELLO_EVERY_S {
        lobby.last_hello = now;
        let to: Vec<PeerId> = lobby.links().iter().map(|l| l.0).collect();
        let hello = greeting(lobby, battle);
        send(&mut socket, to, &hello);
    }

    // ---- regroup?
    if lobby.pending.is_some() || now < battle.next_try {
        return;
    }
    battle.snubbed.retain(|_, until| now < *until);
    let snubbed = |id: PeerId| battle.snubbed.contains_key(&id);
    let info = |id: PeerId| lobby.remotes.get(&id).and_then(|r| r.hello.as_ref()).and_then(|h| h.battle.as_ref());
    let here = |id: PeerId| lobby.remotes.get(&id).is_some_and(|r| r.linked && now - r.heard_at < QUIET_S) && !snubbed(id);
    let settled = now - battle.since > 3.0;
    let stays: Vec<PeerId> = battle
        .members
        .iter()
        .copied()
        .filter(|m| *m == me || (here(*m) && (!settled || info(*m).is_some_and(|b| b.members.contains(&me)))))
        .collect();
    if stays.first() != Some(&me) {
        return;
    }
    let left = stays.len() < battle.members.len();
    let repair = (broken.0 || stays.iter().any(|m| info(*m).is_some_and(|b| b.broken && b.epoch == battle.epoch)))
        && now - battle.since > REPAIR_S * 2f64.powi(battle.repairs.min(4) as i32);

    let age = |id: PeerId| {
        if id == me {
            return lobby.age_ms(now);
        }
        let r = lobby.remotes.get(&id);
        r.and_then(|r| r.hello.as_ref().map(|h| h.age_ms.saturating_add(((now - r.heard_at) * 1000.0) as u32))).unwrap_or(0)
    };
    let links = |a: PeerId, b: PeerId| {
        lobby.remotes.get(&a).and_then(|r| r.hello.as_ref()).is_some_and(|h| h.links.iter().any(|l| l.0 == b))
    };
    let mine = rank(stays.len(), age(me), me);
    let mut came: Vec<PeerId> = lobby
        .remotes
        .iter()
        .filter(|(id, r)| {
            let id = **id;
            let Some(b) = info(id) else { return false };
            let Some(head) = b.members.first().copied() else { return false };
            !battle.members.contains(&id)
                && here(id)
                && r.hello.as_ref().is_some_and(|h| h.build == BUILD)
                && rank(b.members.len(), age(head), head) < mine
                && stays.iter().all(|m| (*m == me || links(*m, id)) && links(id, *m))
        })
        .map(|(id, _)| *id)
        .collect();
    came.sort_by_key(|id| (std::cmp::Reverse(age(*id)), *id));
    came.truncate(MAX_PLAYERS - stays.len());
    let (canon_arena, steering, ai_level) = handoff.my_rules();
    let ai = battle.ai_for(stays.len() + came.len());
    let ai_changed = ai != battle.ai || (ai > 0 && ai_level != battle.ai_level);
    if !left && !repair && !ai_changed && came.is_empty() {
        battle.held = None;
        // Alone, with a link that won't come up: rejoin the room.
        if battle.members.len() == 1 {
            retry_links(lobby, &mut commands, &mut log, now);
        }
        return;
    }
    // Let a hyper combo play out first.
    if ultimate.active() && !left && !repair {
        let since = *battle.held.get_or_insert(now);
        if now - since < COMBO_WAIT_S {
            return;
        }
    }
    let mut members = stays;
    members.extend(came);
    let plan = Plan { id: fastrand::u32(..), members, mode: MODE_BATTLE, ai, ai_level, canon_arena, steering };
    // They may not have heard from us yet: introduce ourselves first.
    let hello = greeting(lobby, battle);
    send(&mut socket, plan.members.iter().copied().filter(|m| *m != me), &hello);
    send(&mut socket, plan.members.iter().copied().filter(|m| *m != me), &Msg::Start(plan.clone()));
    lobby.pending = Some(Pending { plan, at: now, accepted: Vec::new(), ours: true });
}

/// Somebody else's ship, at full strength.
fn newcomer(lobby: &Lobby, id: PeerId) -> Seat {
    let seat = lobby.remotes.get(&id).and_then(|r| r.hello.as_ref()).and_then(|h| h.battle.as_ref()).map(|b| b.seat.clone());
    let mut seat = seat.unwrap_or_default();
    seat.place = None;
    if let Some(s) = &mut seat.ship {
        (s.1, s.2) = (i32::MAX, i32::MAX);
    }
    seat
}

/// A match number none of these players has used.
fn next_epoch(lobby: &Lobby, battle: &Battle, members: &[PeerId]) -> u32 {
    let theirs = members
        .iter()
        .filter_map(|m| lobby.remotes.get(m)?.hello.as_ref()?.battle.as_ref())
        .map(|b| b.epoch)
        .max();
    battle.epoch.max(theirs.unwrap_or(0)) + 1
}

/// Rebuild the field from the seats (identical on every machine).
#[allow(clippy::too_many_arguments)]
fn take_seats(
    mut commands: Commands,
    mut battle: ResMut<Battle>,
    mut fleet: ResMut<FleetMatch>,
    mut meter: ResMut<crate::hypermeter::HyperMeter>,
    mut rng: ResMut<crate::rng::GameRng>,
    catalog: Res<ShipCatalog>,
    assets: Res<AssetServer>,
    colliders: Res<crate::collider::ShipColliders>,
    planets: Query<&Position, With<crate::ship::Planet>>,
) {
    battle.hopping = false;
    crate::input::clear_pick();
    let planet = planets.iter().next().map(|p| p.0);
    let seats = std::mem::take(&mut battle.seats);
    let mut occupied: Vec<Vec2> = seats.iter().filter_map(|s| s.place).map(|p| Vec2::from(p.pos)).collect();
    for (slot, seat) in seats.iter().enumerate().take(4) {
        fleet.lost[slot] = seat.lost;
        meter.level[slot] = seat.meter;
        fleet.cursor[slot] = (seat.cursor as usize).min(fleet.pool[slot].len().saturating_sub(1));
        let Some((class, crew, batt)) = seat.ship else { continue };
        let (pos, rot, vel) = match seat.place {
            Some(p) => (Vec2::from(p.pos), p.rot, Vec2::from(p.vel)),
            None => {
                let (pos, rot) = crate::melee::near_the_fight(&mut rng, &occupied, planet);
                occupied.push(pos);
                (pos, rot, Vec2::ZERO)
            }
        };
        let class = crate::ship::class_from_index(class);
        let Some(e) = crate::ship::spawn_class(&mut commands, &catalog, &assets, class, pos, rot, slot, &colliders) else {
            continue;
        };
        if slot >= battle.members.len() {
            commands.entity(e).try_insert((crate::ai::AiControlled, crate::ai::AiBrain::default()));
        }
        commands.entity(e).queue(move |mut ship: EntityWorldMut| {
            if let Some(mut c) = ship.get_mut::<Crew>() {
                c.current = crew.clamp(1, c.max.max(1));
            }
            if let Some(mut b) = ship.get_mut::<Battery>() {
                b.current = batt.clamp(0, b.max.max(0));
            }
            if let Some(mut v) = ship.get_mut::<LinearVelocity>() {
                v.0 = vel;
            }
        });
        fleet.choosing[slot] = false;
        fleet.deploying[slot] = true;
    }
}

// --------------------------------------------------------------------- UI

/// Shown for the second or two before the first battlefield.
fn waiting_screen(mut commands: Commands, fonts: Res<th::UiFonts>, battle: Res<Battle>) {
    show_code(battle.code.as_deref());
    commands
        .spawn((
            LobbyUi,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(14.0),
                ..default()
            },
            BackgroundColor(th::SCREEN_BG),
        ))
        .with_children(|root| {
            root.spawn((Text::new("ENTERING THE BATTLE"), fonts.display(24.0), TextColor(th::TEXT)));
            root.spawn((PanelText::Status, Text::new(""), fonts.body(15.0), TextColor(th::TEXT_DIM)));
            th::spawn_text_button(root, &fonts, BackButton, "Back", th::ACCENT, Val::Auto, 38.0, 16.0);
        });
}

#[derive(Component, Clone)]
struct BackButton;

fn back_button(q: Query<&Interaction, (With<BackButton>, Changed<Interaction>)>, mut next: ResMut<NextState<AppState>>) {
    if q.iter().any(|i| *i == Interaction::Pressed) {
        next.set(AppState::MainMenu);
    }
}

#[derive(Component)]
struct Panel;

#[derive(Component, Clone, Copy)]
enum PanelText {
    /// The players here, one line each.
    Player(usize),
    /// Alone: what to do about it. Otherwise who is on the way in.
    Status,
}

#[derive(Component, Clone, Copy)]
enum PanelButton {
    Invite,
    Rename,
    /// Host only: an AI ship comes or goes.
    Ai,
}

/// Top left, under the settings button: who is here, and the invite.
fn spawn_panel(mut commands: Commands, fonts: Res<th::UiFonts>) {
    commands
        .spawn((
            Panel,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(54.0),
                left: Val::Px(12.0),
                max_width: Val::Px(210.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                row_gap: Val::Px(3.0),
                ..default()
            },
        ))
        .with_children(|p| {
            for i in 0..MAX_PLAYERS {
                p.spawn((PanelText::Player(i), Text::new(""), fonts.bold(15.0), TextColor(th::player_color(i)), Node { display: Display::None, ..default() }));
            }
            p.spawn(Node { column_gap: Val::Px(6.0), margin: UiRect::top(Val::Px(4.0)), ..default() }).with_children(|r| {
                th::spawn_text_button(r, &fonts, PanelButton::Invite, "Invite", th::AMBER, Val::Auto, 32.0, 15.0);
                th::spawn_text_button(r, &fonts, PanelButton::Rename, "My name", th::ACCENT, Val::Auto, 32.0, 13.0);
            });
            th::spawn_text_button(p, &fonts, PanelButton::Ai, "Add AI ship", th::ACCENT, Val::Auto, 32.0, 13.0);
            p.spawn((PanelText::Status, Text::new(""), fonts.body(13.0), TextColor(th::TEXT_DIM)));
        });
}

fn drop_panel(mut commands: Commands, q: Query<Entity, With<Panel>>) {
    for e in &q {
        commands.entity(e).try_despawn();
    }
}

fn panel_buttons(
    q: Query<(&Interaction, &PanelButton), Changed<Interaction>>,
    mut battle: ResMut<Battle>,
    mut lobby: ResMut<Lobby>,
    mut log: ResMut<NetLog>,
    mut commands: Commands,
    time: Res<Time<Real>>,
) {
    let now = time.elapsed_secs_f64();
    for (_, b) in q.iter().filter(|(i, _)| **i == Interaction::Pressed) {
        match b {
            PanelButton::Ai => battle.want_ai = !battle.want_ai,
            PanelButton::Invite => {
                if let Some(link) = battle_link(battle.code.as_deref()) {
                    if !share(&link) {
                        commands.insert_resource(NetNotice::new("Link copied", now + 2.0));
                    }
                    log.add(now, format!("Invite: {link}"));
                }
            }
            PanelButton::Rename => {
                if let Some(n) = ask("Your name:", &lobby.name).map(|n| clean_name(&n)).filter(|n| !n.is_empty()) {
                    save_name(&n);
                    lobby.name = n;
                }
            }
        }
    }
}

fn update_panel(
    battle: Res<Battle>,
    lobby: Res<Lobby>,
    fleet: Res<FleetMatch>,
    log: Res<NetLog>,
    time: Res<Time<Real>>,
    settings: Res<crate::settings_menu::SettingsMenuOpen>,
    mut panel: Query<&mut Visibility, With<Panel>>,
    mut texts: Query<(&PanelText, &mut Text, &mut Node)>,
    mut buttons: Query<(&PanelButton, &Children, &mut Node), Without<PanelText>>,
    mut labels: Query<&mut Text, Without<PanelText>>,
) {
    let now = time.elapsed_secs_f64();
    for (_, children, mut node) in buttons.iter_mut().filter(|b| matches!(b.0, PanelButton::Ai)) {
        let host = lobby.my_id.is_some() && battle.members.first() == lobby.my_id.as_ref();
        let show = if host && battle.members.len() < MAX_PLAYERS { Display::Flex } else { Display::None };
        if node.display != show {
            node.display = show;
        }
        let label = if battle.want_ai { "Remove AI ship" } else { "Add AI ship" };
        for c in children.iter() {
            if let Ok(mut t) = labels.get_mut(c) {
                if t.0 != label {
                    t.0 = label.into();
                }
            }
        }
    }
    for mut v in &mut panel {
        v.set_if_neq(if settings.0 { Visibility::Hidden } else { Visibility::Inherited });
    }
    for (kind, mut text, mut node) in &mut texts {
        let t = match *kind {
            PanelText::Player(i) if i >= battle.members.len() && i < battle.members.len() + battle.ai as usize => {
                let lost = fleet.lost[i.min(3)];
                format!("AI: {lost} {} lost", if lost == 1 { "ship" } else { "ships" })
            }
            PanelText::Player(i) => battle.members.get(i).map_or(String::new(), |m| {
                let you = if Some(*m) == lobby.my_id { " (you)" } else { "" };
                let lost = fleet.lost[i.min(3)];
                let ships = if lost == 1 { "ship" } else { "ships" };
                format!("{}{you}: {lost} {ships} lost", lobby.name_of(*m))
            }),
            PanelText::Status if lobby.my_id.is_none() => match log.0.last().filter(|_| lobby.failed) {
                Some(l) => l.1.clone(),
                None if battle.members.is_empty() => "Connecting...".into(),
                None => "Reconnecting...".into(),
            },
            PanelText::Status => {
                let full = battle.members.len() >= MAX_PLAYERS;
                let mut lines: Vec<String> = lobby
                    .remotes
                    .iter()
                    .filter(|(id, _)| !battle.members.contains(id))
                    .map(|(id, r)| {
                        let elsewhere = r.linked && r.hello.as_ref().and_then(|h| h.battle.as_ref()).is_some_and(|b| b.members.len() >= MAX_PLAYERS);
                        let how = if full {
                            "waiting for a free place".to_string()
                        } else if elsewhere {
                            "in a full battle, you're next".to_string()
                        } else {
                            match lobby.status_of(*id, now).0.as_str() {
                                "In a match" | "Ready" => "joining...".to_string(),
                                s => s.to_lowercase(),
                            }
                        };
                        format!("{}: {how}", lobby.name_of(*id))
                    })
                    .collect();
                if lines.is_empty() && battle.members.len() == 1 {
                    lines.push("Nobody else is here yet.".into());
                }
                lines.join("\n")
            }
        };
        let show = if t.is_empty() { Display::None } else { Display::Flex };
        if node.display != show {
            node.display = show;
        }
        if text.0 != t {
            text.0 = t;
        }
    }
}

// ---------------------------------------------------------------- browser

/// The invite link: this page with only the battle code (and, in tests, the
/// signaling server).
#[cfg(target_arch = "wasm32")]
fn battle_link(code: Option<&str>) -> Option<String> {
    let href = web_sys::window()?.location().href().ok()?;
    let base = href.split(['?', '#']).next()?;
    let signal = crate::physics::url_param("signal").map_or(String::new(), |s| format!("&signal={s}"));
    Some(format!("{base}?battle={}{signal}", code?))
}

/// Keep the address bar in step, so copying it or reloading the page comes
/// back to the same battle.
#[cfg(target_arch = "wasm32")]
fn show_code(code: Option<&str>) {
    let f = js_sys::Function::new_with_args(
        "c",
        "const u = new URL(location.href); if (c) u.searchParams.set('battle', c); else u.searchParams.delete('battle'); history.replaceState(null, '', u);",
    );
    let _ = f.call1(&wasm_bindgen::JsValue::NULL, &code.map_or(wasm_bindgen::JsValue::NULL, Into::into));
}

/// On a phone, open its share sheet (true); elsewhere copy the link.
#[cfg(target_arch = "wasm32")]
fn share(link: &str) -> bool {
    let f = js_sys::Function::new_with_args(
        "u",
        "if (!navigator.share || !matchMedia('(pointer: coarse)').matches) return false; navigator.share({ title: 'Starcon', text: 'Fight me in Starcon', url: u }).catch((e) => { if (e.name !== 'AbortError') window.prompt('Copy this link:', u); }); return true;",
    );
    let shared = f.call1(&wasm_bindgen::JsValue::NULL, &link.into()).is_ok_and(|v| v.is_truthy());
    if !shared {
        copy(link);
    }
    shared
}

#[cfg(not(target_arch = "wasm32"))]
fn battle_link(_: Option<&str>) -> Option<String> {
    None
}
#[cfg(not(target_arch = "wasm32"))]
fn show_code(_: Option<&str>) {}
#[cfg(not(target_arch = "wasm32"))]
fn share(link: &str) -> bool {
    copy(link);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battle_systems_have_no_query_conflict() {
        let mut world = World::new();
        let mut sched = Schedule::default();
        sched.add_systems((tick, take_seats, waiting_screen, spawn_panel, panel_buttons, update_panel, back_button));
        let _ = sched.initialize(&mut world);
    }

    #[test]
    fn enter_round_trips() {
        let seat = Seat {
            ship: Some((3, 12, 7)),
            place: Some(Place { pos: [1.5, -2.0], vel: [0.1, 0.2], rot: 0.3 }),
            cursor: 4,
            lost: 2,
            meter: 77,
        };
        match decode(&encode(&Msg::Enter { id: 1, epoch: 9, seats: vec![seat.clone()] })) {
            Some(Msg::Enter { epoch: 9, seats, .. }) => assert_eq!(seats, vec![seat]),
            other => panic!("{other:?}"),
        }
    }
}
