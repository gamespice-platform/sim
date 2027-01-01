//! Wipeout's stand-ins, all of them in one call a tick: gathers everybody, races or fights each
//! living stand-in and writes its command. The racing itself is `race.rs`, in plain values.

use super::race::{Body, Draws, Field, Ground, Press, Rules, Runner, Skill, flat, yaw_of};
use crate::course::GSSimCourseDeck;
use crate::hazards::GSSimHazards;
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_brain::{AimProfile, aim};
use gs_sim_course::{Point, Route};
use gs_sim_math::{Vec3, clampf, rad_to_deg, wrapf};
use std::collections::HashMap;

type Obj = Gd<Object>;

/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;
/// How many columns of the packed state are read here.
const COLUMNS: usize = 31;
/// `WoPlayer.EYE_HEIGHT`.
const EYE: f32 = 1.63;
/// Below the eye by this much is the chest a stand-in aims at.
const CHEST: f32 = 0.35;
/// `GSFpsCommand.BUTTON_USER_0`: fire, or throw.
const FIRE: i64 = 32;
/// `WoGameState.GRAB_REACH`, less the slack a stand-in wants before it grabs.
const GRAB: f64 = 3.5 - 0.6;
/// How near an enemy is before a carried prop is thrown.
const THROW: f64 = 9.0;
/// How far a stand-in with a gun keeps walking in from.
const CLOSE_IN: f64 = 7.0;
/// `GSBotAim.engage`: seen this lately is still the same sight.
const SIGHT_GAP: f64 = 0.25;
/// `GSBotAim.engage`: the longest a target is remembered.
const MEMORY: f64 = 1.5;
/// `run`'s `mode`: nobody moves.
const IDLE: i64 = 0;
/// `run`'s `mode`: a final death.
const FINALE: i64 = 2;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        #[allow(non_snake_case)]
        struct Names { $($n: StringName),* }
        impl Names { fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } } }
    };
}

names!(
    _by_collider,
    _course,
    _f,
    _movers,
    alive,
    all_props,
    apply_command,
    base,
    buttons,
    carried,
    checkpoint,
    controller,
    current_command,
    entity_id,
    falls,
    finished,
    grab,
    health,
    io,
    is_bot,
    node,
    pieces,
    pitch,
    pitch_max,
    pitch_min,
    place,
    pose_delta,
    rate,
    state,
    style,
    team,
    tunables,
    wants_grab,
    watching,
    weapons,
    yaw,
);

struct Keys {
    at: Variant,
    board: Variant,
    bounce: Variant,
    branch: Variant,
    carrier: Variant,
    cols: Variant,
    jump: Variant,
    kind: Variant,
    onward: Variant,
    reach: Variant,
    ride: Variant,
    risky: Variant,
    span: Variant,
    spec: Variant,
    wait: Variant,
    walk: Variant,
}

impl Keys {
    fn new() -> Self {
        let k = |s: &str| GString::from(s).to_variant();
        Self {
            at: k("at"),
            board: k("board"),
            bounce: k("bounce"),
            branch: k("branch"),
            carrier: k("carrier"),
            cols: k("cols"),
            jump: k("jump"),
            kind: k("kind"),
            onward: k("onward"),
            reach: k("reach"),
            ride: k("ride"),
            risky: k("risky"),
            span: k("span"),
            spec: k("spec"),
            wait: k("wait"),
            walk: k("walk"),
        }
    }
}

/// `WoCourseIo.base` before the map's clock has started.
const NO_BASE: i64 = -2_147_483_648;

fn read<T: FromGodot>(d: &AnyDictionary, key: &Variant) -> Option<T> {
    d.get(key)?.try_to_relaxed::<T>().ok()
}

/// A number of a document, whichever of the two number types it was written as.
fn number(d: &AnyDictionary, key: &Variant) -> Option<f64> {
    let v = d.get(key)?;
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
}

/// A script's number, whichever of the two number types it is; 0 for anything else.
fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}

fn flag(d: &AnyDictionary, key: &Variant) -> bool {
    d.get(key).is_some_and(|v| v.booleanize())
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// What a stand-in's sight of a target is worth, besides [AimProfile].
#[derive(Clone, Copy, Default)]
struct Sight {
    reaction: f64,
    jitter: f64,
    notice: f64,
    error: f64,
    memory: f64,
}

/// One player beyond what a race asks of a body.
struct Person {
    id: StringName,
    player: Obj,
    controller: Obj,
    team: i64,
}

/// What is held per player between ticks; a person's is never used.
struct Seat {
    id: StringName,
    aim_key: i64,
    /// Two commands used in turn, so that the one of the tick before is never changed.
    commands: Option<[Obj; 2]>,
    odd: bool,
}

/// What a final death holds that nobody carries, gathered once a tick.
struct Arena {
    guns: Vec<Vec3>,
    toys: Vec<Vec3>,
    teams: Vec<i64>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWipeoutRunners {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Keys::new())]
    keys: Keys,
    /// `GSFpsCommand.move`, whose name is a Rust keyword.
    #[init(val = StringName::from("move"))]
    move_name: StringName,
    /// `(entity_id) -> [command, command, aim stream key]`.
    #[init(val = Callable::invalid())]
    factory: Callable,
    draws: Draws,
    rules: Rules,
    skill: Skill,
    #[init(val = AimProfile { prediction: 0.0, track_lag: 0.0, overshoot: 0.0, aim_floor: 0.0, aim_settle: 0.0, fire_cone: 0.0, turn_smooth: 0.0, turn_rate: 0.0, max_range: 0.0, burst_range: 0.0, burst: 0.0, burst_pause: 0.0 })]
    profile: AimProfile,
    sight: Sight,
    #[init(val = Route::new(Vec::new()))]
    route: Route,
    high: Vec<(Vec3, f64)>,
    seats: Vec<Seat>,
    /// One for each of `seats`.
    runners: Vec<Runner>,
}

impl GSSimWipeoutRunners {
    fn seat(&self, id: &StringName) -> Option<usize> {
        self.seats.iter().position(|s| s.id == *id)
    }

    /// Everybody in the order of `players`, with a seat and a runner at the same place.
    fn gather(&mut self, players: &AnyDictionary, round: i64) -> (Vec<Person>, Vec<Body>) {
        let k = &self.k;
        let mut people = Vec::new();
        let mut bodies = Vec::new();
        for (id, player) in players.iter_shared() {
            let row = (|| {
                let id: StringName = id.try_to_relaxed().ok()?;
                let player: Obj = player.try_to().ok()?;
                let controller: Obj = field(&player, &k.controller)?;
                let state: Obj = field(&controller, &k.state)?;
                let f: PackedFloat64Array =
                    field(&state, &k._f).filter(|f: &PackedFloat64Array| f.len() >= COLUMNS)?;
                let f = f.as_slice();
                let body = Body {
                    at: Vec3::new(f[0] as f32, f[1] as f32, f[2] as f32),
                    velocity: Vec3::new(f[3] as f32, f[4] as f32, f[5] as f32),
                    yaw: f[12],
                    pitch: field(&state, &k.pitch)?,
                    grounded: f[9] as i64 == GROUND,
                    bot: field(&player, &k.is_bot)?,
                    alive: field::<Obj>(&player, &k.health)
                        .is_none_or(|h| field(&h, &k.alive).unwrap_or(true)),
                    watching: field(&player, &k.watching)?,
                    finished: field(&player, &k.finished)?,
                    entity: field(&player, &k.entity_id)?,
                    falls: field(&player, &k.falls)?,
                    ground: Ground::default(),
                };
                let team = field(&player, &k.team)?;
                Some((
                    Person {
                        id,
                        player,
                        controller,
                        team,
                    },
                    body,
                ))
            })();
            if let Some((person, body)) = row {
                people.push(person);
                bodies.push(body);
            }
        }
        self.arrange(&people, &bodies, round);
        (people, bodies)
    }

    /// Keeps the seats in step with the people: the same ones in the same order.
    fn arrange(&mut self, people: &[Person], bodies: &[Body], round: i64) {
        let same = self.seats.len() == people.len()
            && self.seats.iter().zip(people).all(|(s, p)| s.id == p.id);
        if !same {
            let mut old: HashMap<StringName, (Seat, Runner)> = std::mem::take(&mut self.seats)
                .into_iter()
                .zip(std::mem::take(&mut self.runners))
                .map(|(seat, runner)| (seat.id.clone(), (seat, runner)))
                .collect();
            for person in people {
                let (seat, runner) = old.remove(&person.id).unwrap_or_else(|| {
                    let seat = Seat {
                        id: person.id.clone(),
                        aim_key: 0,
                        commands: None,
                        odd: false,
                    };
                    (seat, Runner::new(0))
                });
                self.seats.push(seat);
                self.runners.push(runner);
            }
        }
        for (index, body) in bodies.iter().enumerate() {
            if !body.bot || self.seats[index].commands.is_some() {
                continue;
            }
            let made: Option<AnyArray> =
                self.factory.call(&[body.entity.to_variant()]).try_to().ok();
            let Some((first, second, key)) = made.and_then(|made| {
                Some((
                    made.get(0)?.try_to::<Obj>().ok()?,
                    made.get(1)?.try_to::<Obj>().ok()?,
                    made.get(2)?.try_to::<i64>().ok()?,
                ))
            }) else {
                continue;
            };
            self.seats[index].commands = Some([first, second]);
            self.seats[index].aim_key = key;
            let mut runner = Runner::new(key);
            runner.draw(&self.draws, &self.skill, round, body.entity);
            self.runners[index] = runner;
        }
    }

    /// Fills in what each living stand-in stands on.
    fn footing(
        &self,
        stage: &Obj,
        deck: Option<&Gd<GSSimCourseDeck>>,
        people: &[Person],
        bodies: &mut [Body],
        tick: i64,
    ) -> Option<()> {
        let (k, keys) = (&self.k, &self.keys);
        let by_collider: AnyDictionary = field(stage, &k._by_collider)?;
        let pieces: AnyArray = field(stage, &k.pieces)?;
        let io: Option<Obj> = field(stage, &k.io);
        let movers: Option<AnyDictionary> = io.as_ref().and_then(|io| field(io, &k._movers));
        for (person, body) in people.iter().zip(bodies) {
            if !(body.bot && body.alive && body.grounded) {
                continue;
            }
            let ground = (|| {
                let state: Obj = field(&person.controller, &k.state)?;
                let f: PackedFloat64Array = field(&state, &k._f)?;
                let id = ((f.as_slice()[11] as i64) << 32) | f.as_slice()[10] as i64;
                let found: AnyArray = by_collider.get(id)?.try_to().ok()?;
                let piece = usize::try_from(found.get(0)?.try_to::<i64>().ok()?).ok()?;
                let spec: AnyDictionary = pieces.get(piece)?.try_to().ok()?;
                let kind: GString = read(&spec, &keys.kind)?;
                let world = io.is_some() && kind == "world";
                let mover = world
                    && movers
                        .as_ref()
                        .is_some_and(|movers| movers.contains_key(id));
                let carries = flag(&spec, &keys.carrier) && (!world || mover);
                let carry = if !carries {
                    Vec3::default()
                } else if world {
                    self.ride(io.as_ref()?, movers.as_ref()?, id, body.at, tick)
                        .unwrap_or_default()
                } else {
                    deck.map_or_else(Vec3::default, |deck| {
                        deck.bind().deck.carry(piece, body.at, tick)
                    })
                };
                let cols = if kind == "tiles" {
                    read::<AnyDictionary>(&spec, &keys.spec)
                        .and_then(|spec| number(&spec, &keys.cols))
                        .map_or(0, |cols| cols as i64)
                } else {
                    0
                };
                Some(Ground {
                    piece,
                    sub: found
                        .get(1)
                        .and_then(|sub| sub.try_to_relaxed::<i64>().ok())
                        .unwrap_or(0),
                    cols,
                    turntable: kind == "turntable",
                    carries,
                    carry,
                })
            })();
            body.ground = ground.unwrap_or_default();
        }
        Some(())
    }

    /// How far the map's own mover `collider` takes whoever stands on it at `at` this tick.
    fn ride(
        &self,
        io: &Obj,
        movers: &AnyDictionary,
        collider: i64,
        at: Vec3,
        tick: i64,
    ) -> Option<Vec3> {
        let k = &self.k;
        let base: i64 = field(io, &k.base)?;
        (base != NO_BASE).then_some(())?;
        let rate: i64 = field(io, &k.rate)?;
        let mut mover: Obj = movers.get(collider)?.try_to().ok()?;
        field::<bool>(&mover, &k.alive)?.then_some(())?;
        #[cfg(feature = "movers")]
        let turn = crate::map_movers::ride(&mut mover, tick - base, rate);
        #[cfg(not(feature = "movers"))]
        let turn = {
            let mut pose = |t: i64| {
                mover
                    .call(&k.pose_delta, vslice![t, rate])
                    .try_to::<Transform3D>()
                    .ok()
            };
            pose(tick - base)? * pose(tick - base - 1)?.affine_inverse()
        };
        let from = Vector3::new(at.x, at.y, at.z);
        Some(v3(turn * from - from))
    }

    fn arena(
        &self,
        people: &[Person],
        sides: &AnyDictionary,
        pickups: &AnyDictionary,
        props: Option<Obj>,
    ) -> Arena {
        let guns = pickups
            .values_array()
            .iter_shared()
            .filter_map(|row| read(&row.try_to().ok()?, &self.keys.at).map(v3))
            .collect();
        let toys = props
            .and_then(|mut props| props.call(&self.k.all_props, &[]).try_to::<AnyArray>().ok())
            .map(|all| {
                all.iter_shared()
                    .filter_map(|prop| {
                        let prop: Obj = prop.try_to().ok()?;
                        let node: Gd<Node3D> = field(&prop, &self.k.node)?;
                        let body = node.try_cast::<RigidBody3D>().ok()?;
                        Some(v3(body.get_global_position()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let teams = people
            .iter()
            .map(|p| {
                sides
                    .get(&p.id.to_variant())
                    .and_then(|side| side.try_to_relaxed::<i64>().ok())
                    .unwrap_or(0)
            })
            .collect();
        Arena { guns, toys, teams }
    }

    /// Turns `press` toward `target` as the stand-in's own hand does, and fires when it is on.
    fn aim_at(
        &self,
        runner: &mut Runner,
        me: &Body,
        target: &Body,
        press: &mut Press,
        tick: i64,
        rate: i64,
    ) {
        let eye = me.at + Vec3::new(0.0, EYE, 0.0);
        let point = target.at + Vec3::new(0.0, EYE - CHEST, 0.0);
        let distance = f64::from(eye.distance_to(point));
        if distance < 0.01 {
            return;
        }
        let rate = rate.max(1) as f64;
        let now = tick as f64 / rate;
        let same = runner.target == target.entity;
        let gap = now - runner.seen_at;
        runner.seen_at = now;
        if !(same && gap <= SIGHT_GAP) {
            let s = &self.sight;
            let resumed = same && gap <= s.memory.min(MEMORY);
            let facing = aim::direction(runner.view.yaw, runner.view.pitch);
            let off = rad_to_deg(f64::from(facing.angle_to(point - eye)));
            runner.target = target.entity;
            runner.react_at = runner
                .aim
                .engage(resumed, now, off, s.reaction, s.jitter, s.notice, s.error);
            if !resumed {
                runner.engaged_at = now;
            }
        }
        runner.aim.track(
            &mut runner.view,
            eye,
            point,
            target.velocity,
            now,
            1.0 / rate,
            0.0,
            runner.engaged_at,
            None,
            &self.profile,
        );
        press.yaw = runner.view.yaw;
        press.pitch = clampf(runner.view.pitch, -89.0, 89.0);
        let fire = runner
            .aim
            .trigger(&runner.view, now, distance, runner.react_at, &self.profile);
        press.buttons = if fire {
            press.buttons | FIRE
        } else {
            press.buttons & !FIRE
        };
    }

    /// A final death: shoot, throw, or fetch something to do either with.
    #[allow(clippy::too_many_arguments)]
    fn fight(
        &self,
        index: usize,
        runner: &mut Runner,
        people: &mut [Person],
        bodies: &[Body],
        arena: &Arena,
        mut press: Press,
        tick: i64,
        rate: i64,
    ) -> Press {
        let k = &self.k;
        let me = &bodies[index];
        let mut enemy: Option<(usize, f64)> = None;
        for (other, body) in bodies.iter().enumerate() {
            if other == index
                || !body.alive
                || body.watching
                || arena.teams[other] == people[index].team
            {
                continue;
            }
            let distance = f64::from(body.at.distance_to(me.at));
            if enemy.is_none_or(|(_, best)| distance < best) {
                enemy = Some((other, distance));
            }
        }
        let player = &mut people[index].player;
        if let Some((other, distance)) = enemy {
            if field::<Obj>(player, &k.weapons).is_some() {
                self.aim_at(runner, me, &bodies[other], &mut press, tick, rate);
                if distance > CLOSE_IN {
                    (press.x, press.y) = (0.0, 1.0);
                }
                return press;
            }
            let carrying = field::<Obj>(player, &k.grab)
                .is_some_and(|grab| field::<Obj>(&grab, &k.carried).is_some());
            if carrying {
                self.aim_at(runner, me, &bodies[other], &mut press, tick, rate);
                // Thrown once the aim is on and they are near enough to hit.
                if distance >= THROW {
                    press.buttons &= !FIRE;
                }
                (press.x, press.y) = (0.0, 1.0);
                put(player, &k.wants_grab, false);
                return press;
            }
        }
        // Nothing in hand: the nearest weapon, then the nearest prop, then walk at somebody.
        let nearest = |spots: &[Vec3]| -> Option<(Vec3, f64)> {
            let mut best: Option<(Vec3, f64)> = None;
            for spot in spots {
                let distance = f64::from(spot.distance_to(me.at));
                if best.is_none_or(|(_, nearest)| distance < nearest) {
                    best = Some((*spot, distance));
                }
            }
            best
        };
        let mut target = nearest(&arena.guns).map(|(spot, _)| spot);
        if target.is_none()
            && let Some((spot, distance)) = nearest(&arena.toys)
        {
            if distance < GRAB {
                let look = spot - (me.at + Vec3::new(0.0, EYE, 0.0));
                press.yaw = yaw_of(look);
                let rise = clampf(f64::from(look.normalized().y), -1.0, 1.0);
                press.pitch = clampf(rad_to_deg(rise.asin()), -89.0, 89.0);
                let wants: bool = field(player, &k.wants_grab).unwrap_or(false);
                put(player, &k.wants_grab, !wants);
                return press;
            }
            target = Some(spot);
        }
        if let Some(target) = target.or_else(|| enemy.map(|(other, _)| bodies[other].at)) {
            press.yaw = yaw_of(flat(target - me.at));
            (press.x, press.y) = (0.0, 1.0);
        }
        press
    }

    /// Hands the stand-in at `index` its command (`GSFpsController.apply_command`).
    fn give(&mut self, index: usize, controller: &mut Obj, press: Press) -> Option<()> {
        let seat = &mut self.seats[index];
        seat.odd = !seat.odd;
        let mut command = seat.commands.as_ref()?[usize::from(seat.odd)].clone();
        let k = &self.k;
        let tunables: Obj = field(controller, &k.tunables)?;
        let low: f64 = field(&tunables, &k.pitch_min)?;
        let high: f64 = field(&tunables, &k.pitch_max)?;
        let mut way = Vector2::new(press.x as f32, press.y as f32);
        if !way.is_finite() {
            way = Vector2::ZERO;
        }
        if way.length_squared() > 1.0 {
            way /= way.length();
        }
        let yaw = if press.yaw.is_finite() {
            wrapf(press.yaw, -180.0, 180.0)
        } else {
            0.0
        };
        let pitch = if press.pitch.is_finite() {
            clampf(press.pitch, low, high)
        } else {
            0.0
        };
        put(&mut command, &self.move_name, way);
        put(&mut command, &k.yaw, yaw);
        put(&mut command, &k.pitch, pitch);
        put(&mut command, &k.buttons, press.buttons);
        if field::<Obj>(controller, &k.style).is_some() {
            // A movement style filters the command in its own script.
            crate::controller_turn::give(controller, &command.to_variant());
        } else {
            put(controller, &k.current_command, command);
        }
        Some(())
    }
}

#[godot_api]
impl GSSimWipeoutRunners {
    /// What makes a stand-in's things: `(entity_id) -> [command, command, aim stream key]`.
    #[func]
    fn made_by(&mut self, factory: Callable) {
        crate::calls::hit("GSSimWipeoutRunners.made_by");
        self.factory = factory;
    }

    /// The base keys of the streams `bot_skill`, `bot_fumble`, `bot_rash`, `bot_timing`,
    /// `bot_hop` and `bot_risk`.
    #[func]
    fn drawn_from(&mut self, keys: PackedInt64Array) {
        crate::calls::hit("GSSimWipeoutRunners.drawn_from");
        if let [skill, fumble, rash, timing, hop, risk] = *keys.as_slice() {
            self.draws = Draws {
                skill,
                fumble,
                rash,
                timing,
                hop,
                risk,
            };
        }
    }

    /// The numbers a stand-in races under: `rules` is run speed, walk scale, gravity, jump height,
    /// hop speed, ground brake, tile start and tile margin; `skill` fumble, rash, timing, landing,
    /// hop miss, risk, variety, recover and reaction; `aim` gs-bot's `GSBotProfile` as
    /// [struct@AimProfile] orders it, then reaction, jitter, notice, aim error and memory.
    #[func]
    fn tune(
        &mut self,
        rules: PackedFloat64Array,
        skill: PackedFloat64Array,
        aim: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimWipeoutRunners.tune");
        if let [
            run_speed,
            walk_scale,
            gravity,
            jump_height,
            hop_speed,
            ground_brake,
            tile_start,
            tile_margin,
        ] = *rules.as_slice()
        {
            self.rules = Rules {
                run_speed,
                walk_scale,
                gravity,
                jump_height,
                hop_speed,
                ground_brake,
                tile_start,
                tile_margin,
            };
        }
        if let [
            fumble,
            rash,
            timing,
            landing,
            hop_miss,
            risk,
            variety,
            recover,
            reaction,
        ] = *skill.as_slice()
        {
            self.skill = Skill {
                fumble,
                rash,
                timing,
                landing,
                hop_miss,
                risk,
                variety,
                recover,
                reaction,
            };
        }
        if let [
            prediction,
            track_lag,
            overshoot,
            aim_floor,
            aim_settle,
            fire_cone,
            turn_smooth,
            turn_rate,
            max_range,
            burst_range,
            burst,
            burst_pause,
            reaction,
            jitter,
            notice,
            error,
            memory,
        ] = *aim.as_slice()
        {
            self.profile = AimProfile {
                prediction,
                track_lag,
                overshoot,
                aim_floor,
                aim_settle,
                fire_cone,
                turn_smooth,
                turn_rate,
                max_range,
                burst_range,
                burst,
                burst_pause,
            };
            self.sight = Sight {
                reaction,
                jitter,
                notice,
                error,
                memory,
            };
        }
    }

    /// [method tune] with the numbers read here: the game's configuration, its racer (whose `value(field)` and
    /// `reaction()` are asked, so a script's own answers count) and gs-bot's profile.
    #[func]
    pub(super) fn tune_from(&mut self, config: Gd<Object>, racer: Gd<Object>, aim: Gd<Object>) {
        crate::calls::hit("GSSimWipeoutRunners.tune_from");
        let mut racer = racer;
        let skill = super::bots::skill(&mut racer).unwrap_or_else(|| {
            let mut values: PackedFloat64Array = [
                "fumble", "rash", "timing", "landing", "hop_miss", "risk", "variety", "recover",
            ]
            .iter()
            .map(|name| real(&racer.call("value", &[GString::from(*name).to_variant()])))
            .collect();
            values.push(real(&racer.call("reaction", &[])));
            values
        });
        let of = |from: &Obj, names: &[&str]| -> PackedFloat64Array {
            names.iter().map(|name| real(&from.get(*name))).collect()
        };
        let rules = of(
            &config,
            &[
                "run_speed",
                "walk_speed_scale",
                "gravity",
                "jump_height",
                "bot_hop_speed",
                "bot_ground_brake",
                "bot_tile_start_seconds",
                "bot_tile_margin_seconds",
            ],
        );
        let aim = of(
            &aim,
            &[
                "prediction",
                "track_lag",
                "overshoot",
                "aim_floor",
                "aim_settle",
                "fire_cone",
                "turn_smooth",
                "turn_rate",
                "max_range",
                "burst_range",
                "burst",
                "burst_pause",
                "reaction",
                "react_jitter",
                "notice",
                "aim_error",
                "memory",
            ],
        );
        self.tune(rules, skill, aim);
    }

    /// The course now built: its route points and its high arms (hubs and how far each reaches).
    #[func]
    fn course(&mut self, points: AnyArray, hubs: PackedVector3Array, reach: PackedFloat64Array) {
        crate::calls::hit("GSSimWipeoutRunners.course");
        let keys = &self.keys;
        let points = points
            .iter_shared()
            .filter_map(|point| {
                let p: AnyDictionary = point.try_to().ok()?;
                Some(Point {
                    at: v3(read(&p, &keys.at)?),
                    reach: number(&p, &keys.reach).unwrap_or(1.0),
                    jump: flag(&p, &keys.jump),
                    board: flag(&p, &keys.board),
                    ride: flag(&p, &keys.ride),
                    wait: flag(&p, &keys.wait),
                    walk: flag(&p, &keys.walk),
                    span: number(&p, &keys.span).map_or(1, |span| span as i64),
                    bounce: flag(&p, &keys.bounce),
                    onward: flag(&p, &keys.onward),
                    branch: number(&p, &keys.branch).map_or(0, |branch| branch as i64),
                    risky: flag(&p, &keys.risky),
                })
            })
            .collect();
        self.route = Route::new(points);
        self.high = hubs
            .as_slice()
            .iter()
            .map(|hub| v3(*hub))
            .zip(reach.as_slice().iter().copied())
            .collect();
    }

    /// Drives every living stand-in for one tick. `mode` is 0 while nobody moves, 1 on a course
    /// and 2 in a final death. Answers the ones on a course that has no route, whose command is
    /// still to be steered through the map's own navigation.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run(
        &mut self,
        players: AnyDictionary,
        stage: Option<Gd<Object>>,
        deck: Option<Gd<GSSimCourseDeck>>,
        hazards: Option<Gd<GSSimHazards>>,
        sides: AnyDictionary,
        pickups: AnyDictionary,
        props: Option<Gd<Object>>,
        tick: i64,
        rate: i64,
        round: i64,
        mode: i64,
    ) -> Array<Gd<Object>> {
        crate::calls::hit("GSSimWipeoutRunners.run");
        let mut unrouted = Array::new();
        let (mut people, mut bodies) = self.gather(&players, round);
        if !bodies.iter().any(|body| body.bot && body.alive) {
            return unrouted;
        }
        let stage = stage.filter(|_| mode != IDLE);
        let on_course = stage
            .as_ref()
            .is_some_and(|stage| field(stage, &self.k._course).unwrap_or(false));
        if on_course && !self.route.is_empty() {
            let _ = self.footing(
                stage.as_ref().unwrap(),
                deck.as_ref(),
                &people,
                &mut bodies,
                tick,
            );
        }
        let arena = (mode == FINALE).then(|| self.arena(&people, &sides, &pickups, props));
        let mut runners = std::mem::take(&mut self.runners);
        let mut presses: Vec<(usize, Press)> = Vec::new();
        {
            // Plain values from here to the end of the block: no script runs while these are held.
            let deck = deck.as_ref().map(|deck| deck.bind());
            let hazards = hazards.as_ref().map(|hazards| hazards.bind());
            let race = Field {
                rules: self.rules,
                skill: self.skill,
                draws: self.draws,
                route: &self.route,
                deck: deck.as_ref().map(|deck| &deck.deck),
                hazards: hazards.as_ref().map(|hazards| &hazards.table),
                high: &self.high,
                tick,
                rate,
                round,
                bodies: &bodies,
            };
            for (index, body) in bodies.iter().enumerate() {
                if !(body.bot && body.alive) {
                    continue;
                }
                let view = &mut runners[index].view;
                if !body.yaw.is_nan() {
                    view.yaw = body.yaw;
                    view.pitch = if body.pitch.is_nan() { 0.0 } else { body.pitch };
                }
                let mut press = Press {
                    yaw: body.yaw,
                    pitch: body.pitch,
                    ..Press::default()
                };
                if mode != IDLE && !body.watching && on_course && !body.finished {
                    if race.route.is_empty() {
                        unrouted.push(&people[index].player);
                    } else {
                        press = race.run(index, &mut runners, press);
                    }
                }
                presses.push((index, press));
            }
        }
        for (index, mut press) in presses {
            let body = &bodies[index];
            let racing = on_course && !body.finished;
            if let Some(arena) = arena.as_ref().filter(|_| !racing && !body.watching) {
                press = self.fight(
                    index,
                    &mut runners[index],
                    &mut people,
                    &bodies,
                    arena,
                    press,
                    tick,
                    rate,
                );
            }
            let _ = self.give(index, &mut people[index].controller, press);
        }
        self.runners = runners;
        unrouted
    }

    /// Aims the stand-in `id` at `target` once from `command`'s view and writes the turn and the
    /// trigger into `command`: what a suite asks of one hand on its own.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn aim_once(
        &mut self,
        players: AnyDictionary,
        id: StringName,
        target: StringName,
        mut command: Gd<Object>,
        tick: i64,
        rate: i64,
        round: i64,
    ) -> bool {
        crate::calls::hit("GSSimWipeoutRunners.aim_once");
        let (people, bodies) = self.gather(&players, round);
        let find = |id: &StringName| people.iter().position(|p| p.id == *id);
        let (Some(me), Some(other)) = (find(&id), find(&target)) else {
            return false;
        };
        let k = &self.k;
        let (Some(yaw), Some(pitch), Some(buttons)) = (
            field::<f64>(&command, &k.yaw),
            field::<f64>(&command, &k.pitch),
            field::<i64>(&command, &k.buttons),
        ) else {
            return false;
        };
        let mut press = Press {
            yaw,
            pitch,
            buttons,
            ..Press::default()
        };
        let mut runner = self.runners[me].clone();
        (runner.view.yaw, runner.view.pitch) = (yaw, pitch);
        self.aim_at(
            &mut runner,
            &bodies[me],
            &bodies[other],
            &mut press,
            tick,
            rate,
        );
        put(&mut command, &k.yaw, press.yaw);
        put(&mut command, &k.pitch, press.pitch);
        put(&mut command, &k.buttons, press.buttons);
        self.runners[me] = runner;
        true
    }

    /// The stand-in `id` fell and stands at `at` again: picks its way up there and gets up.
    #[func]
    fn fell(&mut self, id: StringName, at: Vector3, tick: i64, rate: i64) {
        crate::calls::hit("GSSimWipeoutRunners.fell");
        if let Some(index) = self.seat(&id) {
            self.runners[index].fell(&self.route, v3(at), tick, rate, self.skill.recover);
        }
    }

    /// The course put the stand-in `id` down at `at`.
    #[func]
    pub(super) fn sent(&mut self, id: StringName, at: Vector3) {
        crate::calls::hit("GSSimWipeoutRunners.sent");
        if let Some(index) = self.seat(&id) {
            self.runners[index].put_at(&self.route, v3(at));
        }
    }

    /// The stand-in `id` starts a course afresh, with new draws; its commands are kept.
    #[func]
    fn restart(&mut self, id: StringName, entity: i64, round: i64) {
        crate::calls::hit("GSSimWipeoutRunners.restart");
        if let Some(index) = self.seat(&id) {
            let mut runner = Runner::new(self.seats[index].aim_key);
            runner.draw(&self.draws, &self.skill, round, entity);
            self.runners[index] = runner;
        }
    }

    /// The player `id` has left.
    #[func]
    fn forget(&mut self, id: StringName) {
        crate::calls::hit("GSSimWipeoutRunners.forget");
        if let Some(index) = self.seat(&id) {
            self.seats.remove(index);
            self.runners.remove(index);
        }
    }

    /// Everybody still racing or home, in race order: the finished by place, then by checkpoint,
    /// then by how far along the route they are.
    #[func]
    pub(crate) fn race_order(&self, players: AnyDictionary) -> Array<StringName> {
        crate::calls::hit("GSSimWipeoutRunners.race_order");
        let k = &self.k;
        let mut order: Vec<(f64, String, StringName)> = players
            .iter_shared()
            .filter_map(|(id, player)| {
                let id: StringName = id.try_to_relaxed().ok()?;
                let player: Obj = player.try_to().ok()?;
                (!field::<bool>(&player, &k.watching)?).then_some(())?;
                let key = if field(&player, &k.finished)? {
                    1.0e9 - field::<i64>(&player, &k.place)? as f64
                } else {
                    let controller: Obj = field(&player, &k.controller)?;
                    let state: Obj = field(&controller, &k.state)?;
                    let f: PackedFloat64Array = field(&state, &k._f)?;
                    let f = f.as_slice();
                    let at = Vec3::new(*f.first()? as f32, *f.get(1)? as f32, *f.get(2)? as f32);
                    (field::<i64>(&player, &k.checkpoint)? + 1) as f64 * 1.0e5
                        + self.route.along(at)
                };
                Some((key, id.to_string(), id))
            })
            .collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        order.into_iter().map(|(_, _, id)| id).collect()
    }

    /// The route point the stand-in `id` heads for, -1 for nobody.
    #[func]
    fn route_of(&self, id: StringName) -> i64 {
        self.seat(&id).map_or(-1, |index| self.runners[index].route)
    }

    /// How many ticks the stand-in `id` has waited where it stands.
    #[func]
    fn wait_of(&self, id: StringName) -> i64 {
        self.seat(&id).map_or(0, |index| self.runners[index].wait)
    }

    /// The share of the preset's mistakes the stand-in `id` makes this round.
    #[func]
    fn factor_of(&self, id: StringName) -> f64 {
        self.seat(&id)
            .map_or(1.0, |index| self.runners[index].factor)
    }
}
