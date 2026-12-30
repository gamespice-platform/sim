//! `GSSimRoadConditions`: what the road and the sky over it do to one truck a tick (grip, ice, a gravel washboard,
//! the load on a bridge, the side wind), read off the game's objects and written back in one call. The game keeps
//! the draw of the sky and what a sky pays: a trip's `meet` runs once for each sky it drives into.

use std::collections::HashMap;

use godot::classes::VehicleBody3D;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_road::Road;
use gs_sim_road::right_of;
use gs_sim_road::surface::{Grips, Patch, Wind};

use crate::names::{held, names, read, write};
use crate::vehicle_haul::{GSSimBridgeDecks, GSSimTrailerRoll};
use crate::zone_weather::{Field, RAIN, SNOW, Sky, zones};

/// Seconds between a washboard's jolts.
const WASHBOARD: f64 = 0.22;
/// Trips remembered before the ones long over are forgotten.
const TRIPS_KEPT: usize = 256;

names!(Keys {
    seed_value,
    tick,
    tick_rate,
    config,
    weather,
    forced_weather,
    disasters,
    manager,
    wind_at,
    trip,
    truck,
    trailer,
    route_id,
    distance,
    hint,
    met,
    chaos_units,
    washboard,
    meet,
    grip,
    set_grip,
    wind_scale,
    roll,
    decks,
    bridges,
    bridge_report,
    points,
    distances,
    yaws,
    segment_of,
    doc,
    ice,
    gravel,
    snow_grip,
    rain_grip,
    storm_grip,
    ice_grip,
    ice_chaos,
    gravel_grip,
    gravel_jolt,
    wind_strength,
    storm_gust,
    snow_chaos,
    rain_chaos,
    wind_chaos,
    storm_chaos,
    fog_chaos,
});

struct Zone {
    name: GString,
    /// `"route|zone"`, the game's `weather` key and what its wind is rolled from.
    key: Variant,
    wind: Option<(i64, Wind)>,
}

struct Route {
    /// The points this was read from: held, so a road built again never has the same buffer.
    points: PackedVector3Array,
    road: Road,
    zone_of: Vec<u16>,
    zones: Vec<Zone>,
    ice: Vec<Patch>,
    gravel: Vec<Patch>,
}

/// The sky a trip last met, and what that left in its `met` (a trip started over has met nothing).
struct Met {
    route: InstanceId,
    zone: u16,
    sky: Sky,
    key: Variant,
}

/// The first key `DdTrip.meet` leaves for a sky over a zone.
fn met_key(zone: &GString, sky: Sky) -> Variant {
    match sky {
        Sky { sky: 1.., .. } => format!("{zone}|{}", sky.sky),
        Sky { wind: true, .. } => format!("{zone}|wind"),
        Sky { storm: true, .. } => format!("{zone}|storm"),
        _ => format!("{zone}|fog"),
    }
    .to_variant()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoadConditions {
    k: Keys,
    field: Field,
    game: Option<Gd<Object>>,
    routes: HashMap<InstanceId, Route>,
    met: HashMap<InstanceId, Met>,
}

/// A number in 0..1 from the text alone: the game's `DdWeather.unit`.
pub(crate) fn unit(text: &str) -> f64 {
    let digest = GString::from(text)
        .to_variant()
        .call("md5_text", &[])
        .to_string();
    let head = digest
        .get(..8)
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .unwrap_or(0);
    f64::from(head) / 4_294_967_296.0
}

fn wind_of(seed: i64, key: &str) -> Wind {
    Wind::new(
        unit(&format!("{seed}|{key}|0|4")),
        unit(&format!("{seed}|{key}|0|5")),
    )
}

fn seconds(tick: i64, rate: i64) -> f64 {
    tick as f64 / rate.max(1) as f64
}

fn patches(of: &VarArray) -> Vec<Patch> {
    of.iter_shared()
        .filter_map(|p| p.try_to::<VarDictionary>().ok())
        .map(|p| {
            let number = |key: &str| p.get(key).and_then(|v| number(&v));
            Patch {
                d: number("d").unwrap_or(0.0),
                length: number("length").unwrap_or(0.0),
                across: number("lateral").zip(number("width")),
            }
        })
        .collect()
}

/// A document's number, whole or not.
fn number(v: &Variant) -> Option<f64> {
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
}

#[godot_api]
impl GSSimRoadConditions {
    /// `game` has `seed_value`, `tick`, `tick_rate`, `config`, `weather`, `forced_weather` and `disasters`.
    #[func]
    fn configure(&mut self, game: Gd<Object>) {
        crate::calls::hit("GSSimRoadConditions.configure");
        self.game = Some(game);
        self.routes.clear();
        self.met.clear();
    }

    /// One tick of `road` on `driver`'s truck, at `local` in the road's frame. The driver's trip has this tick's
    /// `hint` and `distance`.
    #[func]
    fn step(&mut self, driver: Gd<Object>, road: Gd<Object>, local: Vector3, delta: f64) {
        crate::calls::hit("GSSimRoadConditions.step");
        self.drive_over(&driver, &road, local, delta);
    }

    /// The side wind of `"route|zone"` at `tick`, -1 to 1.
    #[func]
    fn gust(&self, seed: i64, key: GString, tick: i64, tick_rate: i64) -> f64 {
        crate::calls::hit("GSSimRoadConditions.gust");
        wind_of(seed, &key.to_string()).at(seconds(tick, tick_rate))
    }
}

impl GSSimRoadConditions {
    fn drive_over(
        &mut self,
        driver: &Gd<Object>,
        road: &Gd<Object>,
        local: Vector3,
        delta: f64,
    ) -> Option<()> {
        let game = self.game.clone().filter(|g| g.is_instance_valid())?;
        let config = held::<Object>(&game, &self.k.config)?;
        let mut trip = held::<Object>(driver, &self.k.trip)?;
        let mut truck = held::<VehicleBody3D>(driver, &self.k.truck)?;
        let trailer = held::<VehicleBody3D>(driver, &self.k.trailer);
        self.learn(road, &trip);
        let k = &self.k;
        let route = self.routes.get_mut(&road.instance_id())?;
        let of = |name: &StringName| read::<f64>(&config, name);

        let hint: i64 = read(&trip, &k.hint);
        let at = route.road.index_at_distance(read(&trip, &k.distance));
        let zone = route.zone_of.get(at as usize).copied().unwrap_or(u16::MAX);
        let forced: VarDictionary = read(&game, &k.forced_weather);
        let doc = if forced.is_empty() {
            let weather: VarDictionary = read(&game, &k.weather);
            route
                .zones
                .get(usize::from(zone))
                .and_then(|z| weather.get(&z.key))
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .unwrap_or_default()
        } else {
            forced
        };
        let sky = self.field.of(&doc);
        let mut grip = Grips {
            snow: of(&k.snow_grip),
            rain: of(&k.rain_grip),
            storm: of(&k.storm_grip),
        }
        .under(sky.sky == SNOW, sky.sky == RAIN, sky.storm);

        let mass = f64::from(truck.get_mass());
        let speed = f64::from(
            -truck
                .get_global_transform()
                .basis
                .col_c()
                .dot(truck.get_linear_velocity()),
        );
        if !(route.ice.is_empty() && route.gravel.is_empty()) {
            let (d, lateral) = route
                .road
                .place(Vec3::new(local.x, local.y, local.z), hint)?;
            if route.ice.iter().any(|p| p.covers(d, lateral)) {
                grip = grip.min(of(&k.ice_grip));
                let mut met: VarDictionary = read(&trip, &k.met);
                if !met.contains_key("ice") {
                    met.set("ice", true);
                    let units: f64 = read(&trip, &k.chaos_units);
                    write(&mut trip, &k.chaos_units, units + of(&k.ice_chaos));
                }
            }
            if route.gravel.iter().any(|p| p.covers(d, lateral)) {
                grip = grip.min(of(&k.gravel_grip));
                let mut wait = read::<f64>(&trip, &k.washboard) - delta;
                if wait <= 0.0 {
                    wait = WASHBOARD;
                    let jolt = of(&k.gravel_jolt) * speed.abs() * mass;
                    truck.apply_central_impulse(Vector3::UP * jolt as f32);
                }
                write(&mut trip, &k.washboard, wait);
            }
        }

        let load = mass + trailer.as_ref().map_or(0.0, |t| f64::from(t.get_mass()));
        if let Some(mut decks) = held::<Node>(road, &k.decks) {
            if let Ok(native) = decks.clone().try_cast::<GSSimBridgeDecks>() {
                native.bind().bridge_report(local, load, speed);
            } else if !read::<VarArray>(road, &k.bridges).is_empty() {
                decks.call(
                    &k.bridge_report,
                    &[local.to_variant(), load.to_variant(), speed.to_variant()],
                );
            }
        }
        if (read::<f64>(&truck, &k.grip) - grip).abs() > 1e-6 {
            truck.call(&k.set_grip, &[grip.to_variant()]);
        }
        if let Some(mut roll) = trailer.and_then(|t| held::<Node>(&t, &k.roll)) {
            if let Ok(mut native) = roll.clone().try_cast::<GSSimTrailerRoll>() {
                native.bind_mut().set_grip(grip);
            } else {
                roll.call(&k.set_grip, &[grip.to_variant()]);
            }
        }

        let strength = of(&k.wind_strength);
        if sky.wind
            && strength > 0.0
            && let Some(yaw) = route.road.yaws.get(hint as usize)
            && let Some(over) = route.zones.get_mut(usize::from(zone))
        {
            let seed: i64 = read(&game, &k.seed_value);
            let wind = match over.wind {
                Some((rolled, wind)) if rolled == seed => wind,
                _ => {
                    let wind = wind_of(seed, &over.key.to_string());
                    over.wind = Some((seed, wind));
                    wind
                }
            };
            let gust = wind.at(seconds(read(&game, &k.tick), read(&game, &k.tick_rate)));
            let scale = if sky.storm { of(&k.storm_gust) } else { 1.0 };
            let side = right_of(f64::from(*yaw));
            let push = strength * scale * gust * mass * read::<f64>(&truck, &k.wind_scale);
            truck.apply_central_force(Vector3::new(side.x, side.y, side.z) * push as f32);
        }
        // A storm of the disasters addon, whose wind is the addon's own script.
        if let Some(mut disasters) = held::<Object>(&game, &k.disasters)
            && held::<Object>(&disasters, &k.manager).is_some()
        {
            let here = truck.get_global_position().to_variant();
            let blown: Vector3 = disasters
                .call(&k.wind_at, &[here])
                .try_to()
                .unwrap_or_default();
            if blown != Vector3::ZERO {
                truck.apply_central_force(blown * mass as f32);
            }
        }

        let name = &route.zones.get(usize::from(zone))?.name;
        if name.is_empty() || sky == Sky::default() {
            return None;
        }
        let met: VarDictionary = read(&trip, &k.met);
        let known = self.met.get(&trip.instance_id()).is_some_and(|m| {
            m.route == road.instance_id()
                && m.zone == zone
                && m.sky == sky
                && met.contains_key(&m.key)
        });
        if known {
            return None;
        }
        trip.call(
            &k.meet,
            &[
                name.to_variant(),
                doc.to_variant(),
                of(&k.snow_chaos).to_variant(),
                of(&k.rain_chaos).to_variant(),
                of(&k.wind_chaos).to_variant(),
                of(&k.storm_chaos).to_variant(),
                of(&k.fog_chaos).to_variant(),
            ],
        );
        if self.met.len() >= TRIPS_KEPT {
            self.met.clear();
        }
        self.met.insert(
            trip.instance_id(),
            Met {
                route: road.instance_id(),
                zone,
                sky,
                key: met_key(name, sky),
            },
        );
        Some(())
    }

    /// Reads a road the first time a truck is on it, and again once it has been built again.
    fn learn(&mut self, road: &Gd<Object>, trip: &Gd<Object>) {
        let k = &self.k;
        let points: PackedVector3Array = read(road, &k.points);
        let id = road.instance_id();
        if self.routes.get(&id).is_some_and(|r| {
            r.points.len() == points.len()
                && r.points.as_slice().as_ptr() == points.as_slice().as_ptr()
        }) {
            return;
        }
        let distances: PackedFloat32Array = read(road, &k.distances);
        let yaws: PackedFloat32Array = read(road, &k.yaws);
        let segment_of: PackedInt32Array = read(road, &k.segment_of);
        let doc: VarDictionary = read(road, &k.doc);
        let (zone_of, names) = zones(segment_of.as_slice(), &doc);
        let route_id: StringName = read(trip, &k.route_id);
        let learnt = Route {
            road: Road {
                points: points
                    .as_slice()
                    .iter()
                    .map(|p| Vec3::new(p.x, p.y, p.z))
                    .collect(),
                distances: distances.to_vec(),
                yaws: yaws.to_vec(),
                ..Road::default()
            },
            points,
            zone_of,
            zones: names
                .iter()
                .map(|name| Zone {
                    name: GString::from(name),
                    key: format!("{route_id}|{name}").to_variant(),
                    wind: None,
                })
                .collect(),
            ice: patches(&read(road, &k.ice)),
            gravel: patches(&read(road, &k.gravel)),
        };
        // Roads of a mountain that was changed are gone.
        self.routes
            .retain(|id, _| Gd::<Object>::try_from_instance_id(*id).is_ok());
        self.routes.insert(id, learnt);
    }
}
