//! `GSSimDeathrunDrive`: what every stand-in presses in a tick. Runners follow the document's route, activators walk to
//! the trap the others are about to reach and press it; whoever is at the end shoots another finisher ([`fight`]).

use super::fight::{self, Finisher, Hand, Hands};
use super::{ACTIVATORS, MODE, Names, Obj, RUNNERS, VELOCITY, side_of, vec_of};
use crate::deathrun_walk::Rays;
use crate::roster_tick::{field, put};
use crate::traps::{GSSimTraps, v3};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_deathrun::{
    Activators, Body, Bots, Order, Point, Round, Rules, Runner, Step, Trap, Walkway, World,
};
use gs_sim_math::{Vec3, clampf, wrapf};
use std::collections::HashMap;

#[path = "drive_begin.rs"]
mod begin;

/// `GSFpsCommand.BUTTON_*`.
const JUMP: i64 = 1;
const CROUCH: i64 = 2;
const WALK: i64 = 8;
const FIRE: i64 = 32;

/// `DrBotTable.When`.
const STANDING: i64 = 0;
const COUNTDOWN: i64 = 1;

/// `DrBotTable.Own`: who the world's script steers itself.
const OWN_RUNNERS: i64 = 1;
const OWN_ACTIVATORS: i64 = 2;
const OWN_FIGHTS: i64 = 4;

struct Extra {
    is_bot: StringName,
    pitch_min: StringName,
    pitch_max: StringName,
    style: StringName,
    apply_command: StringName,
    current_command: StringName,
    movement: StringName,
    yaw: StringName,
    pitch: StringName,
    buttons: StringName,
    team: StringName,
}

impl Extra {
    fn new() -> Self {
        let n = |s: &str| StringName::from(s);
        Self {
            is_bot: n("is_bot"),
            pitch_min: n("pitch_min"),
            pitch_max: n("pitch_max"),
            style: n("style"),
            apply_command: n("apply_command"),
            current_command: n("current_command"),
            movement: n("move"),
            yaw: n("yaw"),
            pitch: n("pitch"),
            buttons: n("buttons"),
            team: n("team"),
        }
    }
}

/// What everybody steered on one tick shares.
#[derive(Default)]
struct Shared {
    rules: Option<Rules>,
    button_reach: f64,
    delay: i64,
    fired: Vec<i32>,
    runners: Vec<(Vec3, i32)>,
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
}

impl Shared {
    fn round(&self, countdown: bool) -> Option<Round<'_>> {
        let rules = self.rules.as_ref()?;
        Some(Round {
            tick: rules.tick,
            rate: rules.tick_rate,
            countdown,
            run_speed: rules.run_speed,
            button_reach: self.button_reach,
            delay: self.delay,
            fired: &self.fired,
            runners: &self.runners,
        })
    }
}

/// What one stand-in presses.
#[derive(Clone, Copy)]
struct Press {
    yaw: f64,
    pitch: f64,
    forward: f64,
    side: f64,
    buttons: i64,
}

/// Two commands used in turn, so that the one of the tick before is never changed.
struct Pair {
    commands: [Obj; 2],
    odd: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeathrunDrive {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Extra::new())]
    x: Extra,
    bots: Bots,
    activators: Activators,
    /// The route point every stand-in runner is heading for.
    goals: HashMap<i64, i64>,
    pairs: HashMap<i64, Pair>,
    shared: Shared,
    hands: Hands,
    #[init(val = Callable::invalid())]
    keys: Callable,
    #[init(val = Callable::invalid())]
    factory: Callable,
    #[init(val = Callable::invalid())]
    fumbles: Callable,
    /// The world's random manager, its round and the chance in a hundred that a runner misses a jump.
    chance: Option<(Obj, i64, f64)>,
    #[init(val = PhysicsRayQueryParameters3D::new_gd())]
    ray: Gd<PhysicsRayQueryParameters3D>,
}

#[godot_api]
impl GSSimDeathrunDrive {
    /// `factory()` answers two fresh commands, asked once a stand-in; `fumbles(player, route point)`, when a game's script
    /// has one, whether a runner misses the jump it is about to take, asked only at a take-off: without it that is
    /// drawn here, fixed per stand-in, route point and round. Neither may call back into this object.
    #[func]
    fn made_by(&mut self, factory: Callable, fumbles: Callable) {
        crate::calls::hit("GSSimDeathrunDrive.made_by");
        self.factory = factory;
        self.fumbles = fumbles;
    }

    /// `keys(seed)` answers the key of a new aim's random stream. It may not call back into this object.
    #[func]
    fn aim_keys(&mut self, keys: Callable) {
        crate::calls::hit("GSSimDeathrunDrive.aim_keys");
        self.keys = keys;
    }

    /// The difficulty the stand-ins at the end aim on: GSBotAim's twelve aim fields, then memory, reaction,
    /// react_jitter, notice, aim_error and the eye's height. `round` seeds the aims made from now on.
    #[func]
    fn set_fight(&mut self, profile: PackedFloat64Array, round: i64) {
        crate::calls::hit("GSSimDeathrunDrive.set_fight");
        self.hands.profile = profile.to_vec();
        self.hands.round = round;
    }

    /// Writes `player`'s view and trigger on `enemy` at tick `tick` into `command`, for a world that runs
    /// the fight itself.
    #[func]
    fn aim_one(&mut self, player: Obj, command: Obj, enemy: Obj, tick: i64, rate: i64) {
        crate::calls::hit("GSSimDeathrunDrive.aim_one");
        let (Some(values), Some(enemy)) = (self.k.values(&player), self.finisher(&enemy, 0)) else {
            return;
        };
        let (Some(yaw), Some(pitch)) =
            (field(&command, &self.x.yaw), field(&command, &self.x.pitch))
        else {
            return;
        };
        let feet = vec_of(values.as_slice());
        let entity = self.k.entity(&player);
        let Some((yaw, pitch, fire)) = self.shoot(entity, (yaw, pitch), feet, &enemy, tick, rate)
        else {
            return;
        };
        let mut command = command;
        let buttons: i64 = field(&command, &self.x.buttons).unwrap_or(0);
        let buttons = if fire {
            buttons | FIRE
        } else {
            buttons & !FIRE
        };
        put(&mut command, &self.x.yaw, yaw);
        put(&mut command, &self.x.pitch, pitch);
        put(&mut command, &self.x.buttons, buttons);
    }

    /// Writes into `command` how `player` closes with `enemy` on second `second` of the round.
    #[func]
    fn close_one(&mut self, player: Obj, command: Obj, enemy: Obj, second: i64) {
        crate::calls::hit("GSSimDeathrunDrive.close_one");
        let (Some(values), Some(other)) = (self.k.values(&player), self.k.values(&enemy)) else {
            return;
        };
        let apart = vec_of(other.as_slice()).distance_to(vec_of(values.as_slice()));
        let (forward, side) = fight::close(apart, second);
        let mut command = command;
        put(
            &mut command,
            &self.x.movement,
            Vector2::new(side as f32, forward as f32),
        );
    }

    /// Forgets the route.
    #[func]
    fn clear_route(&mut self) {
        crate::calls::hit("GSSimDeathrunDrive.clear_route");
        self.bots = Bots::default();
    }

    /// Adds the next point of the route: `flags` is walk 1, crouch 2, a landing to jump to 4.
    #[func]
    fn add_point(&mut self, at: Vector3, reach: f64, flags: i64) {
        crate::calls::hit("GSSimDeathrunDrive.add_point");
        self.bots.route.push(Point {
            at: v3(at),
            reach,
            walk: flags & 1 != 0,
            crouch: flags & 2 != 0,
            jump: flags & 4 != 0,
        });
    }

    /// The course as activators use it: the walkway's points and how near counts as reached; per trap its button,
    /// the point it is pressed from (-1: none), its zone (corner and size, two entries), how far along the route the
    /// zone begins, whether the route touches it, and its cooldown and duration in seconds (two entries).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn set_course(
        &mut self,
        points: PackedVector3Array,
        reach: PackedFloat64Array,
        buttons: PackedVector3Array,
        stops: PackedInt32Array,
        zones: PackedVector3Array,
        progress: PackedInt32Array,
        touches: PackedByteArray,
        seconds: PackedFloat64Array,
        route: Option<Gd<GSSimTraps>>,
    ) {
        crate::calls::hit("GSSimDeathrunDrive.set_course");
        let route = route.as_ref().map(|r| r.bind());
        let traps = zones
            .as_slice()
            .as_chunks::<2>()
            .0
            .iter()
            .zip(seconds.as_slice().as_chunks::<2>().0.iter())
            .zip(progress.as_slice().iter().zip(touches.as_slice()))
            .map(|((zone, seconds), (&progress, &touches))| {
                let zone = (v3(zone[0]), v3(zone[1]));
                let centre = zone.0 + zone.1.scale(0.5);
                Trap {
                    zone,
                    along: route.as_ref().map_or(0, |r| r.course.progress(centre)),
                    progress: i64::from(progress),
                    touches: touches != 0,
                    cooldown: seconds[0],
                    duration: seconds[1],
                }
            })
            .collect();
        let walkway = Walkway::new(
            points.as_slice().iter().map(|&p| v3(p)).collect(),
            buttons.as_slice().iter().map(|&p| v3(p)).collect(),
            stops.as_slice().iter().map(|&s| i64::from(s)).collect(),
        );
        self.activators
            .set_course(walkway, reach.as_slice().to_vec(), traps);
    }

    /// Takes the tick everybody is steered on: `clock` is the tick, the tick rate and how many ticks somebody stands
    /// in a trap before it is pressed; `rules` run speed, gravity, jump height, air acceleration and the button reach;
    /// `fired` the tick each trap was last pressed on. Rays are cast in `space` on `mask`; without a space nothing is
    /// in the way and there is floor everywhere.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn begin(
        &mut self,
        players: AnyDictionary,
        sides: AnyDictionary,
        route: Option<Gd<GSSimTraps>>,
        fired: PackedInt32Array,
        clock: Vector3i,
        rules: PackedFloat64Array,
        mask: i64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
    ) {
        crate::calls::hit("GSSimDeathrunDrive.begin");
        self.shared.rules = None;
        let &[
            run_speed,
            gravity,
            jump_height,
            air_accelerate,
            button_reach,
        ] = rules.as_slice()
        else {
            return;
        };
        self.ray.set_collision_mask(mask as u32);
        self.shared.rules = Some(Rules {
            tick: i64::from(clock.x),
            tick_rate: i64::from(clock.y),
            run_speed,
            gravity,
            jump_height,
            air_accelerate,
        });
        self.shared.button_reach = button_reach;
        self.shared.delay = i64::from(clock.z);
        self.shared.fired = fired.to_vec();
        self.shared.space = space;
        self.shared.runners.clear();

        let mut asked = false;
        for (id, player) in players.iter_shared() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            if !self.k.plays(&player) {
                continue;
            }
            let side = side_of(&sides, &id);
            asked = asked || (side == ACTIVATORS && self.is_bot(&player));
            if side != RUNNERS || self.k.at_end(&player) {
                continue;
            }
            if let Some(values) = self.k.values(&player) {
                self.shared.runners.push((vec_of(values.as_slice()), 0));
            }
        }
        // Only an activator asks how far along they are.
        match route {
            Some(route) if asked => {
                let route = route.bind();
                for (feet, along) in &mut self.shared.runners {
                    *along = route.course.progress(*feet);
                }
            }
            _ => self.shared.runners.clear(),
        }
    }

    /// Steers every stand-in of `players` on the tick [`Self::begin`] took and gives each its command. `when` is 0
    /// while nobody moves, 1 in the countdown, 2 in the round; `own` what the script steers itself (runners 1,
    /// activators 2, the fight at the end 4). Answers the seats (places in `players`) left to the script.
    #[func]
    pub(crate) fn drive(
        &mut self,
        players: AnyDictionary,
        sides: AnyDictionary,
        when: i64,
        own: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimDeathrunDrive.drive");
        let mut left = PackedInt32Array::new();
        // Asked for only once somebody is at the end.
        let mut finishers: Option<Vec<Finisher>> = None;
        for (seat, (id, player)) in players.iter_shared().enumerate() {
            let Ok(mut player) = player.try_to::<Obj>() else {
                continue;
            };
            if !self.is_bot(&player) || !self.k.plays(&player) {
                continue;
            }
            let activates = side_of(&sides, &id) == ACTIVATORS;
            let stands = when == STANDING || (when == COUNTDOWN && !activates);
            let mine = if activates {
                OWN_ACTIVATORS
            } else {
                OWN_RUNNERS
            };
            let fights = !stands && when != COUNTDOWN && self.k.at_end(&player);
            let scripted = if fights { OWN_FIGHTS } else { mine };
            if !stands && own & scripted != 0 {
                left.push(seat as i32);
                continue;
            }
            let press = if fights {
                let finishers = finishers.get_or_insert_with(|| self.finishers(&players, &sides));
                self.fight(&player, finishers)
            } else if stands {
                self.standing(&player)
            } else if activates {
                self.activate(&mut player, when == COUNTDOWN)
            } else {
                self.run(&player)
            };
            if let Some(press) = press {
                self.give(&player, press);
            }
        }
        left
    }

    /// Writes one runner's step into `command`, for a world that steers runners itself.
    #[func]
    fn run_one(&mut self, player: Obj, command: Obj) {
        crate::calls::hit("GSSimDeathrunDrive.run_one");
        if let Some(press) = self.run(&player) {
            self.write(&command, press);
        }
    }

    /// Writes one activator's step into `command`, for a world that steers activators itself.
    #[func]
    fn activate_one(&mut self, player: Obj, command: Obj, countdown: bool) {
        crate::calls::hit("GSSimDeathrunDrive.activate_one");
        let mut player = player;
        if let Some(press) = self.activate(&mut player, countdown) {
            self.write(&command, press);
        }
    }

    /// Writes `player`'s next step to trap `trap`'s button into `command`. Returns whether it is there.
    #[func]
    fn walk_toward(&mut self, player: Obj, command: Obj, trap: i64) -> bool {
        crate::calls::hit("GSSimDeathrunDrive.walk_toward");
        let (Some(body), Ok(trap)) = (self.body(&player), usize::try_from(trap)) else {
            return false;
        };
        let Some(round) = self.shared.round(false) else {
            return false;
        };
        let mut rays = Rays {
            space: self.shared.space.clone(),
            ray: &mut self.ray,
        };
        let (order, there) = self.activators.walk_toward(&mut rays, &round, &body, trap);
        if let Some(press) = self.pressed(&player, &order) {
            self.write(&command, press);
        }
        there
    }

    /// For a world that chooses the trap or walks an activator itself: `player` stands at trap `trap`'s button, so it is
    /// turned to it in `command` and its use key is held or let go. The rest of `command` stays as it was.
    #[func]
    fn press_one(&mut self, player: Obj, command: Obj, trap: i64) {
        crate::calls::hit("GSSimDeathrunDrive.press_one");
        let (Some(body), Ok(trap)) = (self.body(&player), usize::try_from(trap)) else {
            return;
        };
        let Some(round) = self.shared.round(false) else {
            return;
        };
        let order = self.activators.press_at(&round, &body, trap);
        let (mut player, mut command) = (player, command);
        if let Some(held) = order.press {
            put(&mut player, &self.k.wants_use, held);
        }
        if let Some(yaw) = order.yaw {
            put(&mut command, &self.x.yaw, yaw);
        }
        if let Some(pitch) = order.pitch {
            put(&mut command, &self.x.pitch, pitch);
        }
    }

    /// The trap the runners reach first, or -1.
    #[func]
    fn first_trap(&self) -> i64 {
        self.activators.first()
    }

    /// The trap an activator goes for now, or -1.
    #[func]
    fn target(&mut self, player: Obj) -> i64 {
        crate::calls::hit("GSSimDeathrunDrive.target");
        let (Some(body), Some(round)) = (self.body(&player), self.shared.round(false)) else {
            return -1;
        };
        let mut rays = Rays {
            space: self.shared.space.clone(),
            ray: &mut self.ray,
        };
        self.activators.target(&mut rays, &round, &body)
    }

    /// The route point a runner is heading for.
    #[func]
    pub(crate) fn goal(&self, entity: i64) -> i64 {
        self.goals.get(&entity).copied().unwrap_or(0)
    }

    #[func]
    pub(crate) fn set_goal(&mut self, entity: i64, goal: i64) {
        self.goals.insert(entity, goal);
    }

    /// The walkway point an activator stands at, -1 before the first.
    #[func]
    pub(crate) fn here(&self, entity: i64) -> i64 {
        self.activators.here(entity)
    }

    #[func]
    pub(crate) fn set_here(&mut self, entity: i64, here: i64) {
        self.activators.set_here(entity, here);
    }

    /// Forgets whom the activators have seen in a trap: a new round.
    #[func]
    fn forget_seen(&mut self) {
        self.activators.forget_seen();
    }

    /// Drops one stand-in's aim, so the next one starts fresh.
    #[func]
    fn forget_aim(&mut self, entity: i64) {
        crate::calls::hit("GSSimDeathrunDrive.forget_aim");
        self.hands.held.remove(&entity);
    }

    /// Forgets one stand-in, who left.
    #[func]
    fn forget(&mut self, entity: i64) {
        crate::calls::hit("GSSimDeathrunDrive.forget");
        self.bots.forget(entity);
        self.activators.forget(entity);
        self.goals.remove(&entity);
        self.pairs.remove(&entity);
        self.hands.held.remove(&entity);
    }
}

impl GSSimDeathrunDrive {
    fn is_bot(&self, player: &Obj) -> bool {
        field(player, &self.x.is_bot).unwrap_or(false)
    }

    fn body(&self, player: &Obj) -> Option<Body> {
        let values = self.k.values(player)?;
        let f = values.as_slice();
        Some(Body {
            id: self.k.entity(player),
            feet: vec_of(f),
            grounded: f[MODE] == 0.0,
            pressing: field(player, &self.k.wants_use).unwrap_or(false),
        })
    }

    fn finisher(&self, player: &Obj, side: i64) -> Option<Finisher> {
        let values = self.k.values(player)?;
        let f = values.as_slice();
        Some(Finisher {
            entity: self.k.entity(player),
            side,
            feet: vec_of(f),
            velocity: vec_of(&f[VELOCITY..]),
        })
    }

    fn finishers(&self, players: &AnyDictionary, sides: &AnyDictionary) -> Vec<Finisher> {
        players
            .iter_shared()
            .filter_map(|(id, player)| {
                let player = player.try_to::<Obj>().ok()?;
                if !self.k.plays(&player) || !self.k.at_end(&player) {
                    return None;
                }
                self.finisher(&player, side_of(sides, &id))
            })
            .collect()
    }

    /// The view and trigger of `entity` on `enemy`, its aim made the first time.
    fn shoot(
        &mut self,
        entity: i64,
        looking: (f64, f64),
        feet: Vec3,
        enemy: &Finisher,
        tick: i64,
        rate: i64,
    ) -> Option<(f64, f64, bool)> {
        if !self.hands.held.contains_key(&entity) {
            let seed = self.hands.seed(entity);
            let key = self
                .keys
                .is_valid()
                .then(|| self.keys.call(&[seed.to_variant()]))?;
            let key = key.try_to::<i64>().ok()?;
            self.hands
                .held
                .insert(entity, Hand::new(key, looking.0, looking.1));
        }
        let rate = rate.max(1) as f64;
        let (view, fire) = self
            .hands
            .shoot(entity, feet, enemy, tick as f64 / rate, 1.0 / rate)?;
        Some((view.yaw, clampf(view.pitch, -89.0, 89.0), fire))
    }

    /// One stand-in at the end: turned on the nearest other finisher, shooting, and closing or strafing.
    fn fight(&mut self, player: &Obj, finishers: &[Finisher]) -> Option<Press> {
        let mut press = self.standing(player)?;
        let values = self.k.values(player)?;
        let feet = vec_of(values.as_slice());
        let entity = self.k.entity(player);
        let team = field(player, &self.x.team).unwrap_or(0);
        let Some(enemy) = fight::nearest(finishers, entity, team, feet).copied() else {
            return Some(press);
        };
        let Some((tick, rate)) = self.shared.rules.as_ref().map(|r| (r.tick, r.tick_rate)) else {
            return Some(press);
        };
        if let Some((yaw, pitch, fire)) =
            self.shoot(entity, (press.yaw, press.pitch), feet, &enemy, tick, rate)
        {
            press.yaw = yaw;
            press.pitch = pitch;
            press.buttons = if fire { FIRE } else { 0 };
        }
        let second = tick / rate.max(1);
        (press.forward, press.side) = fight::close(enemy.feet.distance_to(feet), second);
        Some(press)
    }

    /// The view it has, and nothing pressed.
    fn standing(&self, player: &Obj) -> Option<Press> {
        let state = self.k.state(player)?;
        Some(Press {
            yaw: crate::fps_state::field(&state, "yaw")?,
            pitch: field(&state, &self.x.pitch)?,
            forward: 0.0,
            side: 0.0,
            buttons: 0,
        })
    }

    fn pressed(&self, player: &Obj, order: &Order) -> Option<Press> {
        let mut press = self.standing(player)?;
        press.yaw = order.yaw.unwrap_or(press.yaw);
        press.pitch = order.pitch.unwrap_or(press.pitch);
        press.forward = if order.forward { 1.0 } else { 0.0 };
        press.buttons = if order.jump { JUMP } else { 0 };
        Some(press)
    }

    fn activate(&mut self, player: &mut Obj, countdown: bool) -> Option<Press> {
        let body = self.body(player)?;
        let Some(round) = self.shared.round(countdown) else {
            return self.standing(player);
        };
        let mut rays = Rays {
            space: self.shared.space.clone(),
            ray: &mut self.ray,
        };
        let order = self.activators.steer(&mut rays, &round, &body);
        if let Some(held) = order.press {
            put(player, &self.k.wants_use, held);
        }
        self.pressed(player, &order)
    }

    fn run(&mut self, player: &Obj) -> Option<Press> {
        let mut press = self.standing(player)?;
        let values = self.k.values(player)?;
        let f = values.as_slice();
        let id = self.k.entity(player);
        let goal = self.goal(id);
        let Some(step) = self.step(id, goal, f) else {
            return Some(press);
        };
        press.yaw = step.yaw;
        press.forward = step.forward;
        for (on, button) in [
            (step.walk, WALK),
            (step.crouch, CROUCH),
            (step.unstick, JUMP),
        ] {
            if on {
                press.buttons |= button;
            }
        }
        if step.take_off && !self.fumbled(player, goal) {
            press.buttons |= JUMP;
        }
        if step.goal != goal {
            self.goals.insert(id, step.goal);
        }
        Some(press)
    }

    /// None without a route or before the first [`Self::begin`].
    fn step(&mut self, id: i64, goal: i64, f: &[f64]) -> Option<Step> {
        let rules = self.shared.rules.as_ref()?;
        let runner = Runner {
            id,
            at: vec_of(f),
            velocity: vec_of(&f[VELOCITY..]),
            grounded: f[MODE] == 0.0,
            goal,
        };
        let mut rays = Rays {
            space: self.shared.space.clone(),
            ray: &mut self.ray,
        };
        self.bots
            .steer(&runner, rules, &mut |at: Vec3| rays.floored(at))
    }

    fn fumbled(&self, player: &Obj, goal: i64) -> bool {
        let last = self.bots.route.len() as i64 - 1;
        let point = goal.min(last);
        if self.fumbles.is_valid() {
            return self
                .fumbles
                .call(&[player.to_variant(), point.to_variant()])
                .booleanize();
        }
        let Some((random, round, chance)) = &self.chance else {
            return false;
        };
        let subject = round * 65536 + (self.k.entity(player) % 256) * 256 + point;
        random
            .clone()
            .call(
                "stream_for",
                vslice![StringName::from("bot_fumble"), subject],
            )
            .try_to::<Obj>()
            .is_ok_and(|mut draw| crate::random::next_unit(&mut draw) * 100.0 < *chance)
    }

    fn write(&self, command: &Obj, press: Press) {
        let mut command = command.clone();
        put(
            &mut command,
            &self.x.movement,
            Vector2::new(press.side as f32, press.forward as f32),
        );
        put(&mut command, &self.x.yaw, press.yaw);
        put(&mut command, &self.x.pitch, press.pitch);
        put(&mut command, &self.x.buttons, press.buttons);
    }

    /// `GSFpsController.apply_command` with a command of its own.
    fn give(&mut self, player: &Obj, press: Press) -> Option<()> {
        let mut controller: Obj = field(player, &self.k.controller)?;
        let command = self.next_command(self.k.entity(player))?;
        let tunables: Obj = field(&controller, &self.k.tunables)?;
        let low: f64 = field(&tunables, &self.x.pitch_min)?;
        let high: f64 = field(&tunables, &self.x.pitch_max)?;
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        let kept = Press {
            yaw: wrapf(finite(press.yaw), -180.0, 180.0),
            pitch: clampf(finite(press.pitch), low, high),
            forward: finite(press.forward).clamp(-1.0, 1.0),
            side: finite(press.side).clamp(-1.0, 1.0),
            buttons: press.buttons,
        };
        self.write(&command, kept);
        let styled = field::<Option<Obj>>(&controller, &self.x.style).flatten();
        if styled.is_some() {
            // A movement style filters the command in its script.
            controller.call(&self.x.apply_command, &[command.to_variant()]);
        } else {
            put(&mut controller, &self.x.current_command, command);
        }
        Some(())
    }

    fn next_command(&mut self, id: i64) -> Option<Obj> {
        if !self.pairs.contains_key(&id) {
            let made = self.factory.call(&[]).try_to::<AnyArray>().ok()?;
            let first = made.get(0)?.try_to::<Obj>().ok()?;
            let second = made.get(1)?.try_to::<Obj>().ok()?;
            let commands = [first, second];
            self.pairs.insert(
                id,
                Pair {
                    commands,
                    odd: false,
                },
            );
        }
        let pair = self.pairs.get_mut(&id)?;
        pair.odd = !pair.odd;
        Some(pair.commands[usize::from(pair.odd)].clone())
    }
}
