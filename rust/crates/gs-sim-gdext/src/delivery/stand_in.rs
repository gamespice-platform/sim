//! The stand-in drivers: walking to a truck, driving it to a route's gate and down the road. One call a tick for all
//! of them; what is a rule of the game (a trip begun or ended, a truck bought or lost) comes back as rows.

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::classes::{Node3D, RigidBody3D, VehicleWheel3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_vehicle::driver::{Body, DRIVING as ROLLING, Drive, IDLE, Setup, Stick};

use crate::names::{held, names, read, write};
use crate::vehicle::v3;
use crate::vehicle_haul::GSSimBridgeDecks;

type Obj = Gd<Object>;

/// `DdTrip.State`.
const DRIVING: i64 = 1;
const DELIVERED: i64 = 3;

/// The brake gain of a driver of medium skill.
const BRAKE: f64 = 1.5;
/// How far ahead, in metres, a loaded truck slows for a bridge.
const BRIDGE_LOOKAHEAD: f64 = 70.0;
/// On foot: walk and run in m/s, past how many metres it runs, and how near counts as there.
const WALK: f64 = 4.2;
const RUN: f64 = 7.5;
const RUN_FROM: f32 = 10.0;
const REACH: f32 = 0.6;
/// How far before the salesperson it stands.
const COUNTER: f32 = 1.8;
/// The lane behind the bays, in the lot's own z.
const LANE_Z: f32 = -54.0;
/// Metres short of the barrier it stops, and how slow it must be to accept there.
const GATE_BACK: f32 = 7.0;
const ACCEPT_SPEED: f32 = 2.0;
/// Metres from its waypoint beyond which it is off its road, and metres under the lot that mean the sea.
const OFF_ROAD: f32 = 40.0;
const SUNK: f32 = 6.0;

/// `DdGate`'s box, and how far to its sides nobody on foot may pass it.
const APPROACH: f32 = 18.0;
const APPROACH_SIDE: f32 = 8.0;
const BEYOND_SIDE: f32 = 160.0;
/// Half of `DdLot.SIZE`.
const LOT_HALF: Vector2 = Vector2::new(110.0, 75.0);
/// `DdLand.SEA_FLOOR`.
const SEA_FLOOR: f32 = -66.0;
/// `DdGameBase.WALK_FLOOR` and `WALK_STEP_MAX`.
const WALK_FLOOR: f32 = -12.0;
const WALK_STEP_MAX: f32 = 4.0;

names!(Keys {
    drivers,
    config,
    bank,
    trucks,
    routes,
    route_order,
    gates,
    land,
    lot,
    tick,
    accounts,
    account,
    quick_start,
    stand_in_speed,
    stand_in_road_seconds,
    is_bot,
    assisted,
    idle,
    on_foot,
    walk_at,
    walk_yaw,
    walker,
    truck,
    trailer,
    trip,
    command,
    autopilot,
    bot_route,
    bot_planned,
    bot_clock,
    state,
    route_id,
    distance,
    decks,
    half_length,
    _wheels,
    instance,
    alive,
    node,
    sellers,
    roads,
    heights,
    nx,
    nz,
    cell,
    origin,
    waypoint_radius,
    arrive_radius,
    look_ahead,
    target_speed,
    corner_slowdown,
    brake_gain,
    arrive_slowdown,
    steering_response_deg,
    handbrake_angle_deg,
    handbrake_min_speed,
    stuck_speed,
    stuck_time,
    reverse_time,
    counter_steer_reversing,
    route,
    index,
    _stuck_for,
    _reversing_for,
    _last_command,
    cruise,
    throttle,
    steer,
    brake,
    handbrake,
    aggression,
    reaction,
});

/// The lot and the land round it, taken once a tick.
struct World {
    lot: Gd<Node3D>,
    land: Obj,
    roads: AnyDictionary,
    gates: AnyDictionary,
}

impl World {
    fn of(game: &Obj, k: &Keys) -> Option<Self> {
        let land = held::<Object>(game, &k.land)?;
        Some(Self {
            lot: held(game, &k.lot)?,
            roads: land.get(&k.roads).try_to().ok()?,
            gates: game.get(&k.gates).try_to().ok()?,
            land,
        })
    }

    fn on_lot(&self, at: Vector3, margin: f32) -> bool {
        let local = self.lot.to_local(at);
        local.x.abs() <= LOT_HALF.x + margin && local.z.abs() <= LOT_HALF.y + margin
    }

    fn gate(&self, route: &StringName) -> Option<Gd<Node3D>> {
        self.gates.get(&route.to_variant())?.try_to().ok()
    }

    fn road(&self, route: &StringName) -> Option<PackedVector3Array> {
        self.roads.get(&route.to_variant())?.try_to().ok()
    }

    /// `DdLand.height_at`: the two triangles a cell is drawn and collides as.
    fn height(&self, k: &Keys, x: f32, z: f32) -> f32 {
        let (nx, nz) = (
            read::<i64>(&self.land, &k.nx),
            read::<i64>(&self.land, &k.nz),
        );
        let cell = read::<f64>(&self.land, &k.cell);
        if nx < 2 || nz < 2 || cell <= 0.0 {
            return SEA_FLOOR;
        }
        let origin: Vector2 = read(&self.land, &k.origin);
        let fx = f64::from(x - origin.x) / cell;
        let fz = f64::from(z - origin.y) / cell;
        let (last_x, last_z) = ((nx - 1) as f64, (nz - 1) as f64);
        if !(0.0..=last_x).contains(&fx) || !(0.0..=last_z).contains(&fz) {
            return SEA_FLOOR;
        }
        let (fx, fz) = (fx.min(last_x - 0.0001), fz.min(last_z - 0.0001));
        let (gx, gz) = (fx as usize, fz as usize);
        let (tx, tz) = ((fx - gx as f64) as f32, (fz - gz as f64) as f32);
        let heights: PackedFloat32Array = read(&self.land, &k.heights);
        let row = nx as usize;
        let at = |x: usize, z: usize| heights.get(z * row + x).unwrap_or(SEA_FLOOR);
        let (a, b, c, d) = (
            at(gx, gz),
            at(gx + 1, gz),
            at(gx + 1, gz + 1),
            at(gx, gz + 1),
        );
        if tx >= tz {
            a + (b - a) * tx + (c - b) * tz
        } else {
            a + (c - d) * tx + (d - a) * tz
        }
    }

    /// `DdGame.walkable`: on the lot, or on the land and its roads and never past a gate.
    fn walkable(&self, k: &Keys, at: Vector3) -> bool {
        if at.y < WALK_FLOOR || at.y > 80.0 {
            return false;
        }
        if self.on_lot(at, 1.0) {
            return at.y > -3.0 && at.y < 40.0;
        }
        let ground = self.height(k, at.x, at.z);
        if ground <= SEA_FLOOR + 30.0 || at.y <= ground - 2.5 {
            return false;
        }
        !self.gates.iter_shared().any(|(_, gate)| {
            gate.try_to::<Gd<Node3D>>().is_ok_and(|gate| {
                let local = gate.to_local(at);
                local.z < -0.5 && local.x.abs() <= BEYOND_SIDE
            })
        })
    }

    /// The way from `from` to a route's gate: out of the bay, along the lane to the exit in the north fence, then the
    /// land's road to the barrier. From off the lot it joins the road at its nearest sample ahead.
    fn way(&self, route: &StringName, from: Vector3) -> PackedVector3Array {
        let mut out = PackedVector3Array::new();
        let (Some(line), Some(gate)) = (self.road(route), self.gate(route)) else {
            return out;
        };
        let line = line.as_slice();
        if line.is_empty() {
            return out;
        }
        let mut first = 0;
        if self.on_lot(from, 2.0) {
            let here = self.lot.to_local(from);
            let exit = self.lot.to_local(line[0]);
            if here.z > LANE_Z {
                out.push(self.lot.to_global(Vector3::new(here.x, 0.0, LANE_Z)));
            }
            out.push(
                self.lot
                    .to_global(Vector3::new(exit.x, 0.0, (LANE_Z + exit.z) * 0.5)),
            );
        } else {
            let mut best = f32::INFINITY;
            for (i, p) in line.iter().enumerate() {
                let d = apart(*p, from);
                if d < best {
                    best = d;
                    first = i;
                }
            }
            first = (first + 2).min(line.len() - 1);
        }
        let to_gate = gate.get_global_transform().affine_inverse();
        for p in &line[first..] {
            // Up to the barrier's approach, then the spot where a truck waits for it.
            if (to_gate * *p).z < APPROACH {
                break;
            }
            out.push(*p);
        }
        out.push(gate.get_global_transform() * Vector3::new(0.0, 0.0, GATE_BACK));
        out
    }
}

/// A route as the driver's arithmetic takes it, kept while the script's array is the same one.
struct Way {
    of: PackedVector3Array,
    points: Vec<Vec3>,
}

/// Everything the stand-ins do in a tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeliveryStandIns {
    k: Keys,
    /// Makes an empty command.
    #[init(val = Callable::invalid())]
    fresh: Callable,
    held: Option<Obj>,
    /// A bot profile of medium skill, which the others are measured by.
    medium: Option<Obj>,
    /// Each driver's own command, so none is ever written into one that is shared.
    commands: HashMap<InstanceId, Obj>,
    ways: HashMap<InstanceId, Way>,
}

#[godot_api]
impl GSSimDeliveryStandIns {
    /// `fresh` makes an empty command, `held` is the one with the brakes on.
    #[func]
    fn setup(&mut self, fresh: Callable, held: Obj, medium: Obj) {
        self.fresh = fresh;
        self.held = Some(held);
        self.medium = Some(medium);
    }

    /// How a stand-in drives, from the bot settings: aggression scales the straight speed, reaction the brake gain.
    #[func]
    fn tune(&self, game: Obj, autopilot: Obj) {
        crate::calls::hit("GSSimDeliveryStandIns.tune");
        self.tune_by(game, autopilot);
    }

    /// One tick of every stand-in and every assisted person. Returns rows for the script, `[what, key, ...]`, with
    /// what one of `start`, `end`, `walk` (a step the rules must judge), `board`, `planned`, `accept` and `lost`.
    #[func]
    pub(crate) fn step(&mut self, game: Obj, delta: f64) -> VarArray {
        crate::calls::hit("GSSimDeliveryStandIns.step");
        let mut out = VarArray::new();
        let Ok(drivers) = game.get(&self.k.drivers).try_to::<AnyDictionary>() else {
            return out;
        };
        let drivers: Vec<(Variant, Obj)> = drivers
            .iter_shared()
            .filter_map(|(key, driver)| Some((key, driver.try_to::<Obj>().ok()?)))
            .collect();
        let steered =
            |d: &Obj| read::<bool>(d, &self.k.is_bot) || read::<bool>(d, &self.k.assisted);
        if !drivers.iter().any(|(_, d)| steered(d)) {
            self.commands.clear();
            self.ways.clear();
            return out;
        }
        let Some(config) = held::<Object>(&game, &self.k.config) else {
            return out;
        };
        let world = World::of(&game, &self.k);
        // Routes given out this tick, which the script has not started yet.
        let mut given: HashMap<InstanceId, StringName> = HashMap::new();
        for (key, driver) in &drivers {
            if !read::<bool>(driver, &self.k.is_bot) && !read::<bool>(driver, &self.k.assisted) {
                continue;
            }
            let mut driver = driver.clone();
            let truck = held::<RigidBody3D>(&driver, &self.k.truck);
            let trip = held::<Object>(&driver, &self.k.trip);
            if let (Some(truck), Some(trip)) = (&truck, &trip) {
                self.on_road(&game, key, &mut driver, truck, trip, delta, &mut out);
                continue;
            }
            // Somebody assisted only has the wheel taken; choosing a route and going home are theirs.
            if read::<bool>(&driver, &self.k.assisted) {
                continue;
            }
            let on_foot: bool = read(&driver, &self.k.on_foot);
            let roaming = truck.filter(|_| trip.is_none());
            let idle = read::<f64>(&driver, &self.k.idle) - delta;
            write(&mut driver, &self.k.idle, idle);
            if idle > 0.0 {
                if roaming.is_some() && !on_foot {
                    self.brake(&mut driver);
                }
                continue;
            }
            // `quick_start` and a world without a lot: straight onto the start line.
            let ready = !read::<bool>(&config, &self.k.quick_start)
                && held::<Object>(&driver, &self.k.walker).is_some();
            let Some(world) = world.as_ref().filter(|_| ready) else {
                if let Some(route) = self.pick(&game, key, &driver, &drivers, &given) {
                    given.insert(driver.instance_id(), route.clone());
                    out.push(&varray!["start", key, &route].to_variant());
                }
                continue;
            };
            if on_foot {
                self.on_foot(
                    &game,
                    world,
                    key,
                    &mut driver,
                    roaming.as_ref(),
                    delta,
                    &mut out,
                );
            } else if let Some(truck) = roaming {
                self.walk_to_gate(
                    &game,
                    &config,
                    world,
                    key,
                    &mut driver,
                    &truck,
                    &drivers,
                    &given,
                    delta,
                    &mut out,
                );
            }
        }
        let here: Vec<InstanceId> = drivers.iter().map(|(_, d)| d.instance_id()).collect();
        self.commands.retain(|id, _| here.contains(id));
        self.ways.retain(|id, _| here.contains(id));
        out
    }
}

impl GSSimDeliveryStandIns {
    fn tune_by(&self, game: Obj, mut autopilot: Obj) {
        let k = &self.k;
        let (Some(medium), Some(config)) = (&self.medium, held::<Object>(&game, &k.config)) else {
            return;
        };
        let skill = super::skill::of(&game).unwrap_or_else(|| medium.clone());
        let bold = read::<f64>(&skill, &k.aggression) - read::<f64>(medium, &k.aggression);
        let cruise = read::<f64>(&config, &k.stand_in_speed) * (1.0 + 0.4 * bold);
        let slow = read::<f64>(medium, &k.reaction) / read::<f64>(&skill, &k.reaction).max(0.05);
        write(&mut autopilot, &k.target_speed, cruise);
        autopilot.set_meta(&k.cruise, &cruise.to_variant());
        write(
            &mut autopilot,
            &k.brake_gain,
            (BRAKE * slow).clamp(0.5, 4.0),
        );
    }

    fn brake(&self, driver: &mut Obj) {
        if let Some(held) = &self.held {
            write(driver, &self.k.command, held.clone());
        }
    }

    /// Down the road with a load, no faster than the next bridge bears.
    #[allow(clippy::too_many_arguments)]
    fn on_road(
        &mut self,
        game: &Obj,
        key: &Variant,
        driver: &mut Obj,
        truck: &Gd<RigidBody3D>,
        trip: &Obj,
        delta: f64,
        out: &mut VarArray,
    ) {
        let k = &self.k;
        let state: i64 = read(trip, &k.state);
        if state == DELIVERED {
            let idle = read::<f64>(driver, &k.idle) - delta;
            write(driver, &k.idle, idle);
            if idle <= -4.0 {
                out.push(&varray!["end", key].to_variant());
            }
            return;
        }
        let Some(mut autopilot) = held::<Object>(driver, &k.autopilot).filter(|_| state == DRIVING)
        else {
            return;
        };
        let cruise = autopilot
            .has_meta(&k.cruise)
            .then(|| autopilot.get_meta(&k.cruise).try_to_relaxed::<f64>().ok())
            .flatten()
            .unwrap_or_else(|| read(&autopilot, &k.target_speed));
        let trailer = held::<RigidBody3D>(driver, &k.trailer);
        let load = f64::from(truck.get_mass()) + trailer.map_or(0.0, |t| f64::from(t.get_mass()));
        let safe = game
            .get(&k.routes)
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|routes| routes.get(&trip.get(&k.route_id)))
            .and_then(|route| route.try_to::<Obj>().ok())
            .and_then(|route| held::<GSSimBridgeDecks>(&route, &k.decks))
            .map_or(f64::INFINITY, |decks| {
                decks
                    .bind()
                    .safe_speed(read(trip, &k.distance), load, BRIDGE_LOOKAHEAD)
            });
        write(&mut autopilot, &k.target_speed, cruise.min(safe.max(2.0)));
        self.steer(driver, autopilot, truck, delta);
    }

    /// The autopilot's command for this tick, from where the truck is.
    fn steer(&mut self, driver: &mut Obj, mut autopilot: Obj, truck: &Gd<RigidBody3D>, delta: f64) {
        let id = driver.instance_id();
        if !self.commands.contains_key(&id) {
            let Ok(made) = self.fresh.call(&[]).try_to::<Obj>() else {
                return;
            };
            self.commands.insert(id, made);
        }
        let k = &self.k;
        let mut command = self.commands[&id].clone();
        let body = held::<Object>(truck, &k.instance)
            .filter(|i| read::<bool>(i, &k.alive))
            .and_then(|i| held::<Node3D>(&i, &k.node));
        let stick = if let Some(body) = body {
            let route: PackedVector3Array = read(&autopilot, &k.route);
            let known = self.ways.get(&id).is_some_and(|w| {
                w.of.len() == route.len() && w.of.as_slice().as_ptr() == route.as_slice().as_ptr()
            });
            if !known {
                let points = route.as_slice().iter().map(|&p| v3(p)).collect();
                self.ways.insert(id, Way { of: route, points });
            }
            let n = |name: &StringName| read::<f64>(&autopilot, name);
            let setup = Setup {
                waypoint_radius: n(&k.waypoint_radius),
                arrive_radius: n(&k.arrive_radius),
                look_ahead: n(&k.look_ahead),
                target_speed: n(&k.target_speed),
                corner_slowdown: n(&k.corner_slowdown),
                brake_gain: n(&k.brake_gain),
                arrive_slowdown: n(&k.arrive_slowdown),
                steering_response_deg: n(&k.steering_response_deg),
                handbrake_angle_deg: n(&k.handbrake_angle_deg),
                handbrake_min_speed: n(&k.handbrake_min_speed),
                stuck_speed: n(&k.stuck_speed),
                stuck_time: n(&k.stuck_time),
                reverse_time: n(&k.reverse_time),
                counter_steer: read(&autopilot, &k.counter_steer_reversing),
            };
            let mut drive = Drive {
                state: read(&autopilot, &k.state),
                index: read(&autopilot, &k.index),
                stuck_for: n(&k._stuck_for),
                reversing_for: n(&k._reversing_for),
            };
            let asked =
                held::<Object>(&autopilot, &k._last_command).map_or(0.0, |c| read(&c, &k.throttle));
            let at = body.get_global_transform();
            let velocity = body
                .try_cast::<RigidBody3D>()
                .map_or(Vector3::ZERO, |b| b.get_linear_velocity());
            let seen = Body {
                position: v3(at.origin),
                forward: v3(-at.basis.col_c()),
                right: v3(at.basis.col_a()),
                velocity: v3(velocity),
            };
            let stick = setup.drive(&mut drive, &self.ways[&id].points, &seen, asked, delta);
            write(&mut autopilot, &k.state, drive.state);
            write(&mut autopilot, &k.index, drive.index);
            write(&mut autopilot, &k._stuck_for, drive.stuck_for);
            write(&mut autopilot, &k._reversing_for, drive.reversing_for);
            write(&mut autopilot, &k._last_command, command.clone());
            stick
        } else {
            write(&mut autopilot, &k.state, IDLE);
            Stick::default()
        };
        let sane = |v: f64, low: f64| {
            if v.is_finite() {
                v.clamp(low, 1.0)
            } else {
                0.0
            }
        };
        write(&mut command, &k.throttle, sane(stick.throttle, -1.0));
        write(&mut command, &k.steer, sane(stick.steer, -1.0));
        write(&mut command, &k.brake, sane(stick.brake, 0.0));
        write(&mut command, &k.handbrake, stick.handbrake);
        write(driver, &k.command, command);
    }

    /// The route driven next: of those open to it the one fewest others drive or head for, then by the tick and its
    /// key. By the tick alone two pulling out together took the same road side by side.
    fn pick(
        &self,
        game: &Obj,
        key: &Variant,
        driver: &Obj,
        drivers: &[(Variant, Obj)],
        given: &HashMap<InstanceId, StringName>,
    ) -> Option<StringName> {
        let k = &self.k;
        let order: Vec<StringName> = game
            .get(&k.route_order)
            .try_to::<AnyArray>()
            .ok()?
            .iter_shared()
            .filter_map(|id| id.try_to_relaxed().ok())
            .collect();
        let mut rules = game.clone();
        let open: Vec<&StringName> = order
            .iter()
            .filter(|id| unlocked(&mut rules, key, id))
            .collect();
        if open.is_empty() {
            return order.first().cloned();
        }
        let mut busy: HashMap<StringName, usize> = HashMap::new();
        for (_, other) in drivers {
            if other == driver {
                continue;
            }
            let going = if let Some(trip) = held::<Object>(other, &k.trip) {
                Some(read(&trip, &k.route_id))
            } else if let Some(route) = given.get(&other.instance_id()) {
                Some(route.clone())
            } else {
                held::<Object>(other, &k.bot_planned).map(|_| read(other, &k.bot_route))
            };
            if let Some(going) = going {
                *busy.entry(going).or_default() += 1;
            }
        }
        let crowd = |id: &StringName| busy.get(id).copied().unwrap_or(0);
        let salt = i64::from(key.stringify().hash_u32());
        let first = (read::<i64>(game, &k.tick) / 7 + salt) as usize % open.len();
        let mut best = open[first];
        for i in 1..open.len() {
            let id = open[(first + i) % open.len()];
            if crowd(id) < crowd(best) {
                best = id;
            }
        }
        Some(best.clone())
    }

    /// Where one on foot goes: its parked truck's door, or the salesperson of the truck it drives.
    fn errand(
        &self,
        game: &Obj,
        world: &World,
        key: &Variant,
        parked: Option<&Gd<RigidBody3D>>,
    ) -> Option<Vector3> {
        let k = &self.k;
        if let Some(truck) = parked {
            return Some(self.door(world, truck));
        }
        let mut bank = held::<Object>(game, &k.bank)?;
        let account: AnyDictionary = bank
            .get(&k.accounts)
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|all| all.get(key))
            .unwrap_or_else(|| bank.call(&k.account, std::slice::from_ref(key)))
            .try_to()
            .ok()?;
        let wanted = StringName::from(&account.get(&"truck".to_variant())?.stringify());
        let sellers: AnyDictionary = world.lot.get(&k.sellers).try_to().ok()?;
        let seller = sellers.get(&wanted.to_variant()).or_else(|| {
            let starter = starter(&mut held::<Object>(game, &k.trucks)?);
            sellers.get(&starter)
        })?;
        // On the spawn's side of the salesperson, where a person walking up stands.
        let local = world.lot.to_local(seller.try_to().ok()?);
        Some(world.lot.to_global(local + Vector3::new(0.0, 0.0, COUNTER)))
    }

    /// `DdGame.door_of`'s spot: beside the driver's door, on the ground.
    fn door(&self, world: &World, truck: &Gd<RigidBody3D>) -> Vector3 {
        let k = &self.k;
        let at = truck.get_global_transform();
        let back = at.basis.col_c();
        let flat = Vector3::new(-back.x, 0.0, -back.z)
            .try_normalized()
            .unwrap_or(Vector3::FORWARD);
        let left = Vector3::new(flat.z, 0.0, -flat.x);
        let mut spot =
            at.origin + left * 2.6 + flat * (read::<f64>(truck, &k.half_length) as f32) * 0.3;
        spot.y = if world.on_lot(spot, 2.0) {
            world.lot.get_global_position().y
        } else {
            let wheels = truck.get(&k._wheels).try_to::<AnyArray>();
            let lowest = wheels.map_or(0.0, |wheels| {
                wheels
                    .iter_shared()
                    .filter_map(|w| w.try_to::<Gd<VehicleWheel3D>>().ok())
                    .map(|w| w.get_position().y - w.get_suspension_rest_length() - w.get_radius())
                    .fold(0.0, f32::min)
            });
            at.origin.y + lowest
        };
        spot
    }

    #[allow(clippy::too_many_arguments)]
    fn on_foot(
        &self,
        game: &Obj,
        world: &World,
        key: &Variant,
        driver: &mut Obj,
        parked: Option<&Gd<RigidBody3D>>,
        delta: f64,
        out: &mut VarArray,
    ) {
        let k = &self.k;
        let Some(target) = self
            .errand(game, world, key, parked)
            .filter(|t| t.is_finite())
        else {
            write(driver, &k.idle, 5.0);
            return;
        };
        let was: Vector3 = read(driver, &k.walk_at);
        let flat = Vector3::new(target.x - was.x, 0.0, target.z - was.z);
        let far = flat.length();
        if far <= REACH {
            out.push(&varray!["board", key].to_variant());
            return;
        }
        let pace = if far > RUN_FROM { RUN } else { WALK };
        let share = ((pace * delta) as f32).min(far) / far;
        let mut at = was + flat * share;
        at.y = was.y + (target.y - was.y) * share;
        let yaw = (-flat.x).atan2(-flat.z);
        let step = at - was;
        let fair = Vector2::new(step.x, step.z).length() <= WALK_STEP_MAX
            && step.y.abs() <= WALK_STEP_MAX * 2.0;
        if !fair || !world.walkable(k, at) {
            // The rules say where it is put instead.
            out.push(&varray!["walk", key, at, yaw].to_variant());
            return;
        }
        write(driver, &k.walk_at, at);
        write(driver, &k.walk_yaw, yaw);
        if let Some(mut walker) = held::<Node3D>(driver, &k.walker) {
            walker.set_global_position(at);
            walker.set_rotation(Vector3::new(0.0, yaw, 0.0));
        }
    }

    /// At the wheel off a road: along the land's road from the bay to its route's gate, where it accepts.
    #[allow(clippy::too_many_arguments)]
    fn walk_to_gate(
        &mut self,
        game: &Obj,
        config: &Obj,
        world: &World,
        key: &Variant,
        driver: &mut Obj,
        truck: &Gd<RigidBody3D>,
        drivers: &[(Variant, Obj)],
        given: &HashMap<InstanceId, StringName>,
        delta: f64,
        out: &mut VarArray,
    ) {
        let k = &self.k;
        let Some(autopilot) = held::<Object>(driver, &k.autopilot) else {
            return;
        };
        let place = truck.get_global_transform();
        let mut route: StringName = read(driver, &k.bot_route);
        let planned = held::<RigidBody3D>(driver, &k.bot_planned).is_some_and(|p| p == *truck);
        if !planned || world.gate(&route).is_none() || world.road(&route).is_none() {
            let Some(next) = self.pick(game, key, driver, drivers, given) else {
                return;
            };
            route = next;
            write(driver, &k.bot_route, route.clone());
            write(driver, &k.bot_planned, truck.clone());
            write(driver, &k.bot_clock, 0.0);
            self.tune_by(game.clone(), autopilot.clone());
            self.send(autopilot.clone(), world.way(&route, place.origin));
            out.push(&varray!["planned", key, &route].to_variant());
        }
        let Some(gate) = world.gate(&route) else {
            return;
        };
        let local = gate.to_local(place.origin);
        let there = local.z >= -1.0 && local.z <= APPROACH && local.x.abs() <= APPROACH_SIDE;
        let speed = -place.basis.col_c().dot(truck.get_linear_velocity());
        if there && speed.abs() < ACCEPT_SPEED {
            self.brake(driver);
            out.push(&varray!["accept", key].to_variant());
            return;
        }
        let clock = read::<f64>(driver, &k.bot_clock) + delta;
        write(driver, &k.bot_clock, clock);
        let sunk = place.origin.y < world.lot.get_global_position().y - SUNK;
        if sunk || clock > read::<f64>(config, &k.stand_in_road_seconds) {
            out.push(&varray!["lost", key, sunk].to_variant());
            return;
        }
        // Off its road: the rest of it from the nearest point, so it drives back on rather than across the land.
        if read::<i64>(game, &k.tick) % 30 == 0 && !world.on_lot(place.origin, 0.0) {
            let line: PackedVector3Array = read(&autopilot, &k.route);
            let index: i64 = read(&autopilot, &k.index);
            let aim = usize::try_from(index).ok().and_then(|i| line.get(i));
            if aim.is_some_and(|aim| apart(aim, place.origin) > OFF_ROAD) {
                self.send(autopilot.clone(), world.way(&route, place.origin));
            }
        }
        self.steer(driver, autopilot, truck, delta);
    }

    /// `GSVehicleDriver.set_route`.
    fn send(&self, mut autopilot: Obj, way: PackedVector3Array) {
        let k = &self.k;
        let state = if way.is_empty() { IDLE } else { ROLLING };
        write(&mut autopilot, &k.route, way);
        write(&mut autopilot, &k.index, 0_i64);
        write(&mut autopilot, &k.state, state);
        write(&mut autopilot, &k._stuck_for, 0.0);
        write(&mut autopilot, &k._reversing_for, 0.0);
    }
}

pub(super) fn unlocked(game: &mut Obj, key: &Variant, route: &StringName) -> bool {
    use crate::stock::Stock;
    static GAME: Stock = Stock::new("dd_game.gd", &["is_unlocked"]);
    static BANK: Stock = Stock::new("dd_bank.gd", &["has_delivered", "account"]);
    let documents = super::game::dict(game, "documents");
    let Some(doc) = documents
        .get(route)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return false;
    };
    let Some(mut bank) = crate::game_frame::obj(game, "bank") else {
        return false;
    };
    if !GAME.extends(game) || GAME.own(game) != 0 || !BANK.extends(&bank) || BANK.own(&bank) != 0 {
        return game.call("is_unlocked", vslice![*key, *route]).booleanize();
    }
    if !crate::game_frame::obj(game, "config")
        .is_some_and(|config| config.get("levels_unlock_in_order").booleanize())
    {
        return true;
    }
    let level = doc.at("level").to::<i64>();
    let mut lowest = 999;
    let mut prior = Vec::new();
    for (id, doc) in documents.iter_shared() {
        let Ok(doc) = doc.try_to::<VarDictionary>() else {
            continue;
        };
        let stage = doc.at("level").to::<i64>();
        lowest = lowest.min(stage);
        if stage == level - 1 {
            prior.push(id.stringify().to_variant());
        }
    }
    if level <= lowest {
        return true;
    }
    let account = super::game::dict(&bank, "accounts")
        .get(key)
        .unwrap_or_else(|| bank.call("account", std::slice::from_ref(key)));
    let Ok(account) = account.try_to::<VarDictionary>() else {
        return false;
    };
    let Some(done) = account
        .get("delivered")
        .and_then(|v| v.try_to::<AnyArray>().ok())
    else {
        return false;
    };
    prior.iter().any(|id| done.contains(id))
}

fn starter(trucks: &mut Obj) -> Variant {
    static TRUCKS: crate::stock::Stock = crate::stock::Stock::new("dd_trucks.gd", &["starter"]);
    if !TRUCKS.extends(trucks) || TRUCKS.own(trucks) != 0 {
        return trucks.call("starter", &[]);
    }
    let order = trucks.get("order").to::<AnyArray>();
    let models = super::game::dict(trucks, "trucks");
    for id in order.iter_shared() {
        if models
            .get(&id)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .and_then(|d| d.get("price"))
            .is_none_or(|v| crate::game_frame::float(&v) <= 0.)
        {
            return id;
        }
    }
    order
        .get(0)
        .unwrap_or_else(|| StringName::default().to_variant())
}

/// How far apart two spots are on the map.
fn apart(a: Vector3, b: Vector3) -> f32 {
    Vector2::new(a.x - b.x, a.z - b.z).length()
}
