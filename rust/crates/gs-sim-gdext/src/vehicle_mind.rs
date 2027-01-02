//! `GSSimVehicleMind`: a bot aboard a vehicle (`GSVehicleCrew.think`), a call a tick: where it aims and whether the gun
//! reaches, the route it drives, and the stick of one that flies. The crew script keeps the game's seams and one mind a
//! vehicle; the arithmetic is gs-sim-vehicle's.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, PhysicsRayQueryParameters3D, RigidBody3D, Script};
use godot::prelude::*;
use godot::tools::try_load;
use gs_sim_math::Vec3;
use gs_sim_vehicle::driver::{self, Body, Drive, Setup};
use gs_sim_vehicle::pilot::{self, Clear, Pilot};

use crate::names::{alive, held, names, read, read_array, read_dict, write};
use crate::stock::Stock;
use crate::vehicle::{number, v3, vector, xf};

/// Seconds between new routes, and before asking again when the game had no answer yet.
const REPATH: f64 = 4.0;
const RETRY: f64 = 0.25;
/// Seconds between a pilot's looks around.
const LOOK: f64 = 0.1;

const COMMAND: &str = "res://addons/gs_vehicle/core/gs_vehicle_command.gd";
const DRIVER: &str = "res://addons/gs_vehicle/runtime/gs_vehicle_driver.gd";

names!(Keys {
    target, goal, path, flies, driving = "_driving", think,
    def, node, alive, chassis, instance_id, is_alive, body, position, velocity,
    seats, drives, may_aim, may_fire, meta, mounts, seat, yaw_center_deg, yaw_limit_deg,
    new, throttle, steer, brake, handbrake, pitch, roll, yaw,
    waypoint_radius, arrive_radius, look_ahead, target_speed, corner_slowdown, brake_gain, arrive_slowdown,
    steering_response_deg, handbrake_angle_deg, handbrake_min_speed, stuck_speed, stuck_time, reverse_time,
    counter_steer_reversing,
});

/// What a game's own crew or `GSVehicleInstance` may answer itself.
static CREW: Stock = Stock::new("gs_vehicle_crew.gd", &["think", "board", "pick_seat"]);
static INSTANCE: Stock = Stock::new(
    "gs_vehicle_instance.gd",
    &[
        "is_alive",
        "body",
        "position",
        "velocity",
        "driver",
        "is_empty",
        "is_seat_taken",
        "is_destructible",
    ],
);
const IS_ALIVE: u32 = 1;
const BODY: u32 = 1 << 1;
const POSITION: u32 = 1 << 2;
const VELOCITY: u32 = 1 << 3;

thread_local! {
    static KEYS: Keys = Keys::default();
    static COMMANDS: Option<Gd<Script>> = try_load::<Script>(COMMAND).ok();
    static SETUP: Option<Setup> = KEYS.with(setup);
}

/// A stock driver's numbers.
fn setup(k: &Keys) -> Option<Setup> {
    let made = try_load::<Script>(DRIVER).ok()?.call(&k.new, &[]);
    let of = made.try_to::<Gd<Object>>().ok()?;
    Some(Setup {
        waypoint_radius: number(&of, &k.waypoint_radius),
        arrive_radius: number(&of, &k.arrive_radius),
        look_ahead: number(&of, &k.look_ahead),
        target_speed: number(&of, &k.target_speed),
        corner_slowdown: number(&of, &k.corner_slowdown),
        brake_gain: number(&of, &k.brake_gain),
        arrive_slowdown: number(&of, &k.arrive_slowdown),
        steering_response_deg: number(&of, &k.steering_response_deg),
        handbrake_angle_deg: number(&of, &k.handbrake_angle_deg),
        handbrake_min_speed: number(&of, &k.handbrake_min_speed),
        stuck_speed: number(&of, &k.stuck_speed),
        stuck_time: number(&of, &k.stuck_time),
        reverse_time: number(&of, &k.reverse_time),
        counter_steer: read(&of, &k.counter_steer_reversing),
    })
}

/// What a bot does this tick: the driver's command, where it aims, and whether it fires or gets out.
#[derive(Default)]
pub(crate) struct Act {
    pub command: Option<Gd<Object>>,
    pub aim: Option<Vector2>,
    pub fire: bool,
    pub leave: bool,
}

/// One vehicle's bot at the wheel or the stick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleMind {
    wait: f64,
    ground: f64,
    drive: Drive,
    route: Vec<Vec3>,
    /// The last command's throttle.
    asked: f64,
    pilot: Option<Pilot>,
    heli: bool,
    look: f64,
}

/// A vehicle as its instance answers.
struct Ride<'a> {
    k: &'a Keys,
    of: &'a Gd<Object>,
    own: u32,
}

impl Ride<'_> {
    fn ask(&self, name: &StringName) -> Variant {
        self.of.clone().call(name, &[])
    }

    fn node(&self) -> Option<Gd<Node3D>> {
        alive(self.of, &self.k.node)
    }

    fn lives(&self) -> bool {
        if self.own & IS_ALIVE != 0 {
            return self.ask(&self.k.is_alive).booleanize();
        }
        read::<bool>(self.of, &self.k.alive) && self.node().is_some()
    }

    fn position(&self) -> Vector3 {
        if self.own & POSITION != 0 {
            return self.ask(&self.k.position).try_to().unwrap_or_default();
        }
        let node = self.lives().then(|| self.node()).flatten();
        node.map_or(Vector3::ZERO, |n| n.get_global_position())
    }

    fn body(&self) -> Option<Gd<RigidBody3D>> {
        if self.own & BODY != 0 {
            return self.ask(&self.k.body).try_to().ok().flatten();
        }
        self.lives().then(|| alive(self.of, &self.k.node))?
    }

    fn velocity(&self) -> Vector3 {
        if self.own & VELOCITY != 0 {
            return self.ask(&self.k.velocity).try_to().unwrap_or_default();
        }
        self.body()
            .map_or(Vector3::ZERO, |b| b.get_linear_velocity())
    }
}

fn seam(crew: &Gd<Object>, name: &StringName) -> Option<Callable> {
    let call = crew.get(name).try_to::<Callable>().ok()?;
    call.is_valid().then_some(call)
}

fn float(value: Option<Variant>, or: f64) -> f64 {
    value.map_or(or, |v| {
        v.try_to::<f64>()
            .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
            .unwrap_or(or)
    })
}

/// Where to aim at `at`, and whether the seat's gun reaches there: a gun with an arc does not fire into the stop of its
/// mount.
fn look(k: &Keys, ride: &Ride, def: &Gd<Object>, seat: &Variant, at: Vector3) -> (Vector2, bool) {
    let from = ride.position() + Vector3::UP * 2.0;
    let (yaw, pitch) = driver::angles(v3(from), v3(at));
    let id = seat.stringify();
    let mounts = read_dict(def, &k.meta)
        .get(&k.mounts.to_variant())
        .and_then(|all| all.try_to::<AnyArray>().ok());
    let mut bears = true;
    let mut basis = None;
    for mount in mounts.iter().flat_map(|all| all.iter_shared()) {
        let Ok(mount) = mount.try_to::<AnyDictionary>() else {
            continue;
        };
        let whose = mount.get(&k.seat.to_variant()).unwrap_or_default();
        let center = mount.get(&k.yaw_center_deg.to_variant());
        if center.is_none() || whose.stringify() != id {
            continue;
        }
        let limit = float(mount.get(&k.yaw_limit_deg.to_variant()), 180.0);
        let turned = basis.get_or_insert_with(|| {
            ride.node()
                .map_or(Basis::IDENTITY, |n| n.get_global_transform().basis)
                .rows
                .map(v3)
        });
        bears = bears && driver::bears(turned, yaw, pitch, float(center, 0.0), limit);
    }
    (Vector2::new(yaw, pitch), bears)
}

/// The route a game answered; `None` for "not this tick".
fn route(answer: &Variant) -> Option<Vec<Vec3>> {
    if answer.is_nil() {
        return None;
    }
    if let Ok(points) = answer.try_to::<PackedVector3Array>() {
        return Some(points.as_slice().iter().map(|&p| v3(p)).collect());
    }
    let points = answer.try_to::<AnyArray>().ok();
    let points = points.iter().flat_map(|all| all.iter_shared());
    Some(
        points
            .filter_map(|p| p.try_to::<Vector3>().ok())
            .map(v3)
            .collect(),
    )
}

/// Whether the vehicle's driver has a gun.
fn armed_driver(k: &Keys, def: &Gd<Object>) -> bool {
    read_array(def, &k.seats)
        .iter_shared()
        .filter_map(|seat| seat.try_to::<Option<Gd<Object>>>().ok().flatten())
        .find(|seat| read(seat, &k.drives))
        .is_some_and(|seat| read(&seat, &k.may_fire))
}

/// `clampf`, and 0 for what no body may be told.
fn sane(value: f64, low: f64, high: f64) -> f64 {
    let held = value.clamp(low, high);
    if held.is_finite() { held } else { 0.0 }
}

/// The metres to what the aircraft itself would hit on the way to each of `ends`, infinite for nothing.
fn clear(body: &Gd<RigidBody3D>, from: Vector3, ends: [Vec3; 5]) -> Clear {
    let mut past = Array::<Rid>::new();
    past.push(body.get_rid());
    let body = body.clone();
    for other in body.get_collision_exceptions().iter_shared() {
        past.push(other.get_rid());
    }
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_from(from);
    ray.set_collision_mask(body.get_collision_mask());
    ray.set_exclude(&past);
    let mut space = body
        .get_world_3d()
        .and_then(|world| world.get_direct_space_state());
    let [ahead, left, right, down, up] = ends.map(|end| {
        ray.set_to(vector(end));
        let hit = space.as_mut().map(|space| space.intersect_ray(&ray));
        hit.and_then(|hit| hit.get("position"))
            .and_then(|at| at.try_to::<Vector3>().ok())
            .map_or(f64::INFINITY, |at| f64::from(from.distance_to(at)))
    });
    Clear {
        ahead,
        left,
        right,
        down,
        up,
    }
}

fn say_stuck(position: Vector3, waypoint: i64, of: usize) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        let more = vdict! {
            "position" => position.snapped(Vector3::new(0.1, 0.1, 0.1)), "waypoint" => waypoint, "of" => of as i64,
        };
        let text = "a driven vehicle is stuck; reversing out";
        log.call(
            "debug",
            &["vehicle".to_variant(), text.to_variant(), more.to_variant()],
        );
    }
}

/// The crew's mind of `ride`, made the first time.
fn mind(k: &Keys, crew: &Gd<Object>, ride: &Ride) -> Gd<GSSimVehicleMind> {
    let mut all: VarDictionary = read(crew, &k.driving);
    let id = ride.of.get(&k.instance_id);
    if let Some(Ok(known)) = all.get(&id).map(|v| v.try_to::<Gd<GSSimVehicleMind>>()) {
        return known;
    }
    let mut made = GSSimVehicleMind::new_gd();
    made.bind_mut().ground = f64::from(ride.position().y);
    all.set(&id, &made);
    made
}

/// The pilot's stick onto `command`: to `to`, or round and at it when `hostile`. Whether a gun along the nose bears, true
/// for a helicopter, whose guns do not need it.
fn fly(
    k: &Keys,
    mind: &mut GSSimVehicleMind,
    ride: &Ride,
    to: Option<Vector3>,
    hostile: bool,
    delta: f64,
    command: &mut Gd<Object>,
) -> bool {
    let (Some(node), Some(body)) = (ride.node(), ride.body()) else {
        return false;
    };
    if mind.pilot.is_none() {
        mind.heli = held::<Object>(ride.of, &k.chassis).is_some_and(|c| c.has_method("rotor"));
        mind.pilot = Some(Pilot::new(mind.heli, mind.ground));
        mind.look = 0.0;
    }
    let position = ride.position();
    let basis = node.get_global_transform().basis.orthonormalized();
    let at = xf(&Transform3D::new(basis, position));
    mind.look -= delta;
    let looks = mind.look <= 0.0;
    if looks {
        mind.look = LOOK;
    }
    let Some(pilot) = mind.pilot.as_mut() else {
        return false;
    };
    if looks {
        let ends = pilot.looks(&at, v3(body.get_linear_velocity()));
        pilot.clear = clear(&body, position, ends);
    }
    let mode = match (to, hostile) {
        (None, _) => 0,
        (Some(_), false) => pilot::GOAL,
        (Some(_), true) => pilot::ENEMY,
    };
    let stick = pilot.fly(&at, v3(to.unwrap_or(position)), mode, delta);
    write(command, &k.throttle, stick.throttle);
    write(command, &k.pitch, stick.pitch);
    write(command, &k.roll, stick.roll);
    write(command, &k.yaw, stick.yaw);
    mind.heli || stick.bears
}

/// `GSVehicleDriver.drive` of the mind's route, onto `command`.
fn steer(k: &Keys, mind: &mut GSSimVehicleMind, ride: &Ride, delta: f64, command: &mut Gd<Object>) {
    let node = ride.lives().then(|| ride.node()).flatten();
    let (Some(node), Some(setup)) = (node, SETUP.with(|s| *s)) else {
        mind.drive.state = driver::IDLE;
        return;
    };
    let at = node.get_global_transform();
    let body = Body {
        position: v3(at.origin),
        forward: v3(-at.basis.col_c()),
        right: v3(at.basis.col_a()),
        velocity: v3(ride.velocity()),
    };
    let was = mind.drive.state;
    let stick = setup.drive(&mut mind.drive, &mind.route, &body, mind.asked, delta);
    if mind.drive.state == driver::REVERSING && was != driver::REVERSING {
        say_stuck(at.origin, mind.drive.index, mind.route.len());
    }
    mind.asked = sane(stick.throttle, -1.0, 1.0);
    write(command, &k.throttle, mind.asked);
    write(command, &k.steer, sane(stick.steer, -1.0, 1.0));
    write(command, &k.brake, sane(stick.brake, 0.0, 1.0));
    write(command, &k.handbrake, stick.handbrake);
}

/// A new route to `to`, when the game has one this tick.
fn reroute(
    k: &Keys,
    crew: &Gd<Object>,
    mind: &mut Gd<GSSimVehicleMind>,
    from: Vector3,
    to: Vector3,
) {
    let answer = match seam(crew, &k.path) {
        Some(ask) => route(&ask.call(&[from.to_variant(), to.to_variant()])),
        None => Some(Vec::new()),
    };
    let mut mind = mind.bind_mut();
    let Some(mut points) = answer else {
        mind.wait = RETRY;
        return;
    };
    if points.is_empty() {
        points.push(v3(to));
    }
    mind.wait = REPATH;
    mind.route = points;
    mind.drive = Drive {
        state: driver::DRIVING,
        ..Drive::default()
    };
}

/// One decision for `bot` in `seat`, the crew's own when its class has another `think`.
pub(crate) fn think(
    crew: &Gd<Object>,
    bot: &Variant,
    vehicle: &Gd<Object>,
    seat: &Variant,
    delta: f64,
) -> Act {
    if CREW.own(crew) == 0 {
        return stock(crew, bot, vehicle, seat, delta);
    }
    let name = KEYS.with(|k| k.think.clone());
    let asked = [
        bot.clone(),
        vehicle.to_variant(),
        seat.clone(),
        delta.to_variant(),
    ];
    let made = crew.clone().call(&name, &asked);
    let Ok(made) = made.try_to::<AnyDictionary>() else {
        return Act::default();
    };
    let yes = |name: &str| made.get(name).is_some_and(|v| v.booleanize());
    Act {
        command: made
            .get("command")
            .and_then(|v| v.try_to::<Option<Gd<Object>>>().ok().flatten()),
        aim: made.get("aim").and_then(|v| v.try_to().ok()),
        fire: yes("fire"),
        leave: yes("leave"),
    }
}

/// The game's seams are called with nothing of the mind borrowed.
fn stock(
    crew: &Gd<Object>,
    bot: &Variant,
    vehicle: &Gd<Object>,
    seat: &Variant,
    delta: f64,
) -> Act {
    KEYS.with(|k| {
        let mut act = Act::default();
        let Some(def) = held::<Object>(vehicle, &k.def) else {
            return act;
        };
        let Some(sits) = crate::vehicle_eye::seat_of(&def, seat) else {
            return act;
        };
        let ride = Ride {
            k,
            of: vehicle,
            own: INSTANCE.own(vehicle),
        };
        let fires: bool = read(&sits, &k.may_fire);
        let drives: bool = read(&sits, &k.drives);
        let mut enemy = None;
        if fires || drives || read(&sits, &k.may_aim) {
            enemy = seam(crew, &k.target)
                .map(|ask| ask.call(&[bot.clone(), ride.position().to_variant()]))
                .and_then(|at| at.try_to::<Vector3>().ok());
            if let Some(at) = enemy {
                let (aim, bears) = look(k, &ride, &def, seat, at);
                act.aim = Some(aim);
                act.fire = fires && bears;
            }
        }
        if !drives {
            return act;
        }
        let to = seam(crew, &k.goal)
            .map(|ask| ask.call(std::slice::from_ref(bot)))
            .and_then(|to| to.try_to::<Vector3>().ok());
        let Some(mut command) = COMMANDS
            .with(Clone::clone)
            .and_then(|mut made| made.call(&k.new, &[]).try_to::<Gd<Object>>().ok())
        else {
            return act;
        };
        act.command = Some(command.clone());
        let flies =
            seam(crew, &k.flies).is_some_and(|ask| ask.call(&[vehicle.to_variant()]).booleanize());
        let mut mind = mind(k, crew, &ride);
        if flies {
            let bears = fly(
                k,
                &mut mind.bind_mut(),
                &ride,
                enemy.or(to),
                enemy.is_some(),
                delta,
                &mut command,
            );
            act.fire = act.fire && bears;
            return act;
        }
        let wait = mind.bind().wait - delta;
        mind.bind_mut().wait = wait;
        if let Some(to) = to.filter(|_| wait <= 0.0) {
            reroute(k, crew, &mut mind, ride.position(), to);
        }
        let mut mind = mind.bind_mut();
        let arrived = mind.drive.state == driver::ARRIVED;
        if arrived || mind.drive.index >= mind.route.len() as i64 {
            write(&mut command, &k.brake, 1.0f64);
            // A transport empties where it was going; a gun platform stays and fights.
            act.leave = arrived && !armed_driver(k, &def) && act.aim.is_none();
            return act;
        }
        steer(k, &mut mind, &ride, delta, &mut command);
        act
    })
}

#[godot_api]
impl GSSimVehicleMind {
    /// `GSVehicleCrew.board`: `{vehicle, seat}`, or `{}`.
    #[func]
    fn board_for(
        mut crew: Gd<Object>,
        at: Vector3,
        team: GString,
        vehicles: AnyArray,
        may_drive: bool,
        may_ride: bool,
    ) -> VarDictionary {
        crate::calls::hit("GSSimVehicleMind.board_for");
        let asks = crew.get("is_person").to::<Callable>();
        let known = asks.is_valid();
        let mut person = |id: Variant| known && asks.call(&[id]).booleanize();
        let team = team.to_string();
        choose(
            &mut crew,
            at,
            &team,
            &vehicles,
            may_drive,
            may_ride,
            &mut person,
        )
        .map_or_else(
            VarDictionary::new,
            |(vehicle, seat)| vdict! { "vehicle" => &vehicle, "seat" => &seat },
        )
    }

    /// `GSVehicleCrew.pick_seat`: a gun first, then any other, the driver's only when `may_drive` (and first when nobody
    /// is in yet). Empty for none.
    #[func]
    fn seat_for(vehicle: Gd<Object>, may_drive: bool) -> StringName {
        crate::calls::hit("GSSimVehicleMind.seat_for");
        let empty = read_dict(&vehicle, &"occupants".into()).is_empty();
        pick(&vehicle, may_drive, empty).unwrap_or_default()
    }

    /// `GSVehicleCrew.think`: `{command, aim, fire, leave}` for `bot` in `seat`, `crew` holding the game's seams.
    #[func]
    fn think(
        crew: Gd<Object>,
        bot: StringName,
        vehicle: Gd<Object>,
        seat: StringName,
        delta: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimVehicleMind.think");
        let act = stock(
            &crew,
            &bot.to_variant(),
            &vehicle,
            &seat.to_variant(),
            delta,
        );
        let aim = act.aim.map_or_else(Variant::nil, |aim| aim.to_variant());
        let command = act.command.map_or_else(Variant::nil, |c| c.to_variant());
        vdict! { "command" => &command, "aim" => &aim, "fire" => act.fire, "leave" => act.leave }
    }
}

pub(crate) fn driver(vehicle: &mut Gd<Object>) -> String {
    if !INSTANCE.extends(vehicle) || INSTANCE.own(vehicle) & 16 != 0 {
        return vehicle.call("driver", &[]).to_string();
    }
    let Some(def) = held::<Object>(vehicle, &"def".into()) else {
        return String::new();
    };
    let seats = read_array(&def, &"seats".into());
    let occupants = read_dict(vehicle, &"occupants".into());
    for seat in seats
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Object>>().ok())
    {
        if read::<bool>(&seat, &"drives".into())
            && let Some(id) = occupants.get(&seat.get("id"))
        {
            return id.to_string();
        }
    }
    String::new()
}

fn pick(vehicle: &Gd<Object>, may_drive: bool, empty: bool) -> Option<StringName> {
    let def = held::<Object>(vehicle, &"def".into())?;
    let seats = read_array(&def, &"seats".into());
    let occupants = read_dict(vehicle, &"occupants".into());
    let mut first = [None, None, None];
    for seat in seats
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Object>>().ok())
    {
        let id = seat.get("id");
        if occupants.contains_key(&id) {
            continue;
        }
        let kind = if read::<bool>(&seat, &"drives".into()) {
            2
        } else if read::<bool>(&seat, &"may_fire".into()) {
            0
        } else {
            1
        };
        if first[kind].is_none() {
            first[kind] = id
                .try_to_relaxed::<StringName>()
                .ok()
                .filter(|v| !v.is_empty())
        }
    }
    if may_drive && empty && first[2].is_some() {
        return first[2].take();
    }
    if !may_drive {
        first[2] = None
    }
    first.into_iter().flatten().next()
}

pub(crate) fn board(
    crew: &mut Gd<Object>,
    at: Vector3,
    team: &str,
    vehicles: AnyArray,
    drive: bool,
    ride: bool,
    person: &mut impl FnMut(Variant) -> bool,
) -> Option<(Gd<Object>, StringName)> {
    if !CREW.extends(crew) || CREW.own(crew) & 2 != 0 {
        let found = crew
            .call(
                "board",
                &[
                    at.to_variant(),
                    team.to_variant(),
                    vehicles.to_variant(),
                    drive.to_variant(),
                    ride.to_variant(),
                ],
            )
            .try_to::<VarDictionary>()
            .ok()?;
        return Some((
            found.get("vehicle")?.try_to().ok()?,
            found.get("seat")?.try_to_relaxed().ok()?,
        ));
    }
    choose(crew, at, team, &vehicles, drive, ride, person)
}

/// The vehicle and seat worth walking to: a person's vehicle beats a bot's, a bot's beats an empty one, nearer beats
/// farther. A bot walks 30 m to join somebody and 20 m to an empty one.
fn choose(
    crew: &mut Gd<Object>,
    at: Vector3,
    team: &str,
    vehicles: &AnyArray,
    drive: bool,
    ride: bool,
    person: &mut impl FnMut(Variant) -> bool,
) -> Option<(Gd<Object>, StringName)> {
    let told = CREW.own(crew) & 4 != 0;
    let mut best = None;
    let mut score = f64::INFINITY;
    for vehicle in vehicles
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Object>>().ok())
    {
        let own = INSTANCE.own(&vehicle);
        let side = read_dict(&vehicle, &"meta".into())
            .get(&StringName::from("team").to_variant())
            .map_or_else(String::new, |v| v.to_string());
        if !side.is_empty() && side != team {
            continue;
        }
        let occupants = read_dict(&vehicle, &"occupants".into());
        let empty = occupants.is_empty();
        if (empty && !drive) || (!empty && !ride) {
            continue;
        }
        let distance = KEYS.with(|k| {
            let vehicle = Ride {
                k,
                of: &vehicle,
                own,
            };
            vehicle
                .lives()
                .then(|| f64::from(at.distance_to(vehicle.position())))
        });
        let Some(distance) = distance else { continue };
        if distance > if empty { 20.0 } else { 30.0 } {
            continue;
        }
        let seat = if told {
            crew.call("pick_seat", vslice![vehicle, drive])
                .try_to_relaxed::<StringName>()
                .ok()
                .filter(|seat| !seat.is_empty())
        } else {
            pick(&vehicle, drive, empty)
        };
        let Some(seat) = seat else {
            continue;
        };
        let rank = if empty {
            2000.0
        } else if occupants.iter_shared().any(|(_, id)| person(id)) {
            0.0
        } else {
            1000.0
        };
        if rank + distance < score {
            score = rank + distance;
            best = Some((vehicle, seat));
        }
    }
    best
}

pub(crate) fn destructible(vehicle: &mut Gd<Object>) -> bool {
    if !INSTANCE.extends(vehicle) || INSTANCE.own(vehicle) & 128 != 0 {
        return vehicle.call("is_destructible", &[]).booleanize();
    }
    held::<Object>(vehicle, &"def".into())
        .is_some_and(|def| number(&def, &"max_health".into()) > 0.0)
}
