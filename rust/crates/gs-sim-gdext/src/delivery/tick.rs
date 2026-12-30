//! The authority's walk over the drivers, once a tick: what the road does to each truck, what each load loses, and
//! who fell, crashed, hung or arrived. Everything that is a rule of the game (paying, putting a truck back, laying a
//! crash floor, dropping a boulder) comes back as a list for the script to apply, in the order it happened.

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary, VarArray, vslice};
use godot::classes::{Node3D, RigidBody3D, VehicleWheel3D};
use godot::prelude::*;
use gs_sim_road::{forward_of, right_of};

use super::slosh::GSSimTankSlosh;
use crate::names::{held, names, read, write};
use crate::road::GSSimRoad;
use crate::vehicle::{v3, vector};
use crate::vehicle_haul::{GSSimBridgeDecks, GSSimTrailerRoll};

type Obj = Gd<Object>;

/// A trip's state, in the script's order.
const HOLD: i64 = 0;
const DRIVING: i64 = 1;
const FALLEN: i64 = 2;
const DELIVERED: i64 = 3;

/// The sky's kinds, in `DdWeather`'s order.
const RAIN: i64 = 1;
const SNOW: i64 = 2;

/// The wreck's phases, in `GSVehicleWreck`'s order.
const WHOLE: i64 = 0;
const BURNING: i64 = 2;

/// Below this a roaming truck is out of the world.
const FLOOR: f32 = -12.0;
/// How long a boulder lasts, in seconds.
const BOULDER_LIFE: f64 = 14.0;
/// How wide the window is in which a site sees a truck coming, in metres.
const SITE_WINDOW: f64 = 12.0;
/// The upright part under which a truck lies on its side or roof.
const FLIPPED: f32 = 0.34;

names!(Keys {
    drivers,
    config,
    boulders,
    disasters,
    weather,
    forced_weather,
    harm_gate,
    tick,
    tick_rate,
    _now,
    truck,
    trailer,
    trip,
    command,
    on_foot,
    upset,
    ghost_until,
    walker,
    walk_at,
    route_id,
    state,
    wait,
    seconds,
    hint,
    distance,
    furthest,
    stage,
    cargo,
    fragile,
    flipped_for,
    hung_for,
    wreck_for,
    washboard,
    met,
    chaos_units,
    last_velocity,
    accel,
    chassis,
    wreck,
    phase,
    slosh,
    grip,
    wind_scale,
    half_length,
    roll,
    brake,
    _wheels,
    drive,
    set_grip,
    manager,
    active,
    wind_at,
    road_native,
    decks,
});

/// The rules the tick reads, taken from the config once a tick.
struct Rules {
    fall_depth: f64,
    crash_depth: f64,
    wreck_seconds: f64,
    hung_seconds: f64,
    flipped_seconds: f64,
    snow_grip: f64,
    rain_grip: f64,
    storm_grip: f64,
    ice_grip: f64,
    gravel_grip: f64,
    gravel_jolt: f64,
    wind: f64,
    storm_gust: f64,
    ice_chaos: f64,
    /// Snow, rain, wind, storm, fog.
    chaos: [f64; 5],
    knock_threshold: f64,
    knock_loss: f64,
    shift_threshold: f64,
    shift_loss: f64,
    boulders: bool,
    trigger: f64,
    cooldown: f64,
}

impl Rules {
    fn of(config: &Obj) -> Self {
        let n = |name: &str| {
            let v = config.get(name);
            v.try_to::<f64>()
                .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
                .unwrap_or(0.0)
        };
        Self {
            fall_depth: n("fall_depth"),
            crash_depth: n("crash_depth"),
            wreck_seconds: n("wreck_seconds"),
            hung_seconds: n("hung_respawn_seconds"),
            flipped_seconds: n("flipped_respawn_seconds"),
            snow_grip: n("snow_grip"),
            rain_grip: n("rain_grip"),
            storm_grip: n("storm_grip"),
            ice_grip: n("ice_grip"),
            gravel_grip: n("gravel_grip"),
            gravel_jolt: n("gravel_jolt"),
            wind: n("wind_strength"),
            storm_gust: n("storm_gust"),
            ice_chaos: n("ice_chaos"),
            chaos: [
                n("snow_chaos"),
                n("rain_chaos"),
                n("wind_chaos"),
                n("storm_chaos"),
                n("fog_chaos"),
            ],
            knock_threshold: n("knock_threshold"),
            knock_loss: n("knock_loss_per_speed"),
            shift_threshold: n("shift_threshold"),
            shift_loss: n("shift_loss_rate"),
            boulders: config.get("boulders_enabled").try_to().unwrap_or(false),
            trigger: n("boulder_trigger_distance"),
            cooldown: n("boulder_cooldown_seconds"),
        }
    }
}

/// The weather over one stretch.
#[derive(Clone, Copy, Default)]
struct Sky {
    kind: i64,
    wind: bool,
    storm: bool,
    fog: bool,
}

impl Sky {
    fn of(row: &AnyDictionary) -> Self {
        let flag = |name: &str| {
            row.get(&name.to_variant())
                .and_then(|v| v.try_to::<bool>().ok())
                .unwrap_or(false)
        };
        Self {
            kind: row
                .get(&"sky".to_variant())
                .and_then(|v| v.try_to::<i64>().ok())
                .unwrap_or(0),
            wind: flag("wind"),
            storm: flag("storm"),
            fog: flag("fog"),
        }
    }
}

/// A named stretch of a road, with the two draws its wind blows by.
struct Zone {
    name: String,
    key: Variant,
    side: f64,
    phase: f64,
    sky: Sky,
}

impl Zone {
    /// How hard the wind blows across the road now, -1 to 1.
    fn gust(&self, seconds: f64) -> f64 {
        let swell = 0.55 + 0.45 * (seconds * 0.35 + self.phase * std::f64::consts::TAU).sin();
        let gusts = ((seconds * 1.7).sin() * (seconds * 0.61 + 1.3).sin()).max(0.0);
        self.side * (swell * 0.6 + gusts * 0.8).clamp(0.0, 1.0)
    }
}

struct Site {
    d: f64,
    falls: i64,
    cooling: f64,
}

struct Route {
    node: Gd<Node3D>,
    road: Gd<GSSimRoad>,
    decks: Option<Gd<GSSimBridgeDecks>>,
    zone_of: Vec<i32>,
    zones: Vec<Zone>,
    /// Distance, lateral, length, width.
    ice: Vec<[f64; 4]>,
    /// Distance, length.
    gravel: Vec<[f64; 2]>,
    checkpoints: Vec<f64>,
    sites: Vec<Site>,
}

impl Route {
    fn zone(&self, index: i64) -> Option<&Zone> {
        let segment = *self.zone_of.get(usize::try_from(index).ok()?)?;
        self.zones.get(usize::try_from(segment).ok()?)
    }
}

/// One driver on the road, as the parts of a tick need them.
struct Seat {
    key: Variant,
    trip: Obj,
    truck: Gd<RigidBody3D>,
    trailer: Option<Obj>,
    wrecked: bool,
}

/// What the whole tick shares.
struct Scene {
    rules: Rules,
    now: f64,
    seconds: f64,
    gate: Callable,
    disasters: Option<Obj>,
}

impl Scene {
    fn harmable(&self, key: &Variant) -> bool {
        !self.gate.is_valid() || self.gate.call(std::slice::from_ref(key)).booleanize()
    }
}

/// Somebody on foot, as the toys feel them, metres.
const WALKER_RADIUS: f64 = 0.35;
const WALKER_HEIGHT: f64 = 1.8;

/// The delivery game's tick for every driver at once.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeliveryTick {
    n: Keys,
    routes: HashMap<StringName, Route>,
    held: Option<Obj>,
    empty: Option<Obj>,
    /// Where each walker's feet were last tick.
    feet: HashMap<InstanceId, Vector3>,
    /// The seed and the ids of each road, its samples and its decks, as last told.
    told: Vec<i64>,
}

#[godot_api]
impl GSSimDeliveryTick {
    /// The two commands the tick gives by itself: brakes on, and nothing at all.
    #[func]
    fn setup(&mut self, held: Obj, empty: Obj) {
        self.held = Some(held);
        self.empty = Some(empty);
    }

    #[func]
    fn clear_routes(&mut self) {
        self.routes.clear();
    }

    /// Whether the roads are others than at the last call: one was added, went or was rebuilt, or the seed changed.
    /// Asked once a tick; the script then tells each road again with `clear_routes` and `set_route`.
    #[func]
    fn routes_stale(&mut self, seed: i64, routes: AnyDictionary) -> bool {
        crate::calls::hit("GSSimDeliveryTick.routes_stale");
        let id_of = |value: Variant| -> i64 {
            value
                .try_to::<Obj>()
                .map_or(0, |object| object.instance_id().to_i64())
        };
        let mut told = Vec::with_capacity(1 + routes.len() * 3);
        told.push(seed);

        for road in routes.values_array().iter_shared() {
            let Ok(mut road) = road.try_to::<Obj>() else {
                continue;
            };
            let sampled = road.call(&self.n.road_native, &[]);
            told.push(road.instance_id().to_i64());
            told.push(id_of(sampled));
            told.push(id_of(road.get(&self.n.decks)));
        }

        if told == self.told {
            return false;
        }

        self.told = told;
        true
    }

    /// Every boulder site forgets its falls and its rest.
    #[func]
    fn clear_sites(&mut self) {
        for site in self.routes.values_mut().flat_map(|r| &mut r.sites) {
            site.falls = 0;
            site.cooling = 0.0;
        }
    }

    /// One road. `facts` holds `zone_of` (a zone per sample), `zones`, `gusts` (two draws a zone), `ice` (rows of
    /// four), `gravel` (rows of two), `checkpoints` and `sites`.
    #[func]
    fn set_route(
        &mut self,
        id: StringName,
        node: Gd<Node3D>,
        road: Gd<GSSimRoad>,
        decks: Option<Gd<GSSimBridgeDecks>>,
        facts: VarDictionary,
    ) {
        let list = |name: &str| -> Vec<f64> {
            facts
                .get(name)
                .and_then(|v| v.try_to::<PackedFloat64Array>().ok())
                .map(|a| a.to_vec())
                .unwrap_or_default()
        };
        let gusts = list("gusts");
        let named: PackedStringArray = facts
            .get("zones")
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        let zones = named
            .as_slice()
            .iter()
            .enumerate()
            .map(|(i, name)| Zone {
                name: name.to_string(),
                key: GString::from(format!("{id}|{name}").as_str()).to_variant(),
                side: if gusts.get(i * 2).copied().unwrap_or(0.0) < 0.5 {
                    1.0
                } else {
                    -1.0
                },
                phase: gusts.get(i * 2 + 1).copied().unwrap_or(0.0),
                sky: Sky::default(),
            })
            .collect();
        let zone_of: PackedInt32Array = facts
            .get("zone_of")
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        let route = Route {
            node,
            road,
            decks,
            zone_of: zone_of.to_vec(),
            zones,
            ice: list("ice")
                .as_chunks::<4>()
                .0
                .iter()
                .map(|r| [r[0], r[1], r[2], r[3]])
                .collect(),
            gravel: list("gravel")
                .as_chunks::<2>()
                .0
                .iter()
                .map(|r| [r[0], r[1]])
                .collect(),
            checkpoints: list("checkpoints"),
            sites: list("sites")
                .into_iter()
                .map(|d| Site {
                    d,
                    falls: 0,
                    cooling: 0.0,
                })
                .collect(),
        };
        self.routes.insert(id, route);
    }

    /// Where every truck and trailer is, seen from `origin`: what a road's own traffic gives way to.
    #[func]
    fn bodies(&self, game: Obj, origin: Vector3) -> PackedVector3Array {
        crate::calls::hit("GSSimDeliveryTick.bodies");
        let k = &self.n;
        let mut out = PackedVector3Array::new();
        for (_, driver) in drivers_of(&game, k) {
            for name in [&k.truck, &k.trailer] {
                if let Some(body) = held::<Node3D>(&driver, name)
                    && body.is_inside_tree()
                {
                    out.push(body.get_global_position() - origin);
                }
            }
        }
        out
    }

    /// One tick of every truck and every boulder. Returns rows for the script, in order: `[what, key or route, ...]`
    /// with what one of `put_at`, `crash`, `stage`, `fall`, `deliver`, `unghost`, `respawn`, `boulder`,
    /// `boulder_gone` and `bridges`.
    #[func]
    fn step(&mut self, game: Obj, delta: f64) -> VarArray {
        crate::calls::hit("GSSimDeliveryTick.step");
        let mut out = VarArray::new();
        let k = &self.n;
        let Some(config) = held::<Object>(&game, &k.config) else {
            return out;
        };
        let rate = f64::max(read::<i64>(&game, &k.tick_rate) as f64, 1.0);
        let disasters = held::<Object>(&game, &k.disasters).filter(|d| {
            // Nothing blows while no storm is up, which is nearly always.
            held::<Object>(d, &k.manager).is_some_and(|mut m| {
                m.call(&k.active, &[])
                    .try_to::<AnyArray>()
                    .is_ok_and(|a| !a.is_empty())
            })
        });
        let scene = Scene {
            rules: Rules::of(&config),
            now: read(&game, &k._now),
            seconds: read::<i64>(&game, &k.tick) as f64 / rate,
            gate: game
                .get(&k.harm_gate)
                .try_to()
                .unwrap_or_else(|_| Callable::invalid()),
            disasters,
        };
        self.read_weather(&game);
        let drivers = drivers_of(&game, &self.n);
        for (key, driver) in &drivers {
            let k = &self.n;
            let Some(truck) = held::<RigidBody3D>(driver, &k.truck) else {
                continue;
            };
            match held::<Object>(driver, &k.trip) {
                Some(trip) => {
                    let wrecked = held::<Object>(&truck, &k.wreck)
                        .is_some_and(|w| read::<i64>(&w, &k.phase) != WHOLE);
                    let seat = Seat {
                        key: key.clone(),
                        trip,
                        truck,
                        trailer: held(driver, &k.trailer),
                        wrecked,
                    };
                    self.step_road(&scene, driver.clone(), seat, &drivers, delta, &mut out);
                }
                None => self.step_roaming(&scene, key, driver.clone(), truck, delta, &mut out),
            }
        }
        self.step_boulders(&scene, &game, &drivers, delta, &mut out);
        for (id, route) in &self.routes {
            if let Some(decks) = &route.decks {
                let moved = decks.bind().bridge_changes();
                if !moved.is_empty() {
                    out.push(&varray!["bridges", id, &moved].to_variant());
                }
            }
        }
        out
    }

    /// The people on foot walk into `toys` (a `GSPropBodyBox`), all in one `push_all`. Somebody who has just stepped
    /// down starts at rest. How many toys it moved.
    #[func]
    fn push_walkers(&mut self, game: Obj, delta: f64, mut toys: Obj) -> i64 {
        crate::calls::hit("GSSimDeliveryTick.push_walkers");
        let mut feet = PackedVector3Array::new();
        let mut velocities = PackedVector3Array::new();
        let mut now = HashMap::new();
        for (_, driver) in drivers_of(&game, &self.n) {
            if !read::<bool>(&driver, &self.n.on_foot)
                || held::<Object>(&driver, &self.n.walker).is_none()
            {
                continue;
            }
            let at: Vector3 = read(&driver, &self.n.walk_at);
            let id = driver.instance_id();
            let was = self.feet.get(&id).copied().unwrap_or(at);
            now.insert(id, at);
            feet.push(at);
            velocities.push((at - was) / delta.max(1e-4) as f32);
        }
        self.feet = now;
        if feet.is_empty() {
            return 0;
        }
        let (radii, heights) = (
            PackedFloat64Array::from([WALKER_RADIUS]),
            PackedFloat64Array::from([WALKER_HEIGHT]),
        );
        toys.call("push_all", vslice![feet, velocities, radii, heights])
            .try_to::<i64>()
            .unwrap_or(0)
    }

    /// What a trip meets for the first time in a stretch, paid in `chaos` (snow, rain, wind, storm, fog). True when
    /// any of it is new.
    #[func]
    fn meet(
        &self,
        trip: Obj,
        zone: GString,
        weather: AnyDictionary,
        chaos: PackedFloat64Array,
    ) -> bool {
        let mut pay = [0.0; 5];
        for (to, from) in pay.iter_mut().zip(chaos.as_slice()) {
            *to = *from;
        }
        self.met(trip, &zone.to_string(), Sky::of(&weather), &pay)
    }
}

impl GSSimDeliveryTick {
    fn met(&self, mut trip: Obj, zone: &str, sky: Sky, chaos: &[f64; 5]) -> bool {
        if sky.kind == 0 && !sky.wind && !sky.storm && !sky.fog {
            return false;
        }
        let Ok(mut met) = trip.get(&self.n.met).try_to::<VarDictionary>() else {
            return false;
        };
        let mut paid = 0.0;
        let mut fresh = false;
        let mut once = |on: bool, what: &str, pay: f64| {
            let key = GString::from(format!("{zone}|{what}").as_str());
            if on && !met.contains_key(&key) {
                met.set(&key, true);
                paid += pay;
                fresh = true;
            }
        };
        let sky_pay = if sky.kind == SNOW { chaos[0] } else { chaos[1] };
        once(sky.kind != 0, &sky.kind.to_string(), sky_pay);
        once(sky.wind, "wind", chaos[2]);
        once(sky.storm, "storm", chaos[3]);
        once(sky.fog, "fog", chaos[4]);
        if fresh {
            let was: f64 = read(&trip, &self.n.chaos_units);
            write(&mut trip, &self.n.chaos_units, was + paid);
        }
        fresh
    }

    fn read_weather(&mut self, game: &Obj) {
        let dict = |name: &StringName| game.get(name).try_to::<AnyDictionary>().ok();
        let forced = dict(&self.n.forced_weather)
            .filter(|d| !d.is_empty())
            .map(|d| Sky::of(&d));
        let weather = dict(&self.n.weather);
        for zone in self.routes.values_mut().flat_map(|r| &mut r.zones) {
            zone.sky = forced.unwrap_or_else(|| {
                weather
                    .as_ref()
                    .and_then(|w| w.get(&zone.key))
                    .and_then(|v| v.try_to::<AnyDictionary>().ok())
                    .map(|d| Sky::of(&d))
                    .unwrap_or_default()
            });
        }
    }

    /// The truck's own drive, then the liquid behind it.
    fn drive(&self, truck: &Gd<RigidBody3D>, command: &Variant, delta: f64) {
        if let Some(mut chassis) = held::<Object>(truck, &self.n.chassis) {
            chassis.call(&self.n.drive, &[command.clone(), delta.to_variant()]);
        }
        if let Some(mut slosh) = held::<GSSimTankSlosh>(truck, &self.n.slosh) {
            slosh.bind_mut().step(truck.clone(), delta);
        }
    }

    fn step_roaming(
        &self,
        scene: &Scene,
        key: &Variant,
        mut driver: Obj,
        truck: Gd<RigidBody3D>,
        delta: f64,
        out: &mut VarArray,
    ) {
        let k = &self.n;
        let command = if read(&driver, &k.on_foot) {
            self.held.to_variant()
        } else {
            driver.get(&k.command)
        };
        self.drive(&truck, &command, delta);
        let mut upset = if flipped(&truck) && truck.get_linear_velocity().length() < 2.0 {
            read::<f64>(&driver, &k.upset) - delta
        } else {
            scene.rules.flipped_seconds
        };
        if truck.get_global_position().y < FLOOR || upset <= 0.0 {
            upset = scene.rules.flipped_seconds;
            out.push(&varray!["respawn", key].to_variant());
        }
        write(&mut driver, &k.upset, upset);
    }

    fn step_road(
        &self,
        scene: &Scene,
        mut driver: Obj,
        seat: Seat,
        drivers: &[(Variant, Obj)],
        delta: f64,
        out: &mut VarArray,
    ) {
        let k = &self.n;
        let mut trip = seat.trip.clone();
        let Some(route) = self.routes.get(&read::<StringName>(&trip, &k.route_id)) else {
            return;
        };
        let key = &seat.key;
        let ghost: f64 = read(&driver, &k.ghost_until);
        if ghost > 0.0 && scene.now >= ghost && self.is_clear(&driver, &seat.truck, drivers) {
            write(&mut driver, &k.ghost_until, 0.0);
            out.push(&varray!["unghost", key].to_variant());
        }
        match read::<i64>(&trip, &k.state) {
            state @ (HOLD | FALLEN) => {
                let wait = read::<f64>(&trip, &k.wait) - delta;
                write(&mut trip, &k.wait, wait);
                if state == HOLD {
                    self.drive(&seat.truck, &self.held.to_variant(), delta);
                }
                if wait <= 0.0 {
                    write(&mut trip, &k.state, DRIVING);
                    if state == FALLEN {
                        out.push(&varray!["put_at", key].to_variant());
                    }
                }
                return;
            }
            DELIVERED => {
                self.drive(&seat.truck, &self.held.to_variant(), delta);
                return;
            }
            _ => {}
        }
        let seconds: f64 = read(&trip, &k.seconds);
        write(&mut trip, &k.seconds, seconds + delta);
        let command = driver.get(&k.command);
        let given = if seat.wrecked {
            self.empty.to_variant()
        } else {
            command.clone()
        };
        self.drive(&seat.truck, &given, delta);
        let roll = seat
            .trailer
            .as_ref()
            .and_then(|t| held::<GSSimTrailerRoll>(t, &k.roll));
        if let Some(mut roll) = roll.clone() {
            let brake = command
                .try_to::<Obj>()
                .map_or(0.0, |c| read::<f64>(&c, &k.brake));
            roll.bind_mut().set_braking(brake, delta);
        }

        let at = seat.truck.get_global_position();
        let local = at - route.node.get_position();
        let p = v3(local);
        let on = {
            let guard = route.road.bind();
            let road = guard.road();
            let hint = road.nearest_index(p, read(&trip, &k.hint));
            let i = usize::try_from(hint).unwrap_or(0);
            let (Some(point), Some(yaw), Some(d)) =
                (road.points.get(i), road.yaws.get(i), road.distances.get(i))
            else {
                return;
            };
            let yaw = f64::from(*yaw);
            let off = p - *point;
            let length = road.length();
            let distance = (f64::from(*d) + f64::from(forward_of(yaw).dot(off))).clamp(0.0, length);
            Place {
                hint,
                distance,
                lateral: f64::from(right_of(yaw).dot(off)),
                side: vector(right_of(yaw)),
                length,
                height: point.y,
                zone: road.index_at_distance(distance),
            }
        };
        let furthest = read::<f64>(&trip, &k.furthest).max(on.distance);
        write(&mut trip, &k.hint, on.hint);
        write(&mut trip, &k.distance, on.distance);
        write(&mut trip, &k.furthest, furthest);
        self.road_conditions(scene, route, &seat, &on, local, roll, delta);
        self.cargo_knock(scene, &seat, delta);

        let reached = route
            .checkpoints
            .iter()
            .filter(|c| on.distance >= **c)
            .count() as i64;
        if reached > read::<i64>(&trip, &k.stage) && on.distance <= furthest + 1.0 {
            write(&mut trip, &k.stage, reached);
            out.push(&varray!["stage", key, reached].to_variant());
        }

        let rules = &scene.rules;
        let below = f64::from(route.node.get_position().y + on.height - at.y);
        let wreck = held::<Object>(&seat.truck, &k.wreck);
        if let Some(wreck) = &wreck
            && (seat.wrecked || (rules.crash_depth > 0.0 && below > rules.crash_depth))
        {
            if !seat.wrecked {
                out.push(&varray!["crash", key].to_variant());
            }
            let mut burning: f64 = read(&trip, &k.wreck_for);
            if read::<i64>(wreck, &k.phase) == BURNING {
                burning += delta;
                write(&mut trip, &k.wreck_for, burning);
            }
            if burning >= rules.wreck_seconds {
                out.push(&varray!["fall", key, "fell"].to_variant());
            }
            return;
        }
        if below > rules.fall_depth {
            out.push(&varray!["fall", key, "fell"].to_variant());
            return;
        }
        if let Some(why) = self.stuck(rules, &seat, delta) {
            out.push(&varray!["fall", key, why].to_variant());
            return;
        }
        if on.distance >= on.length - 2.0 {
            out.push(&varray!["deliver", key].to_variant());
        }
    }

    /// Whether nobody else's truck is close enough to be touched by this one.
    fn is_clear(&self, driver: &Obj, truck: &Gd<RigidBody3D>, drivers: &[(Variant, Obj)]) -> bool {
        let k = &self.n;
        let at = truck.get_global_position();
        let half: f64 = read(truck, &k.half_length);
        drivers.iter().filter(|(_, d)| d != driver).all(|(_, d)| {
            held::<RigidBody3D>(d, &k.truck).is_none_or(|other| {
                let far = half + read::<f64>(&other, &k.half_length) + 1.0;
                f64::from(at.distance_to(other.get_global_position())) >= far
            })
        })
    }

    /// Hung on something with its wheels in the air, or lying on its side, for long enough to be put back.
    fn stuck(&self, rules: &Rules, seat: &Seat, delta: f64) -> Option<&'static str> {
        let k = &self.n;
        let mut trip = seat.trip.clone();
        let speed = seat.truck.get_linear_velocity().length();
        let hung = speed < 1.0 && {
            let wheels: AnyArray = seat.truck.get(&k._wheels).try_to().ok()?;
            let down = wheels
                .iter_shared()
                .filter_map(|w| w.try_to::<Gd<VehicleWheel3D>>().ok())
                .filter(|w| w.is_in_contact())
                .count();
            down + 1 < wheels.len()
        };
        let mut clock = |name: &StringName, on: bool| {
            let was: f64 = read(&trip, name);
            let now = if on { was + delta } else { 0.0 };
            if now != was {
                write(&mut trip, name, now);
            }
            now
        };
        if clock(&k.hung_for, hung) >= rules.hung_seconds && hung {
            return Some("hung");
        }
        let over = flipped(&seat.truck) && speed < 2.0;
        (clock(&k.flipped_for, over) >= rules.flipped_seconds && over).then_some("flipped")
    }

    /// The load's hard knocks and its slow shifting.
    fn cargo_knock(&self, scene: &Scene, seat: &Seat, delta: f64) {
        let k = &self.n;
        let rules = &scene.rules;
        let mut trip = seat.trip.clone();
        let v = seat.truck.get_linear_velocity();
        let dv = v - read::<Vector3>(&trip, &k.last_velocity);
        write(&mut trip, &k.last_velocity, v);
        let fragile: f64 = read(&trip, &k.fragile);
        let hard = f64::from(dv.length());
        let threshold = rules.knock_threshold / fragile;
        let knocked = hard > threshold;
        let pull = if knocked {
            Vector3::ZERO
        } else {
            Vector3::new(dv.x, 0.0, dv.z) / delta.max(1e-4) as f32
        };
        let accel =
            read::<Vector3>(&trip, &k.accel).lerp(pull, (1.0 - (-4.0 * delta).exp()) as f32);
        write(&mut trip, &k.accel, accel);
        let shift = (f64::from(accel.length()) - rules.shift_threshold / fragile.max(0.1)).max(0.0);
        let mut lost = shift * rules.shift_loss * fragile * delta;
        if knocked {
            lost += (hard - threshold) * rules.knock_loss * fragile;
        }
        if lost > 0.0 && !seat.wrecked && scene.harmable(&seat.key) {
            let cargo: f64 = read(&trip, &k.cargo);
            write(&mut trip, &k.cargo, (cargo - lost).max(0.0));
        }
    }

    /// The weather, the ice, the gravel, the bridges and the wind, on one truck.
    #[allow(clippy::too_many_arguments)]
    fn road_conditions(
        &self,
        scene: &Scene,
        route: &Route,
        seat: &Seat,
        on: &Place,
        local: Vector3,
        roll: Option<Gd<GSSimTrailerRoll>>,
        delta: f64,
    ) {
        let k = &self.n;
        let rules = &scene.rules;
        let mut trip = seat.trip.clone();
        let mut truck = seat.truck.clone();
        let zone = route.zone(on.zone);
        let sky = zone.map(|z| z.sky).unwrap_or_default();
        let mass = f64::from(truck.get_mass());
        let speed = f64::from(
            -truck
                .get_global_basis()
                .col_c()
                .dot(truck.get_linear_velocity()),
        );

        let mut grip = match sky.kind {
            SNOW => rules.snow_grip,
            RAIN if sky.storm => rules.rain_grip * rules.storm_grip,
            RAIN => rules.rain_grip,
            _ => 1.0,
        };
        let near = |d: f64, length: f64| (on.distance - d).abs() <= length * 0.5;
        if route
            .ice
            .iter()
            .any(|r| near(r[0], r[2]) && (on.lateral - r[1]).abs() <= r[3] * 0.5)
        {
            grip = grip.min(rules.ice_grip);
            if let Ok(mut met) = trip.get(&k.met).try_to::<VarDictionary>()
                && !met.contains_key("ice")
            {
                met.set("ice", true);
                let was: f64 = read(&trip, &k.chaos_units);
                write(&mut trip, &k.chaos_units, was + rules.ice_chaos);
            }
        }
        if route.gravel.iter().any(|r| near(r[0], r[1])) {
            grip = grip.min(rules.gravel_grip);
            let mut left = read::<f64>(&trip, &k.washboard) - delta;
            if left <= 0.0 {
                left = 0.22;
                let jolt = rules.gravel_jolt * speed.abs() * mass;
                truck.apply_central_impulse(Vector3::UP * jolt as f32);
            }
            write(&mut trip, &k.washboard, left);
        }
        if let Some(decks) = &route.decks {
            let towed = seat
                .trailer
                .as_ref()
                .and_then(|t| t.clone().try_cast::<RigidBody3D>().ok())
                .map_or(0.0, |t| f64::from(t.get_mass()));
            decks.bind().bridge_report(local, mass + towed, speed);
        }
        if (read::<f64>(&truck, &k.grip) - grip).abs() > 1e-5 {
            truck.call(&k.set_grip, &[grip.to_variant()]);
        }
        if let Some(mut roll) = roll {
            roll.bind_mut().set_grip(grip);
        }
        if let Some(zone) = zone
            && sky.wind
            && rules.wind > 0.0
        {
            let scale = if sky.storm { rules.storm_gust } else { 1.0 };
            let push = rules.wind
                * scale
                * zone.gust(scene.seconds)
                * mass
                * read::<f64>(&truck, &k.wind_scale);
            truck.apply_central_force(on.side * push as f32);
        }
        if let Some(mut disasters) = scene.disasters.clone() {
            let at = truck.get_global_position().to_variant();
            let blown: Vector3 = disasters
                .call(&k.wind_at, &[at])
                .try_to()
                .unwrap_or_default();
            if blown != Vector3::ZERO {
                truck.apply_central_force(blown * mass as f32);
            }
        }
        if let Some(zone) = zone
            && !zone.name.is_empty()
        {
            self.met(trip, &zone.name, sky, &rules.chaos);
        }
    }

    /// Which sites see a truck coming, and which boulders are done.
    fn step_boulders(
        &mut self,
        scene: &Scene,
        game: &Obj,
        drivers: &[(Variant, Obj)],
        delta: f64,
        out: &mut VarArray,
    ) {
        let k = &self.n;
        for site in self.routes.values_mut().flat_map(|r| &mut r.sites) {
            site.cooling = (site.cooling - delta).max(0.0);
        }
        let rules = &scene.rules;
        for (_, driver) in drivers.iter().filter(|_| rules.boulders) {
            let (Some(trip), Some(truck)) = (
                held::<Object>(driver, &k.trip),
                held::<RigidBody3D>(driver, &k.truck),
            ) else {
                continue;
            };
            let id: StringName = read(&trip, &k.route_id);
            let Some(route) = self.routes.get_mut(&id) else {
                continue;
            };
            if route.sites.is_empty() || read::<i64>(&trip, &k.state) != DRIVING {
                continue;
            }
            let distance: f64 = read(&trip, &k.distance);
            for (i, site) in route.sites.iter_mut().enumerate() {
                let ahead = site.d - distance;
                if site.cooling > 0.0
                    || ahead > rules.trigger
                    || ahead < rules.trigger - SITE_WINDOW
                {
                    continue;
                }
                site.cooling = rules.cooldown;
                let speed = -truck
                    .get_global_basis()
                    .col_c()
                    .dot(truck.get_linear_velocity());
                let lead = ahead / f64::from(speed).max(4.0);
                out.push(&varray!["boulder", &id, i as i64, site.falls, lead].to_variant());
                site.falls += 1;
            }
        }
        let Ok(mut boulders) = game.get(&k.boulders).try_to::<AnyDictionary>() else {
            return;
        };
        if boulders.is_empty() {
            return;
        }
        for key in boulders.keys_array().iter_shared() {
            let Ok(body) = key.try_to::<Gd<RigidBody3D>>() else {
                boulders.remove(&key);
                continue;
            };
            let row = boulders
                .get(&key)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .unwrap_or_default();
            let n = |name: &str| {
                row.get(name)
                    .and_then(|v| v.try_to::<f64>().ok())
                    .unwrap_or(0.0)
            };
            if scene.now - n("born") > BOULDER_LIFE
                || f64::from(body.get_global_position().y) < n("floor")
            {
                out.push(&varray!["boulder_gone", &body].to_variant());
            }
        }
    }
}

/// Where a truck is along its road.
struct Place {
    hint: i64,
    distance: f64,
    lateral: f64,
    side: Vector3,
    length: f64,
    height: f32,
    zone: i64,
}

fn flipped(truck: &Gd<RigidBody3D>) -> bool {
    truck.get_global_basis().col_b().y < FLIPPED
}

fn drivers_of(game: &Obj, k: &Keys) -> Vec<(Variant, Obj)> {
    let Ok(drivers) = game.get(&k.drivers).try_to::<AnyDictionary>() else {
        return Vec::new();
    };
    drivers
        .iter_shared()
        .filter_map(|(key, driver)| Some((key, driver.try_to::<Obj>().ok()?)))
        .collect()
}
