//! The wheel of every bus in Buses from Hell: `GSSimBusPilot`, one call a tick for the drivers and one for the clocks.
//!
//! It gathers who rides what and who runs, steers the bots with `gs_sim_buses::pilot`, turns a person's movement keys
//! into pedals, and writes each bus's command. The game keeps the horn, the hop, the restart and the street route.

mod draw;
mod game;
pub(crate) mod net;
mod route;
mod seats;
mod tick;

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_buses::pilot::{self, Asks, Bus, Clock, Field, Free, Go, Knobs, Mind, Patience, Pedals};
use gs_sim_buses::ramp::{Ramp, Spot};
use gs_sim_buses::roads::Roads;
use gs_sim_math::Vec3;
use gs_sim_vehicle::driver::{Body, Drive, Setup};

use crate::bus_roads::{GSSimBusLookout, GSSimBusRoads};
use crate::names::{held, names, read, write};

names!(Keys {
    riding, is_bot, player_id, alive, node, chassis, command, controller, state, health, current_command,
    yaw, pitch, throttle, steer, brake, handbrake, aim_yaw, aim_pitch, street_route, drive,
    walk = "move",
    is_pressed,
});

/// What the game's scripts call things: `GSFpsCommand.BUTTON_CROUCH` and the runners' team.
#[derive(Default)]
struct Rules {
    crouch: i64,
    runners: i64,
}

/// Below this speed a bus counts as stopped: the brake turns into reverse.
const STOPPED_BELOW: f64 = 0.8;

/// A bus asked for more throttle than this and not moving is stuck.
const ASKING: f64 = 0.3;

/// What `clocks` reports of a bus: its props cleared, a hop back, back on its start line, set upright.
const CLEARED: i64 = 1;
const HOPPED: i64 = 2;
const RESTARTED: i64 = 3;
const UPRIGHTED: i64 = 4;

fn spot(v: Vector3) -> Spot {
    [v.x, v.y, v.z]
}

fn vector([x, y, z]: Spot) -> Vector3 {
    Vector3::new(x, y, z)
}

fn wide(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// A bus as its body stands this tick.
fn bus_of(body: &Gd<RigidBody3D>) -> Bus {
    let at = body.get_global_transform();
    Bus {
        at: spot(at.origin),
        forward: spot(-at.basis.col_c()),
        right: spot(at.basis.col_a()),
        velocity: spot(body.get_linear_velocity()),
        spin: spot(body.get_angular_velocity()),
    }
}

/// S brakes while the bus still rolls forward and reverses once it has nearly stopped; W the other way round.
fn brake_then_reverse(pedals: &mut Pedals, forward_speed: f64) {
    let against = (pedals.throttle < 0.0 && forward_speed > STOPPED_BELOW)
        || (pedals.throttle > 0.0 && forward_speed < -STOPPED_BELOW);
    if against {
        pedals.brake = pedals.brake.max(pedals.throttle.abs());
        pedals.throttle = 0.0;
    }
}

/// What a bot asks of the game: the engine's path search through the streets, and the blocks the lookout holds.
struct Game<'a> {
    arena: Option<Gd<Object>>,
    lookout: Option<Gd<GSSimBusLookout>>,
    keys: &'a Keys,
}

impl Asks for Game<'_> {
    fn street(&mut self, from: Spot, to: Spot) -> Vec<Spot> {
        let Some(arena) = &mut self.arena else {
            return Vec::new();
        };
        if let Some(path) = route::street(arena, vector(from), vector(to)) {
            return path.as_slice().iter().copied().map(spot).collect();
        }
        arena
            .call(
                &self.keys.street_route,
                &[vector(from).to_variant(), vector(to).to_variant()],
            )
            .try_to::<PackedVector3Array>()
            .map(|path| path.as_slice().iter().copied().map(spot).collect())
            .unwrap_or_default()
    }

    fn block(
        &mut self,
        at: Spot,
        forward: Spot,
        reach: f64,
        to_goal: f64,
        half: f64,
    ) -> Option<Spot> {
        let lookout = self.lookout.as_ref()?;
        let found = lookout
            .bind()
            .block_ahead(vector(at), vector(forward), reach, to_goal, half);
        found.is_finite().then(|| spot(found))
    }
}

/// What one bus keeps from tick to tick.
#[derive(Default)]
struct Pilot {
    mind: Mind,
    clock: Clock,
    /// The throttle its route driver last gave.
    asked: f64,
}

/// A runner a bot may chase.
#[derive(Clone)]
struct Quarry {
    at: Vector3,
    who: Gd<Node3D>,
}

impl Quarry {
    fn new(who: Gd<Node3D>) -> Self {
        Quarry {
            at: who.get_global_position(),
            who,
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBusPilot {
    keys: Keys,
    rules: Rules,
    knobs: Knobs,
    patience: Patience,
    pilots: HashMap<i64, Pilot>,
    roads: Option<Gd<GSSimBusRoads>>,
    lookout: Option<Gd<GSSimBusLookout>>,
    fresh: Option<Callable>,
    /// The game drives its bots itself: `drive` leaves them alone.
    own_bots: bool,
    /// What else the game chooses itself.
    own: game::Own,
    /// The game's list of props whose blocks the lookout holds.
    live: Variant,
}

/// Whom the bots chase and the ground they drive on, gathered once a call.
struct Ground {
    quarries: Vec<Quarry>,
    roads: Roads,
    ramp: Ramp,
}

#[godot_api]
impl GSSimBusPilot {
    /// The bowl's roads and lookout, the crouch button, the runners' team, and what makes an empty command.
    #[func]
    fn set_game(
        &mut self,
        roads: Option<Gd<GSSimBusRoads>>,
        lookout: Option<Gd<GSSimBusLookout>>,
        crouch: i64,
        runners: i64,
        fresh: Callable,
    ) {
        crate::calls::hit("GSSimBusPilot.set_game");
        self.roads = roads;
        self.lookout = lookout;
        self.rules = Rules { crouch, runners };
        self.fresh = Some(fresh);
    }

    /// Whether the game overrides how a bot drives. It then asks [method autopilot] for each one it leaves to the library.
    #[func]
    fn set_own_bots(&mut self, own: bool) {
        crate::calls::hit("GSSimBusPilot.set_own_bots");
        self.own_bots = own;
    }

    /// The settings a bot drives by: top speed, aim past, horn range, steer clearance, ramp speed, ramp leg speed,
    /// unwedge after, unwedge seconds, route replan, and the skill's aggression and prediction less medium's.
    #[func]
    fn set_knobs(&mut self, row: PackedFloat64Array) {
        crate::calls::hit("GSSimBusPilot.set_knobs");
        let &[
            top_speed,
            aim_past,
            horn_range,
            steer_clearance,
            ramp_speed,
            ramp_leg_speed,
            unwedge_after,
            unwedge_seconds,
            route_replan,
            aggression,
            prediction,
        ] = row.as_slice()
        else {
            godot_error!(
                "GSSimBusPilot.set_knobs wants 11 numbers, got {}",
                row.len()
            );
            return;
        };
        self.knobs = Knobs {
            top_speed,
            aim_past,
            horn_range,
            steer_clearance,
            ramp_speed,
            ramp_leg_speed,
            unwedge_after,
            unwedge_seconds,
            route_replan,
            aggression,
            prediction,
        };
    }

    /// How long a bus is let go nowhere: the pinned radius and seconds, then the seconds to a break, a hop and a restart.
    #[func]
    fn set_patience(&mut self, pinned_radius: f64, pinned: f64, breaks: f64, hop: f64, reset: f64) {
        crate::calls::hit("GSSimBusPilot.set_patience");
        self.patience = Patience {
            pinned_radius,
            pinned_seconds: pinned,
            break_seconds: breaks,
            hop_seconds: hop,
            reset_seconds: reset,
        };
    }

    /// A new round: nobody is stuck, turning or backing off.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimBusPilot.reset");
        for pilot in self.pilots.values_mut() {
            pilot.mind.reset();
            pilot.clock.reset();
        }
    }

    /// Drives every ridden bus one tick. `riders` is a rider's id to its bus's, `buses` a bus's id to its instance,
    /// `sides` a player's team. `chased` is the game's own list of runners, a dictionary of whom each
    /// rider chases (a runner or null), or null to gather the runners. Returns the keys in
    /// `players` of the bots that sound the horn.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn drive(
        &mut self,
        arena: Option<Gd<Object>>,
        players: AnyDictionary,
        riders: AnyDictionary,
        buses: AnyDictionary,
        sides: AnyDictionary,
        chased: Variant,
        streets: bool,
        delta: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimBusPilot.drive");
        let mut horns = VarArray::new();
        let picked = chased.try_to::<AnyDictionary>().ok();
        let mut ground: Option<Ground> = None;
        for (id, player) in players.iter_shared() {
            let Ok(player) = player.try_to::<Gd<Node3D>>() else {
                continue;
            };
            if !read::<bool>(&player, &self.keys.riding) {
                continue;
            }
            let rider = player.get(&self.keys.player_id);
            let Some(ridden) = riders
                .get(&rider)
                .filter(|ridden| ridden.try_to::<i64>().ok() != Some(0))
            else {
                continue;
            };
            let Some(mut bus) = buses
                .get(&ridden)
                .and_then(|bus| bus.try_to::<Gd<Object>>().ok())
            else {
                continue;
            };
            if !read::<bool>(&bus, &self.keys.alive) {
                continue;
            }
            let Some(body) = held::<RigidBody3D>(&bus, &self.keys.node) else {
                continue;
            };
            let stands = bus_of(&body);
            let (pedals, handbrake, aim) = if read::<bool>(&player, &self.keys.is_bot) {
                if self.own_bots {
                    continue;
                }
                let ground = ground.get_or_insert_with(|| self.ground(&players, &sides, &chased));
                let quarry = match &picked {
                    Some(picked) => picked
                        .get(&id)
                        .and_then(|who| who.try_to::<Gd<Node3D>>().ok())
                        .map(Quarry::new),
                    None => nearest(&ground.quarries, body.get_global_position()).cloned(),
                };
                let bus_id = ridden.try_to_relaxed().unwrap_or(0);
                let (pedals, handbrake, horn) = self.steer(
                    bus_id,
                    &stands,
                    quarry,
                    ground,
                    arena.clone(),
                    streets,
                    delta,
                );
                if horn {
                    horns.push(&id);
                }
                (pedals, handbrake, None)
            } else {
                self.by_hand(&player, &stands)
            };
            self.hand_over(&mut bus, pedals, handbrake, aim, delta);
        }
        horns
    }

    /// One bot's bus, for a game that overrides how its bots drive: writes the command of `bus` (id `ridden`) for chasing
    /// `quarry`, without driving the chassis by it, and says whether the bot sounds the horn. Nobody to chase is an idle
    /// command.
    #[func]
    fn autopilot(
        &mut self,
        arena: Option<Gd<Object>>,
        ridden: i64,
        mut bus: Gd<Object>,
        quarry: Option<Gd<Node3D>>,
        streets: bool,
        delta: f64,
    ) -> bool {
        crate::calls::hit("GSSimBusPilot.autopilot");
        let Some(body) = held::<RigidBody3D>(&bus, &self.keys.node) else {
            return false;
        };
        let ground = self.bare_ground();
        let quarry = quarry.map(Quarry::new);
        let (pedals, handbrake, horn) = self.steer(
            ridden,
            &bus_of(&body),
            quarry,
            &ground,
            arena,
            streets,
            delta,
        );
        self.write_command(&mut bus, pedals, handbrake, None);
        horn
    }

    /// The living runner nearest to `to`, or null. `chased` is the game's own list of runners, or null to gather them.
    #[func]
    fn nearest_runner(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        chased: Variant,
        to: Vector3,
    ) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimBusPilot.nearest_runner");
        nearest(&self.quarries(&players, &sides, &chased), to).map(|quarry| quarry.who.clone())
    }

    /// One tick of every bus's stuck clock and roof clock. Pairs of a bus's id and what became of it: 1 its props are to
    /// be cleared, 2 it hops back, 3 it goes back on its start line, 4 it is set upright.
    #[func]
    fn clocks(&mut self, buses: AnyDictionary, ids: AnyArray, delta: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimBusPilot.clocks");
        let mut events = PackedInt64Array::new();
        for id in ids.iter_shared() {
            let Some(bus) = buses
                .get(&id)
                .and_then(|bus| bus.try_to::<Gd<Object>>().ok())
            else {
                continue;
            };
            if !read::<bool>(&bus, &self.keys.alive) {
                continue;
            }
            let Some(body) = held::<RigidBody3D>(&bus, &self.keys.node) else {
                continue;
            };
            let id = id.try_to_relaxed::<i64>().unwrap_or(0);
            let throttle = held::<Object>(&bus, &self.keys.command)
                .map_or(0.0, |command| read::<f64>(&command, &self.keys.throttle));
            let stands = body.get_global_transform();
            let (up, behind) = (stands.basis.col_b(), stands.basis.col_c());
            let can_hop =
                f64::from(Vector3::new(behind.x, 0.0, behind.z).length()) > 0.01 && up.y > 0.5;
            let pilot = self.pilots.entry(id).or_default();
            let freed = pilot.clock.unstick(
                &mut pilot.mind.stuck,
                throttle.abs() > ASKING,
                spot(stands.origin),
                f64::from(body.get_linear_velocity().length()),
                can_hop,
                &self.patience,
                delta,
            );
            let event = match freed {
                Free::Nothing => 0,
                Free::Clear => CLEARED,
                Free::Hop => HOPPED,
                Free::Restart => RESTARTED,
            };
            if event != 0 {
                events.push(id);
                events.push(event);
            }
            if pilot.clock.upright(up.y < 0.0, delta) {
                events.push(id);
                events.push(UPRIGHTED);
            }
        }
        events
    }

    /// How far ahead of `quarry`, who runs at `run`, a bot in `body` aims.
    #[func]
    fn lead(&self, body: Gd<RigidBody3D>, quarry: Vector3, run: Vector3) -> Vector3 {
        crate::calls::hit("GSSimBusPilot.lead");
        vector(pilot::lead(
            &bus_of(&body),
            spot(quarry),
            spot(run),
            &self.knobs,
        ))
    }

    /// What a bus is up to, for a soak's log: how long stuck, whether it turns for the ramp, how long it still backs
    /// off, and its street route.
    #[func]
    fn watch(&self, bus: i64) -> VarDictionary {
        crate::calls::hit("GSSimBusPilot.watch");
        let Some(pilot) = self.pilots.get(&bus) else {
            return VarDictionary::new();
        };
        let route: PackedVector3Array = pilot.mind.route().iter().copied().map(vector).collect();
        vdict! {
            "stuck" => pilot.mind.stuck,
            "turning" => pilot.mind.is_turning(),
            "backing_off" => pilot.mind.back_left,
            "route" => &route,
        }
    }
}

impl GSSimBusPilot {
    fn bare_ground(&self) -> Ground {
        let (roads, ramp) = self
            .roads
            .as_ref()
            .map(|held| held.bind().ground())
            .unwrap_or_default();
        Ground {
            quarries: Vec::new(),
            roads,
            ramp,
        }
    }

    fn ground(&self, players: &AnyDictionary, sides: &AnyDictionary, chased: &Variant) -> Ground {
        Ground {
            quarries: self.quarries(players, sides, chased),
            ..self.bare_ground()
        }
    }

    /// What the bot at the wheel of bus `id` does this tick: its pedals, the handbrake and the horn.
    #[allow(clippy::too_many_arguments)]
    fn steer(
        &mut self,
        id: i64,
        stands: &Bus,
        quarry: Option<Quarry>,
        ground: &Ground,
        arena: Option<Gd<Object>>,
        streets: bool,
        delta: f64,
    ) -> (Pedals, bool, bool) {
        let pilot = self.pilots.entry(id).or_default();
        let Some(quarry) = quarry else {
            return (Pedals::default(), false, false);
        };
        let field = Field {
            roads: &ground.roads,
            ramp: &ground.ramp,
            streets,
        };
        let mut game = Game {
            arena,
            lookout: self.lookout.clone(),
            keys: &self.keys,
        };
        let run = run_of(&quarry.who, &self.keys);
        let (go, horn) = pilot.mind.steer(
            stands,
            spot(quarry.at),
            run,
            &self.knobs,
            &field,
            &mut game,
            delta,
        );
        let (pedals, handbrake) = pilot.follow(go, stands, delta);
        (pedals, handbrake, horn)
    }

    /// The living runners, in the order of `players`, or the game's own list.
    fn quarries(
        &self,
        players: &AnyDictionary,
        sides: &AnyDictionary,
        chased: &Variant,
    ) -> Vec<Quarry> {
        if let Ok(given) = chased.try_to::<AnyArray>() {
            return given
                .iter_shared()
                .filter_map(|who| who.try_to().ok().map(Quarry::new))
                .collect();
        }
        players
            .iter_shared()
            .filter(|(id, _)| {
                sides
                    .get(id)
                    .is_some_and(|team| team.try_to::<i64>().ok() == Some(self.rules.runners))
            })
            .filter_map(|(_, who)| who.try_to::<Gd<Node3D>>().ok())
            .filter(|who| {
                held::<Object>(who, &self.keys.health)
                    .is_some_and(|health| read::<bool>(&health, &self.keys.alive))
            })
            .map(Quarry::new)
            .collect()
    }

    /// A person's movement keys as pedals: the wheel is the strafe axis negated, for steering right is a negative yaw.
    fn by_hand(&self, player: &Gd<Node3D>, stands: &Bus) -> (Pedals, bool, Option<(f64, f64)>) {
        let k = &self.keys;
        let pending = held::<Object>(player, &k.controller)
            .and_then(|by| held::<Object>(&by, &k.current_command));
        let Some(mut pending) = pending else {
            return (Pedals::default(), false, None);
        };
        let walk = read::<Vector2>(&pending, &k.walk);
        let mut pedals = Pedals {
            throttle: f64::from(walk.y).clamp(-1.0, 1.0),
            steer: f64::from(-walk.x).clamp(-1.0, 1.0),
            brake: 0.0,
        };
        let (forward, velocity) = (vector(stands.forward), vector(stands.velocity));
        brake_then_reverse(&mut pedals, f64::from(velocity.dot(forward)));
        static INPUT: crate::stock::Stock =
            crate::stock::Stock::new("gs_fps_command.gd", &["is_pressed"]);
        let crouched = if INPUT.extends(&pending) && INPUT.own(&pending) == 0 {
            pending.get("buttons").to::<i64>() & self.rules.crouch != 0
        } else {
            pending
                .call(&k.is_pressed, &[self.rules.crouch.to_variant()])
                .booleanize()
        };
        let aim = (read(&pending, &k.yaw), read(&pending, &k.pitch));
        (pedals, crouched, Some(aim))
    }

    /// Writes a bus's command and drives its chassis by it.
    fn hand_over(
        &self,
        bus: &mut Gd<Object>,
        pedals: Pedals,
        handbrake: bool,
        aim: Option<(f64, f64)>,
        delta: f64,
    ) {
        let Some(command) = self.write_command(bus, pedals, handbrake, aim) else {
            return;
        };
        if let Some(mut chassis) = held::<Object>(bus, &self.keys.chassis) {
            crate::vehicle::wheeled::drive(&mut chassis, command.to_variant(), delta);
        }
    }

    /// Writes a bus's command, made when it has none.
    fn write_command(
        &self,
        bus: &mut Gd<Object>,
        pedals: Pedals,
        handbrake: bool,
        aim: Option<(f64, f64)>,
    ) -> Option<Gd<Object>> {
        let k = &self.keys;
        let command = held::<Object>(bus, &k.command).or_else(|| {
            let made: Gd<Object> = self.fresh.as_ref()?.call(&[]).try_to().ok()?;
            write(bus, &k.command, made.clone());
            Some(made)
        });
        let mut command = command?;
        let (yaw, pitch) = aim.unwrap_or_default();
        write(&mut command, &k.throttle, pedals.throttle);
        write(&mut command, &k.steer, pedals.steer);
        write(&mut command, &k.brake, pedals.brake);
        write(&mut command, &k.handbrake, handbrake);
        write(&mut command, &k.aim_yaw, yaw);
        write(&mut command, &k.aim_pitch, pitch);
        Some(command)
    }
}

impl Pilot {
    /// The pedals for what the bot decided: held as they are, or its route driven.
    fn follow(&mut self, go: Go, stands: &Bus, delta: f64) -> (Pedals, bool) {
        let (stops, speed) = match go {
            Go::Hold(pedals) => return (pedals, false),
            Go::Route { stops, speed } => (stops, speed),
        };
        let setup = Setup {
            waypoint_radius: 2.0,
            arrive_radius: 0.5,
            look_ahead: 0.0,
            target_speed: speed,
            corner_slowdown: 0.75,
            brake_gain: 1.5,
            arrive_slowdown: 0.35,
            steering_response_deg: 35.0,
            handbrake_angle_deg: 120.0,
            handbrake_min_speed: 12.0,
            stuck_speed: 0.6,
            stuck_time: 1.5,
            reverse_time: 1.2,
            counter_steer: true,
        };
        let route: Vec<Vec3> = stops.iter().map(|&stop| wide(vector(stop))).collect();
        let at = Body {
            position: wide(vector(stands.at)),
            forward: wide(vector(stands.forward)),
            right: wide(vector(stands.right)),
            velocity: wide(vector(stands.velocity)),
        };
        // A route is set anew every tick, so the driver starts it anew.
        let stick = setup.drive(&mut Drive::default(), &route, &at, self.asked, delta);
        let axis = |value: f64| {
            if value.is_finite() {
                value.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        };
        let pedals = Pedals {
            throttle: axis(stick.throttle),
            steer: axis(stick.steer),
            brake: axis(stick.brake).max(0.0),
        };
        self.asked = pedals.throttle;
        (pedals, stick.handbrake)
    }
}

/// The first of the nearest.
fn nearest(quarries: &[Quarry], to: Vector3) -> Option<&Quarry> {
    let mut best = None;
    let mut near = f32::INFINITY;
    for quarry in quarries {
        let away = quarry.at.distance_to(to);
        if away < near {
            (best, near) = (Some(quarry), away);
        }
    }
    best
}

/// How a runner moves over the floor.
fn run_of(who: &Gd<Node3D>, k: &Keys) -> Spot {
    held::<Object>(who, &k.controller)
        .and_then(|by| held::<Object>(&by, &k.state))
        .map_or([0.0; 3], |state| {
            let velocity = crate::fps_state::read::<Vector3>(&state, "velocity");
            [velocity.x, 0.0, velocity.z]
        })
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank"
))]
mod hammer;
#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank"
))]
pub(crate) mod hazards;
#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank"
))]
pub(crate) mod module;
#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank"
))]
pub(crate) mod world;

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
mod blast;
#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) mod client;
#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
mod hud;
#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
mod killcam;
