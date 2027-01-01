//! What every vehicle's audio node is told: its engine mixed here, its crew, damage, cab, ground, horn and guns only
//! when they changed.

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{CollisionObject3D, Engine, Node3D, PhysicsRayQueryParameters3D, RigidBody3D};
use godot::prelude::*;

use super::Own;
use crate::vehicle_client::GSSimVehicleSound;
use crate::vehicle_game::{num, object};
use crate::vehicle_match::{GSSimVehicleMatch, alive, closed, dict, node_of};

/// Frames between two looks at what a vehicle stands on.
const GROUND_EVERY: i64 = 12;
const SOFT: [&str; 6] = ["dirt", "grass", "sand", "gravel", "mud", "snow"];
/// The audio's loops in the order of the mix's bits.
const LOOPS: [&str; 8] = [
    "engine_idle",
    "engine_load",
    "tracks",
    "tyres_road",
    "tyres_dirt",
    "water",
    "afterburner",
    "rotor",
];
const STARTED: i64 = 1 << 8;
const STOPPED: i64 = 1 << 9;

/// The script's side of a walk.
pub(super) struct Hooks {
    pub(super) adopt: Callable,
    pub(super) boom: Callable,
    pub(super) surface: Callable,
    pub(super) ray: Gd<PhysicsRayQueryParameters3D>,
}

/// What a frame is drawn for.
pub(super) struct Shown<'a> {
    pub(super) vehicles: &'a Gd<Object>,
    pub(super) game: &'a Gd<Object>,
    pub(super) me: Option<&'a Own>,
    pub(super) pedal: f64,
    pub(super) delta: f64,
}

/// One vehicle as its audio was last told.
pub(super) struct Car {
    audio: Gd<Node3D>,
    mix: Option<Gd<GSSimVehicleSound>>,
    animator: Option<Gd<Object>>,
    driver_seat: String,
    guns: Vec<Variant>,
    boom: Variant,
    horn: i64,
    top_speed: f64,
    passes: bool,
    closed: bool,
    at: Vector3,
    alive: bool,
    seen: bool,
    fed: Option<bool>,
    crew: Option<AnyDictionary>,
    health: Option<f64>,
    /// Seconds since the audio's own wait between two damage sounds was last counted down.
    waited: f64,
    inside: bool,
    ground: StringName,
    /// The collider and shape last asked about, and the answer.
    stood: Option<(InstanceId, i64, StringName)>,
    ammo: Option<PackedInt32Array>,
}

impl Car {
    fn new(vehicle: &Gd<Object>, record: &AnyDictionary, def: &Gd<Object>) -> Option<Self> {
        let audio = record.get("audio")?.try_to::<Gd<Node3D>>().ok()?;
        Some(Self {
            mix: object(&audio.clone().upcast(), "_mix").and_then(|m| m.try_cast().ok()),
            animator: object(&audio.clone().upcast(), "_animator"),
            driver_seat: record
                .get("driver_seat")
                .map(|s| s.to_string())
                .unwrap_or_default(),
            guns: record
                .get("guns")
                .and_then(|g| g.try_to::<AnyArray>().ok())
                .map(|g| g.iter_shared().collect())
                .unwrap_or_default(),
            boom: record.get("boom").unwrap_or_default(),
            horn: record
                .get("horn")
                .and_then(|h| h.try_to_relaxed::<i64>().ok())
                .unwrap_or(0),
            top_speed: num(&audio.get("top_speed")).unwrap_or(0.0),
            passes: dict(&audio.clone().upcast(), "_paths").contains_key("flyby"),
            closed: closed(def),
            at: node_of(vehicle).map_or(Vector3::ZERO, |n| n.get_global_position()),
            audio,
            alive: false,
            seen: false,
            fed: None,
            crew: None,
            health: None,
            waited: 0.0,
            inside: false,
            ground: StringName::default(),
            stood: None,
            ammo: None,
        })
    }

    fn one_shot(&mut self, key: &str) {
        self.audio
            .call("_one_shot", &[StringName::from(key).to_variant()]);
    }

    /// The engine's frame, and the one-shots it makes.
    fn engine(&mut self, speed: f64, throttle: f64, running: bool, delta: f64) {
        if self.fed != Some(running)
            && let Some(animator) = self.animator.as_mut().filter(|a| a.is_instance_valid())
        {
            self.fed = Some(running);
            animator.call("feed", &[running.to_variant()]);
        }
        let Some(mut mix) = self.mix.clone() else {
            return;
        };
        let ground = self.ground.clone();
        let made = mix.bind_mut().update(
            speed,
            throttle,
            running,
            delta,
            self.top_speed,
            ground,
            self.inside,
        );
        if made & STARTED != 0 {
            self.one_shot("start");
        } else if made & STOPPED != 0 {
            self.one_shot("stop");
        }
        for (bit, key) in LOOPS.iter().enumerate() {
            if made & (1 << bit) != 0 {
                self.audio
                    .call("_count", &[StringName::from(*key).to_variant()]);
            }
        }
        self.waited += delta.max(0.001);
        if self.passes {
            let camera = self
                .audio
                .is_inside_tree()
                .then(|| self.audio.get_viewport()?.get_camera_3d())
                .flatten();
            let away = camera.map_or(-1.0, |camera| {
                let from = self.audio.get_global_position();
                f64::from(from.distance_to(camera.get_global_position()))
            });
            let fast = running && speed.abs() > self.top_speed * 0.4;
            if mix.bind_mut().pass_by(away, fast, delta) {
                self.one_shot("flyby");
            }
        }
    }

    fn people(&mut self, on_board: &AnyDictionary) {
        let same = self
            .crew
            .as_ref()
            .is_some_and(|crew| crew.to_variant() == on_board.to_variant());
        if same {
            return;
        }
        self.crew = Some(on_board.duplicate_shallow());
        self.audio.call("crew", &[on_board.to_variant()]);
        self.audio
            .call("set_occupants", &[(on_board.len() as i64).to_variant()]);
    }

    fn hurt(&mut self, health: f64) {
        if self.health == Some(health) {
            return;
        }
        self.health = Some(health);
        let wait = num(&self.audio.get("_damage_wait")).unwrap_or(0.0);
        self.audio
            .set("_damage_wait", &(wait - self.waited).max(0.0).to_variant());
        self.waited = 0.0;
        self.audio.call("set_health", &[health.to_variant()]);
    }

    fn stand_on(&mut self, ground: StringName, speed: f64) {
        if ground == self.ground {
            return;
        }
        // The splash goes by the speed the audio last heard.
        if self.mix.is_some() {
            self.audio.set("_speed", &speed.abs().to_variant());
            self.audio.set("_seen", &true.to_variant());
        }
        self.audio.call("set_ground", &[ground.to_variant()]);
        self.ground = ground;
    }

    fn fire(&mut self, mounts: &mut Gd<Object>) {
        let Ok(ammo) = mounts.get("_ammo").try_to::<PackedInt32Array>() else {
            return;
        };
        if self.ammo.as_ref() == Some(&ammo) {
            return;
        }
        self.ammo = Some(ammo);
        for gun in &self.guns {
            let id = gun.try_to_relaxed::<StringName>().unwrap_or_default();
            let left = crate::script_answers::gun(mounts, &id).rounds.to_variant();
            self.audio.call("observe_ammo", &[gun.clone(), left]);
        }
    }

    /// What the vehicle stands on: water, soft or hard ground, nothing in the air.
    fn ground(
        &mut self,
        node: &Gd<Node3D>,
        hooks: &mut Hooks,
        water: Option<&AnyArray>,
    ) -> StringName {
        let at = node.get_global_position();
        if let Some(boxes) = water {
            let (x, z) = (f64::from(at.x), f64::from(at.z));
            let level = GSSimVehicleMatch::water_surface(boxes.clone(), x, z);
            if f64::from(at.y) < level + 1.5 {
                return StringName::from("water");
            }
        }
        hooks.ray.set_from(at + Vector3::UP);
        hooks.ray.set_to(at + Vector3::DOWN * 2.5);
        let mut own: Array<Rid> = Array::new();
        if let Ok(body) = node.clone().try_cast::<CollisionObject3D>() {
            own.push(body.get_rid());
        }
        hooks.ray.set_exclude(&own);
        let hit = node
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state())
            .map(|mut space| space.intersect_ray(&hooks.ray));
        let Some(hit) = hit.filter(|hit| !hit.is_empty()) else {
            return StringName::default();
        };
        let collider = hit
            .get("collider")
            .and_then(|c| c.try_to::<Gd<Object>>().ok());
        let shape = hit
            .get("shape")
            .and_then(|s| s.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        let Some(collider) = collider else {
            return StringName::from("road");
        };
        let id = collider.instance_id();
        if let Some((of, part, known)) = &self.stood
            && *of == id
            && *part == shape
        {
            return known.clone();
        }
        let surface = hooks
            .surface
            .call(&[collider.to_variant(), shape.to_variant()])
            .to_string();
        let soft = SOFT.contains(&surface.as_str());
        let ground = StringName::from(if soft { "dirt" } else { "road" });
        self.stood = Some((id, shape, ground.clone()));
        ground
    }
}

/// How fast a vehicle goes: the server's word when it sent one, else its own body's.
fn speed_of(vehicle: &Gd<Object>, meta: &AnyDictionary, node: &Gd<Node3D>) -> f64 {
    if let Some(speed) = meta.get("speed") {
        return num(&speed).unwrap_or(0.0);
    }
    if !vehicle.get("alive").booleanize() {
        return 0.0;
    }
    node.clone()
        .try_cast::<RigidBody3D>()
        .map_or(0.0, |body| f64::from(body.get_linear_velocity().length()))
}

/// The map's water boxes, nothing while the match has no vehicles to ride or no map.
fn water_of(shown: &Shown) -> Option<AnyArray> {
    object(shown.vehicles, "_rides")?;
    let mechanics = object(&object(shown.game, "map")?, "mechanics")?;
    mechanics.get("water").try_to::<AnyArray>().ok()
}

/// Every vehicle of `fleet` that has a node. `known` holds the scripts' records, kept in step with `cars`.
pub(super) fn dress(
    cars: &mut HashMap<i64, Car>,
    fleet: &HashMap<i64, Gd<Object>>,
    mut known: VarDictionary,
    seats: &[(i64, i64, String)],
    shown: &Shown,
    mut hooks: Hooks,
) {
    let frame = Engine::singleton().get_process_frames() as i64;
    let mirrored = object(shown.vehicles, "spawner").is_none();
    let mounts = dict(shown.vehicles, "mounts");
    let me = shown.me.filter(|me| alive(&me.player));
    let my_seat = me.and_then(|me| seats.iter().find(|(id, ..)| *id == me.id));
    let third = shown.me.is_some_and(|me| me.third);
    let mut water: Option<Option<AnyArray>> = None;
    for car in cars.values_mut() {
        car.seen = false;
    }
    for (&id, vehicle) in fleet {
        let (Some(node), Some(def)) = (node_of(vehicle), object(vehicle, "def")) else {
            continue;
        };
        let fresh = cars
            .get(&id)
            .is_none_or(|car| !car.audio.is_instance_valid());
        if fresh {
            let record = hooks.adopt.call(&[vehicle.to_variant()]);
            let made = record
                .try_to::<AnyDictionary>()
                .ok()
                .and_then(|record| Car::new(vehicle, &record, &def));
            let Some(car) = made else { continue };
            known.set(id, &record);
            cars.insert(id, car);
        }
        let Some(car) = cars.get_mut(&id) else {
            continue;
        };
        car.seen = true;
        let meta = dict(vehicle, "meta");
        let lives = vehicle.get("alive").booleanize();
        if lives {
            car.at = node.get_global_position();
        } else if mirrored && car.alive && meta.get("wrecked").is_none_or(|w| w.booleanize()) {
            hooks.boom.call(&[car.at.to_variant(), car.boom.clone()]);
        }
        car.alive = lives;

        let on_board = dict(vehicle, "occupants");
        let mine = my_seat.filter(|(_, of, _)| *of == id);
        let drives = mine.is_some_and(|(.., seat)| *seat == car.driver_seat);
        let throttle = if drives { shown.pedal } else { 0.0 };
        let speed = speed_of(vehicle, &meta, &node);
        car.engine(speed, throttle, lives && !on_board.is_empty(), shown.delta);
        car.people(&on_board);
        car.hurt(num(&vehicle.get("health")).unwrap_or(0.0));
        let inside = mine.is_some() && !third && car.closed;
        if inside != car.inside {
            car.inside = inside;
            car.audio.call("set_interior", &[inside.to_variant()]);
        }
        if (frame + id) % GROUND_EVERY == 0 {
            let boxes = water.get_or_insert_with(|| water_of(shown));
            let ground = car.ground(&node, &mut hooks, boxes.as_ref());
            car.stand_on(ground, speed);
        }
        let horn = meta
            .get("horn")
            .and_then(|h| h.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        if horn != car.horn {
            car.horn = horn;
            car.audio.call("play", &["horn".to_variant()]);
        }
        let guns = mounts
            .get(id)
            .and_then(|m| m.try_to::<Option<Gd<Object>>>().ok())
            .flatten();
        if let Some(mut guns) = guns {
            car.fire(&mut guns);
        }
    }
    cars.retain(|id, car| {
        if !car.seen {
            known.remove(*id);
        }
        car.seen
    });
}
