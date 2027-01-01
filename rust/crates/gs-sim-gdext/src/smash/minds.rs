//! `GSSimCopterMinds`: every stand-in's mind, and the one call a tick that runs them.

use crate::decks::GSSimDecks;
use crate::roster_tick::{field, put};
use crate::sight::{GSSimSightRay, SightQuery};
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_brain::{Aim, AimProfile, View, aim};
use gs_sim_decks::{Bot, Living, Ring, Turn, stick};
use gs_sim_math::{Vec3, clampf, minf, wrapf};
use std::collections::HashMap;

type Obj = Gd<Object>;

const JUMP: i64 = 1;
const WALK: i64 = 8;
const FIRE: i64 = 32;
/// `gs_sim_decks`' answers for a turn.
const TURN_WALK: i32 = 1;
const TURN_JUMP: i32 = 2;
const TURN_RING: i32 = 4;
/// `GSWeaponDef.Fire`.
const SEMI: i64 = 0;
const BURST: i64 = 2;
const CHARGE: i64 = 3;
/// `ScPlayer.EYE_HEIGHT`, and how far under an enemy's eye a shot is laid.
const EYE: f32 = 1.6;
const CHEST: f32 = 0.35;
const KNEE: f32 = 0.5;
/// A sight kept within this is the same engagement, and within `RESUME` a resumed one.
const CONTINUE: f64 = 0.25;
const RESUME: f64 = 1.5;
/// The steps aside tried round cover, in metres.
const ASIDE: [f64; 4] = [3.5, -3.5, 6.0, -6.0];

macro_rules! names {
    ($($name:ident),* $(,)?) => {
        struct Names { $($name: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($name: StringName::from(stringify!($name))),* }
            }
        }
    };
}

names! {
    entity_id, controller, state, health, alive, riding, is_bot, team, standing_on,
    weapons, arsenal, _slots, _current, def, tuning, fire_mode, charge_ticks, ticks_for, max_range,
    position, velocity, yaw, pitch, buttons, apply_command, profile,
    revision, gs_bot_settings,
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn up(v: Vec3, by: f32) -> Vec3 {
    Vec3::new(v.x, v.y + by, v.z)
}

/// A script number, whether it was written as an int or a float.
fn number(of: &Obj, name: &str) -> f64 {
    let value = of.get(&StringName::from(name));
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|whole| whole as f64))
        .unwrap_or(0.0)
}

/// What one `GSBotSettings` says of a stand-in.
#[derive(Clone, Copy)]
struct Skill {
    aim: AimProfile,
    reaction: f64,
    jitter: f64,
    notice: f64,
    error: f64,
    memory: f64,
    fov: f64,
    sight: f64,
    range: f64,
    through_walls: bool,
    stops: f64,
}

impl Skill {
    fn of(p: &Obj) -> Self {
        Self {
            aim: AimProfile {
                prediction: number(p, "prediction"),
                track_lag: number(p, "track_lag"),
                overshoot: number(p, "overshoot"),
                aim_floor: number(p, "aim_floor"),
                aim_settle: number(p, "aim_settle"),
                fire_cone: number(p, "fire_cone"),
                turn_smooth: number(p, "turn_smooth"),
                turn_rate: number(p, "turn_rate"),
                max_range: number(p, "max_range"),
                burst_range: number(p, "burst_range"),
                burst: number(p, "burst"),
                burst_pause: number(p, "burst_pause"),
            },
            reaction: number(p, "reaction"),
            jitter: number(p, "react_jitter"),
            notice: number(p, "notice"),
            error: number(p, "aim_error"),
            memory: number(p, "memory"),
            fov: number(p, "fov"),
            sight: number(p, "sight"),
            range: number(p, "range"),
            through_walls: number(p, "through_walls") > 0.5,
            stops: number(p, "stop_to_shoot"),
        }
    }
}

/// One stand-in between ticks.
struct Mind {
    /// Two, taken in turn: the controller keeps the last one it was given.
    commands: [Obj; 2],
    odd: bool,
    view: View,
    aim: Aim,
    /// Which way round cover it tries first.
    side: f64,
    target: i64,
    seen_at: f64,
    react_at: f64,
    engaged_at: f64,
    first_shot_at: f64,
    first_shot_error: f64,
    trigger: bool,
    charging_since: i64,
}

/// Somebody alive this tick.
struct Person {
    id: String,
    entity: i64,
    controller: Obj,
    at: Vec3,
    velocity: Vec3,
}

/// The gun in a stand-in's hand.
struct Gun {
    arsenal: Obj,
    def: Obj,
    fire: i64,
    /// How far it is worth firing standing, and on the move.
    still: f64,
    moving: f64,
}

/// The numbers of a tick, in the order the script hands them.
#[derive(Clone, Copy, Default)]
struct Clock {
    now: f64,
    dt: f64,
    tick: i64,
    showdown: bool,
    /// The lean a stand-in notices, in radians.
    notice: f64,
    spray: f64,
    /// Beyond this it walks no nearer.
    far: f64,
}

/// The showdown's ground.
#[derive(Clone, Copy, Default)]
struct Middle {
    at: Vec3,
    half: f64,
}

/// The world as one stand-in's turn sees it.
struct Scene<'a> {
    k: &'a Names,
    clock: Clock,
    middle: Middle,
    ray: Option<&'a Gd<GSSimSightRay>>,
    query: SightQuery,
}

/// What an armed stand-in decided.
struct Fight {
    fire: bool,
    walk: Option<Vec3>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCopterMinds {
    #[init(val = Names::new())]
    k: Names,
    minds: HashMap<String, Mind>,
    skills: HashMap<InstanceId, (i64, Skill)>,
    #[init(val = Callable::invalid())]
    factory: Callable,
    pads: Vec<Vec3>,
    ring: [f64; 3],
}

impl Scene<'_> {
    fn clear(&mut self, from: Vec3, to: Vec3) -> bool {
        let Some(ray) = self.ray else {
            return true;
        };
        let conf = ray.bind().conf();
        conf.clear_to(&mut self.query, gv(from), gv(to))
    }

    /// Whether `m` has somebody at `at` in view: in range, in the view cone unless it already
    /// had them, and nothing in the way.
    fn sees(&mut self, m: &Mind, s: &Skill, eye: Vec3, at: Vec3) -> bool {
        if f64::from(eye.distance_to(at)) > s.sight {
            return false;
        }
        let engaged = m.target >= 0 && self.clock.now - m.seen_at <= CONTINUE;
        if !engaged && off_view(m.view, eye, at) > s.fov * 0.5 {
            return false;
        }
        s.through_walls || self.clear(eye, at)
    }

    /// `goal`, or a step aside when a crate stands between.
    fn round_cover(&mut self, side: f64, from: Vec3, goal: Vec3) -> Vec3 {
        let knee = up(from, KNEE);
        if self.clear(knee, up(goal, KNEE)) {
            return goal;
        }
        let flat = Vec3::new(goal.x - from.x, 0.0, goal.z - from.z);
        let length = f64::from(flat.length());
        if length < 0.5 {
            return goal;
        }
        let ahead = flat.normalized();
        let aside = Vec3::new(-ahead.z, 0.0, ahead.x);
        let edge = self.middle.half - 0.8;
        for offset in ASIDE {
            let step = from + ahead.scale(minf(length, 5.0)) + aside.scale(offset * side);
            let off = step - self.middle.at;
            if f64::from(off.x.abs()) > edge || f64::from(off.z.abs()) > edge {
                continue;
            }
            if self.clear(knee, up(step, KNEE)) {
                return step;
            }
        }
        goal
    }

    /// Turns to `enemy`, fires when it may, and says where to walk. `None` with nobody to fight.
    fn fight(
        &mut self,
        m: &mut Mind,
        s: &Skill,
        gun: Option<&Gun>,
        pair: (&Person, Option<&Person>),
        turn: &Turn,
    ) -> Option<Fight> {
        let (me, enemy) = pair;
        let Some(enemy) = enemy else {
            m.aim.release();
            return None;
        };
        let eye = up(me.at, EYE);
        let at = up(up(enemy.at, EYE), -CHEST);
        let distance = f64::from(eye.distance_to(at));
        if distance < 0.01 {
            return Some(Fight {
                fire: false,
                walk: None,
            });
        }
        let still = gun.map_or(f64::INFINITY, |gun| gun.still);
        let sees = self.sees(m, s, eye, at);
        let mut wants = false;
        if sees {
            wants = self.shoot(m, s, eye, (at, enemy));
        } else {
            m.aim.release();
            self.look(m, s, eye, at);
        }
        let closest = f64::from(enemy.at.distance_to(me.at));
        let holds = closest <= minf(s.range, still * 0.6)
            || closest >= self.clock.far
            || (sees && distance <= minf(still, s.aim.max_range) && stops(&me.id, m, s));
        let walking = f64::from(me.velocity.x.hypot(me.velocity.z)) > 1.0;
        let reach = if walking && !holds {
            gun.map_or(f64::INFINITY, |gun| gun.moving)
        } else {
            still
        };
        let fire = self.press(m, gun, wants && distance <= reach);
        if holds {
            return Some(Fight { fire, walk: None });
        }
        let mut goal = turn.goal;
        if turn.flags & TURN_RING != 0 {
            goal = self.round_cover(m.side, me.at, goal);
        }
        let walk = Vec3::new(goal.x - me.at.x, 0.0, goal.z - me.at.z);
        Some(Fight {
            fire,
            walk: (walk != Vec3::default()).then_some(walk),
        })
    }

    /// Follows `mark` with the aim, and whether the trigger would go down.
    fn shoot(&self, m: &mut Mind, s: &Skill, eye: Vec3, mark: (Vec3, &Person)) -> bool {
        let (at, who) = mark;
        let now = self.clock.now;
        let same = m.target == who.entity;
        let gap = now - m.seen_at;
        m.seen_at = now;
        if !(same && gap <= CONTINUE) {
            let resumed = same && gap <= minf(s.memory, RESUME);
            let off = off_view(m.view, eye, at);
            m.target = who.entity;
            m.react_at = m
                .aim
                .engage(resumed, now, off, s.reaction, s.jitter, s.notice, s.error);
            if !resumed {
                m.engaged_at = now;
                m.first_shot_at = f64::NAN;
                m.first_shot_error = f64::NAN;
            }
        }
        let since = m.engaged_at;
        m.aim.track(
            &mut m.view,
            eye,
            at,
            who.velocity,
            now,
            self.clock.dt,
            0.0,
            since,
            None,
            &s.aim,
        );
        m.view.pitch = clampf(m.view.pitch, -89.0, 89.0);
        let distance = f64::from(eye.distance_to(at));
        let fires = m.aim.trigger(&m.view, now, distance, m.react_at, &s.aim);
        if fires && m.first_shot_at.is_nan() {
            m.first_shot_at = now;
            m.first_shot_error = off_view(m.view, eye, at);
        }
        fires
    }

    fn look(&self, m: &mut Mind, s: &Skill, eye: Vec3, at: Vec3) {
        m.aim.look(
            &mut m.view,
            eye,
            at,
            self.clock.dt,
            s.aim.prediction,
            s.aim.turn_smooth,
            s.aim.turn_rate,
        );
        m.view.pitch = clampf(m.view.pitch, -89.0, 89.0);
    }

    /// The button for a gun that is to fire: let go between shots of one that fires once a
    /// press, and held until full on one that charges.
    fn press(&self, m: &mut Mind, gun: Option<&Gun>, wants: bool) -> bool {
        let was = m.trigger;
        let mut down = wants;
        if let Some(gun) = gun {
            match gun.fire {
                SEMI | BURST => down = wants && !was,
                CHARGE => {
                    if wants && !was {
                        m.charging_since = self.clock.tick;
                    } else if was && m.charging_since >= 0 {
                        let mut arsenal = gun.arsenal.clone();
                        let full = arsenal
                            .call(
                                &self.k.ticks_for,
                                &[gun.def.to_variant(), gun.def.get(&self.k.charge_ticks)],
                            )
                            .try_to_relaxed::<i64>()
                            .unwrap_or(0);
                        if self.clock.tick - m.charging_since >= full {
                            down = false;
                        }
                    }
                }
                _ => {}
            }
        }
        m.trigger = down;
        down
    }

    /// The gun `player` holds; `None` with none, which reaches any distance.
    fn gun(&self, player: &Obj) -> Option<Gun> {
        let k = self.k;
        let rig = field::<Obj>(player, &k.weapons)?;
        let arsenal = field::<Obj>(&rig, &k.arsenal)?;
        let slots = field::<AnyDictionary>(&arsenal, &k._slots)?;
        let slot = slots.get(&arsenal.get(&k._current))?.try_to::<Obj>().ok()?;
        let def = field::<Obj>(&slot, &k.def)?;
        let tuning = field::<Obj>(&def, &k.tuning);
        let reach = |moving: bool| {
            let Some(tuning) = &tuning else {
                return f64::INFINITY;
            };
            if tuning.get(&k.max_range).is_nil() {
                return f64::INFINITY;
            }
            let most = number(tuning, "max_range");
            let most = if most > 0.0 { most } else { f64::INFINITY };
            let spread = number(tuning, if moving { "spread_moving" } else { "spread" });
            if spread > 0.01 && number(tuning, "pellets") <= 1.0 {
                minf(most, self.clock.spray / spread.to_radians().tan())
            } else {
                most
            }
        };
        Some(Gun {
            fire: field(&def, &k.fire_mode).unwrap_or(-1),
            still: reach(false),
            moving: reach(true),
            arsenal,
            def,
        })
    }
}

/// How many degrees `at` is off the middle of `view`.
fn off_view(view: View, eye: Vec3, at: Vec3) -> f64 {
    if eye.distance_to(at) <= 0.01 {
        return 0.0;
    }
    f64::from(aim::direction(view.yaw, view.pitch).angle_to(at - eye)).to_degrees()
}

/// Whether it stands still for this fight: drawn once an engagement.
fn stops(id: &str, m: &Mind, s: &Skill) -> bool {
    let key = format!("{id}#{}#{:.4}", m.target, m.engaged_at);
    let roll = GString::from(key.as_str()).hash_u32() & 0xffff;
    f64::from(roll) / 65535.0 < s.stops
}

impl GSSimCopterMinds {
    /// The settings a stand-in plays by: its own, or the game's.
    fn skill(&mut self, player: &Obj, shared: &Obj) -> Option<Skill> {
        let own = player
            .has_meta(&self.k.gs_bot_settings)
            .then(|| {
                player
                    .get_meta(&self.k.gs_bot_settings)
                    .try_to::<Obj>()
                    .ok()
            })
            .flatten();
        let settings = own.as_ref().unwrap_or(shared);
        // The profile first: reading it is what brings a derived one up to date.
        let profile = field::<Obj>(settings, &self.k.profile)?;
        let revision = field::<i64>(settings, &self.k.revision).unwrap_or(0);
        let id = settings.instance_id();
        if let Some((held, skill)) = self.skills.get(&id)
            && *held == revision
        {
            return Some(*skill);
        }
        let skill = Skill::of(&profile);
        self.skills.insert(id, (revision, skill));
        Some(skill)
    }

    /// The mind of `player`, made on its first turn of a round.
    fn wake(&mut self, id: &str, player: &Obj) -> bool {
        if self.minds.contains_key(id) {
            return true;
        }
        let made = self
            .factory
            .call(&[player.to_variant()])
            .try_to::<VarArray>()
            .unwrap_or_default();
        let part = |at: usize| made.get(at).and_then(|v| v.try_to::<Obj>().ok());
        let (Some(first), Some(second)) = (part(0), part(1)) else {
            return false;
        };
        let key = made
            .get(2)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        let even = GString::from(id).hash_u32() % 2 == 0;
        self.minds.insert(
            id.to_owned(),
            Mind {
                commands: [first, second],
                odd: false,
                view: View::default(),
                aim: Aim::new(key),
                side: if even { 1.0 } else { -1.0 },
                target: -1,
                seen_at: f64::NEG_INFINITY,
                react_at: 0.0,
                engaged_at: 0.0,
                first_shot_at: f64::NAN,
                first_shot_error: f64::NAN,
                trigger: false,
                charging_since: -1,
            },
        );
        true
    }

    fn person(&self, id: String, player: &Obj) -> Option<Person> {
        let k = &self.k;
        let controller = field::<Obj>(player, &k.controller)?;
        let state = field::<Obj>(&controller, &k.state)?;
        Some(Person {
            id,
            entity: field(player, &k.entity_id).unwrap_or(0),
            at: v3(crate::fps_state::field(&state, "position")?),
            velocity: v3(crate::fps_state::field(&state, "velocity")?),
            controller,
        })
    }

    fn is_alive(&self, player: &Obj) -> bool {
        field::<Option<Obj>>(player, &self.k.health)
            .flatten()
            .is_none_or(|health| field(&health, &self.k.alive).unwrap_or(false))
    }
}

#[godot_api]
impl GSSimCopterMinds {
    /// `factory(player)` answers `[command, command, aim stream key]`, once a stand-in a round.
    #[func]
    fn made_by(&mut self, factory: Callable) {
        crate::calls::hit("GSSimCopterMinds.made_by");
        self.factory = factory;
    }

    /// A new round: a new aim for everybody.
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimCopterMinds.forget");
        self.minds.clear();
        self.skills.clear();
    }

    /// The showdown's ground: its middle and then each pad's, and half the ring's side, where a
    /// pad begins and where its mouth is.
    #[func]
    pub(crate) fn ground(&mut self, corners: PackedVector3Array, ring: PackedFloat64Array) {
        crate::calls::hit("GSSimCopterMinds.ground");
        self.pads = corners.as_slice().iter().copied().map(v3).collect();
        self.ring = [0, 1, 2].map(|at| ring.get(at).unwrap_or(0.0));
    }

    /// `[target, engaged at, first shot at, its error in degrees]`; empty for nobody known.
    #[func]
    fn aim_of(&self, id: StringName) -> PackedFloat64Array {
        crate::calls::hit("GSSimCopterMinds.aim_of");
        self.minds
            .get(&id.to_string())
            .map(|m| {
                PackedFloat64Array::from(&[
                    m.target as f64,
                    m.engaged_at,
                    m.first_shot_at,
                    m.first_shot_error,
                ])
            })
            .unwrap_or_default()
    }

    /// Every stand-in's turn: walks it, turns it, fires, and hands its controller the command.
    /// `clock` is now, dt, tick, whether this is the showdown, the lean noticed in radians, the
    /// spray and the distance beyond which it holds.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn drive(
        &mut self,
        roster: AnyDictionary,
        sides: AnyDictionary,
        decks: Gd<GSSimDecks>,
        clock: PackedFloat64Array,
        shared: Obj,
        ray: Option<Gd<GSSimSightRay>>,
    ) {
        crate::calls::hit("GSSimCopterMinds.drive");
        let &[now, dt, tick, showdown, notice, spray, far] = clock.as_slice() else {
            return;
        };
        let clock = Clock {
            now,
            dt,
            tick: tick as i64,
            showdown: showdown > 0.5,
            notice,
            spray,
            far,
        };
        let mut people = Vec::new();
        let mut living = Vec::new();
        let mut bots = Vec::new();
        let mut driven = Vec::new();
        for (id, player) in roster.iter_shared() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            if !self.is_alive(&player) {
                continue;
            }
            let Some(person) = self.person(id.stringify().to_string(), &player) else {
                continue;
            };
            living.push(Living {
                at: person.at,
                side: sides
                    .get(&id)
                    .and_then(|side| side.try_to_relaxed::<i32>().ok())
                    .unwrap_or(0),
            });
            let k = &self.k;
            if field(&player, &k.is_bot).unwrap_or(false)
                && !field(&player, &k.riding).unwrap_or(false)
            {
                bots.push(Bot {
                    row: people.len(),
                    team: field(&player, &k.team).unwrap_or(0),
                    deck: field::<i64>(&player, &k.standing_on)
                        .and_then(|deck| usize::try_from(deck).ok()),
                });
                driven.push(player);
            }
            people.push(person);
        }
        if bots.is_empty() {
            return;
        }
        let ring = self
            .pads
            .split_first()
            .filter(|_| clock.showdown)
            .map(|(middle, pads)| {
                Ring::new(*middle, self.ring[0], self.ring[1], self.ring[2], pads)
            });
        let turns = decks
            .bind()
            .turns(&living, &bots, clock.notice, ring.as_ref());
        let middle = Middle {
            at: self.pads.first().copied().unwrap_or_default(),
            half: self.ring[0],
        };
        let mut query = SightQuery::default();
        for ((turn, bot), player) in turns.iter().zip(&bots).zip(&driven) {
            let me = &people[bot.row];
            let Some(skill) = self.skill(player, &shared) else {
                continue;
            };
            if !self.wake(&me.id, player) {
                continue;
            }
            let Some(mut m) = self.minds.remove(&me.id) else {
                continue;
            };
            let mut scene = Scene {
                k: &self.k,
                clock,
                middle,
                ray: ray.as_ref(),
                query: std::mem::take(&mut query),
            };
            let enemy = turn.enemy.and_then(|row| people.get(row));
            scene.turn(&mut m, &skill, player, (me, enemy), turn);
            query = std::mem::take(&mut scene.query);
            self.minds.insert(me.id.clone(), m);
        }
    }
}

impl Scene<'_> {
    /// One stand-in's tick, from what it sees to the command its controller is given.
    fn turn(
        &mut self,
        m: &mut Mind,
        s: &Skill,
        player: &Obj,
        pair: (&Person, Option<&Person>),
        turn: &Turn,
    ) {
        let k = self.k;
        let me = pair.0;
        if let Some(state) = field::<Obj>(&me.controller, &k.state) {
            let yaw = crate::fps_state::field::<f64>(&state, "yaw").unwrap_or(f64::NAN);
            let pitch = field::<f64>(&state, &k.pitch).unwrap_or(f64::NAN);
            if yaw.is_finite() && pitch.is_finite() {
                m.view.yaw = yaw;
                m.view.pitch = pitch;
            }
        }
        let mut buttons = 0;
        if turn.flags & TURN_WALK != 0 {
            buttons |= WALK;
        }
        if turn.flags & TURN_JUMP != 0 {
            buttons |= JUMP;
        }
        let mut walk = turn.walk;
        let armed =
            self.clock.showdown && field::<Option<Obj>>(player, &k.weapons).flatten().is_some();
        let fight = if armed {
            let gun = self.gun(player);
            self.fight(m, s, gun.as_ref(), pair, turn)
        } else {
            None
        };
        match fight {
            Some(fight) => {
                if fight.fire {
                    buttons |= FIRE;
                }
                if let Some(to) = fight.walk {
                    walk = to;
                }
            }
            None if walk != Vec3::default() => {
                let eye = up(me.at, EYE);
                let ahead = Vec3::new(eye.x + walk.x, eye.y, eye.z + walk.z);
                self.look(m, s, eye, ahead);
            }
            None => {}
        }
        let yaw = wrapf(m.view.yaw, -180.0, 180.0);
        let way = stick(yaw, walk);
        m.odd = !m.odd;
        let mut command = m.commands[usize::from(m.odd)].clone();
        put(
            &mut command,
            &StringName::from("move"),
            Vector2::new(way.x, way.y),
        );
        put(&mut command, &k.yaw, yaw);
        put(&mut command, &k.pitch, m.view.pitch);
        put(&mut command, &k.buttons, buttons);
        let mut controller = me.controller.clone();
        controller.call(&k.apply_command, &[command.to_variant()]);
    }
}
