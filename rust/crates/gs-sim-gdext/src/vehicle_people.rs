//! `GSSimVehicleRunOver`: the vehicles and the people on foot of `GSVehicleRunOver`, one call a tick.
//! `GSSimVehicleWalker`: `GSVehicleWalker`'s walks. `GSSimVehiclePilot`: `gs_vehicle_pilot.gd`, one bot pilot.
//! `GSSimVehicleDriver`: `GSVehicleDriver.drive_from`. `GSSimVehicleCrew`: the crew's aim and mount arcs. The arithmetic is gs-sim-vehicle's; the scripts are the spec.

use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::classes::RigidBody3D;
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_vehicle::driver::{self, Body, Drive, Setup};
use gs_sim_vehicle::people::{Sweep, Walk};
use gs_sim_vehicle::pilot::{Clear, Pilot};

use crate::names::{alive, names, read};
use crate::stock::Stock;
use crate::vehicle::xf;

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

names!(RunOverKeys {
    is_alive,
    body,
    velocity,
    hull,
    hull_centre,
    alive,
    node,
    instance_id,
    kept = "_hull",
});

/// What a `GSVehicleInstance` of a game may answer itself.
static INSTANCE: Stock = Stock::new(
    "gs_vehicle_instance.gd",
    &["is_alive", "body", "velocity", "hull", "hull_centre"],
);
const IS_ALIVE: u32 = 1;
const BODY: u32 = 1 << 1;
const VELOCITY: u32 = 1 << 2;
const HULL: u32 = 1 << 3;
const CENTRE: u32 = 1 << 4;

impl RunOverKeys {
    /// `vehicle.is_alive()`, then its `body()`.
    fn body_of(&self, of: &Gd<Object>, own: u32) -> Option<Gd<RigidBody3D>> {
        if own & BODY != 0 {
            let body = of.clone().call(&self.body, &[]);
            return body.try_to::<Option<Gd<RigidBody3D>>>().ok().flatten();
        }
        let lives = if own & IS_ALIVE != 0 {
            of.clone().call(&self.is_alive, &[]).booleanize()
        } else {
            read(of, &self.alive)
        };
        lives.then(|| alive(of, &self.node))?
    }

    fn velocity_of(&self, of: &Gd<Object>, own: u32) -> Vector3 {
        if own & VELOCITY != 0 {
            let answer = of.clone().call(&self.velocity, &[]);
            return answer.try_to().unwrap_or_default();
        }
        self.body_of(of, own)
            .map_or(Vector3::ZERO, |b| b.get_linear_velocity())
    }

    /// `vehicle.hull()`: the kept box, measured by the script the first time.
    fn hull_of(&self, of: &Gd<Object>, own: u32) -> Aabb {
        if own & HULL == 0 {
            let kept: Aabb = read(of, &self.kept);
            if kept.size.x > 0.0 && kept.size.y > 0.0 && kept.size.z > 0.0 {
                return kept;
            }
        }
        of.clone()
            .call(&self.hull, &[])
            .try_to()
            .unwrap_or_default()
    }
}

static REACH: Stock = Stock::new("gs_vehicle_instance.gd", &["distance_to"]);

thread_local! {
    static KEYS: RunOverKeys = RunOverKeys::default();
}

/// `vehicle.distance_to(at)` of a living vehicle: how far a point is from its hull. `None` when it measures none.
pub(crate) fn reach(vehicle: &Gd<Object>, node: &Gd<Node3D>, at: Vector3) -> Option<f64> {
    if REACH.own(vehicle) != 0 {
        let far = vehicle.clone().call("distance_to", &[at.to_variant()]);
        return far.try_to().ok();
    }
    if !REACH.extends(vehicle) {
        return None;
    }
    let hull = KEYS.with(|k| k.hull_of(vehicle, INSTANCE.own(vehicle)));
    let local = node.get_global_transform().affine_inverse() * at;
    let edge = local.clamp(hull.position, hull.position + hull.size);
    Some(f64::from(local.distance_to(edge)))
}

static SPEED: Stock = Stock::new("gs_vehicle_instance.gd", &["speed"]);

/// `vehicle.hull()`.
pub(crate) fn hull(vehicle: &Gd<Object>) -> Aabb {
    KEYS.with(|k| k.hull_of(vehicle, INSTANCE.own(vehicle)))
}

/// The hooks a vehicle answers itself; a class of its own that is no `GSVehicleInstance` answers for its body.
fn hooks(vehicle: &Gd<Object>) -> u32 {
    if INSTANCE.extends(vehicle) {
        INSTANCE.own(vehicle)
    } else {
        BODY | VELOCITY
    }
}

/// `vehicle.body()`.
pub(crate) fn body(vehicle: &Gd<Object>) -> Option<Gd<RigidBody3D>> {
    KEYS.with(|k| k.body_of(vehicle, hooks(vehicle)))
}

/// `vehicle.speed()`, metres a second.
pub(crate) fn speed(vehicle: &Gd<Object>) -> f64 {
    if SPEED.extends(vehicle) && SPEED.own(vehicle) == 0 {
        return KEYS.with(|k| f64::from(k.velocity_of(vehicle, hooks(vehicle)).length()));
    }
    let told = vehicle.clone().call("speed", &[]);
    told.try_to_relaxed().unwrap_or(0.0)
}

/// `vehicle.is_alive()`.
pub(crate) fn lives(vehicle: &Gd<Object>) -> bool {
    if INSTANCE.own(vehicle) & IS_ALIVE != 0 || !INSTANCE.extends(vehicle) {
        return vehicle.clone().call("is_alive", &[]).booleanize();
    }
    KEYS.with(|k| read::<bool>(vehicle, &k.alive) && alive::<Node3D>(vehicle, &k.node).is_some())
}

/// `GSVehicleRunOver`'s numbers, set by the script before a step.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleRunOver {
    #[var]
    min_speed: f64,
    #[var]
    radius: f64,
    #[var]
    height: f64,
    #[var]
    roof: f64,
    #[var]
    cooldown: f64,
    #[var]
    damage_per_speed: f64,
    #[var]
    min_mass_scale: f64,
    #[var]
    max_mass_scale: f64,
    /// The last [method step_all]'s hits.
    #[var]
    hit_ids: PackedInt64Array,
    #[var]
    hit_vehicles: PackedInt64Array,
    #[var]
    hit_damage: PackedFloat32Array,
    keys: RunOverKeys,
}

impl GSSimVehicleRunOver {
    /// `GSVehicleRunOver.advance` and `moving` for gs-sim's own ticks: `run`'s clock moved on and those of `vehicles`
    /// fast enough to hurt anybody.
    pub(crate) fn turn(
        &mut self,
        run: &mut Gd<Object>,
        vehicles: AnyArray,
        delta: f64,
    ) -> VarArray {
        let now = run.get("_now").try_to_relaxed::<f64>().unwrap_or(0.0);
        run.set("_now", &(now + delta).to_variant());
        self.min_speed = run.get("min_speed").try_to_relaxed::<f64>().unwrap_or(0.0);
        let fast = VarArray::new();
        self.moving(vehicles, fast.clone().upcast_any_array());
        fast
    }

    /// The index of each person this hull runs over now. `safe` (id to the time it is safe until) is read and written:
    /// each hit id is safe until `now + cooldown`.
    #[allow(clippy::too_many_arguments)]
    fn hits(
        &self,
        inverse: Xform,
        velocity: Vector3,
        hull: Aabb,
        middle: Vec3,
        ids: &[i64],
        feet: &[Vector3],
        safe: &mut VarDictionary,
        now: f64,
        delta: f64,
        mut hit: impl FnMut(usize, i64),
    ) {
        let sweep = Sweep {
            inverse,
            velocity: v3(velocity),
            hull_position: v3(hull.position),
            hull_size: v3(hull.size),
            middle,
            min_speed: self.min_speed,
            radius: self.radius,
            height: self.height,
            roof: self.roof,
        };
        sweep.run(delta, feet.iter().map(|&f| v3(f)), |i, foot| {
            let Some(&id) = ids.get(i) else { return };
            let until = safe.get(id).map_or(0.0, |v| v.to::<f64>());
            if now < until || !sweep.driving_at(foot) {
                return;
            }
            safe.set(id, now + self.cooldown);
            hit(i, id);
        });
    }
}

#[godot_api]
impl GSSimVehicleRunOver {
    /// Appends to [param out] those of [param vehicles] at [member min_speed] or faster.
    #[func]
    fn moving(&self, vehicles: AnyArray, out: AnyArray) {
        crate::calls::hit("GSSimVehicleRunOver.moving");
        let out = out.to_variant();
        for row in vehicles.iter_shared() {
            let Ok(Some(vehicle)) = row.try_to::<Option<Gd<Object>>>() else {
                continue;
            };
            let velocity = self.keys.velocity_of(&vehicle, INSTANCE.own(&vehicle));
            if f64::from(v3(velocity).length_squared()) >= self.min_speed * self.min_speed {
                out.call("append", &[row]);
            }
        }
    }

    /// `GSVehicleRunOver.step` for every one of [param fast]: fills the hit lists and returns how many there are.
    #[func]
    fn step_all(
        &mut self,
        fast: AnyArray,
        ids: PackedInt64Array,
        feet: PackedVector3Array,
        mut safe: VarDictionary,
        now: f64,
        delta: f64,
    ) -> i64 {
        crate::calls::hit("GSSimVehicleRunOver.step_all");
        let mut people = Vec::new();
        let mut vehicles = Vec::new();
        let mut damages = Vec::new();
        for row in fast.iter_shared() {
            let Ok(Some(vehicle)) = row.try_to::<Option<Gd<Object>>>() else {
                continue;
            };
            let own = INSTANCE.own(&vehicle);
            let Some(body) = self.keys.body_of(&vehicle, own) else {
                continue;
            };
            let velocity = body.get_linear_velocity();
            let at = xf(&body.get_global_transform());
            let hull = self.keys.hull_of(&vehicle, own);
            let middle = if own & (CENTRE | IS_ALIVE) != 0 {
                let answer = vehicle.clone().call(&self.keys.hull_centre, &[]);
                v3(answer.try_to().unwrap_or_default())
            } else {
                at.xform(v3(hull.position) + v3(hull.size).scale(0.5))
            };
            let weight = (f64::from(body.get_mass()) * 0.001)
                .max(self.min_mass_scale)
                .min(self.max_mass_scale);
            let speed = f64::from(Vec3::new(velocity.x, 0.0, velocity.z).length());
            let damage = (speed - self.min_speed * 0.5) * self.damage_per_speed * weight;
            let instance: i64 = read(&vehicle, &self.keys.instance_id);
            self.hits(
                at.affine_inverse(),
                velocity,
                hull,
                middle,
                ids.as_slice(),
                feet.as_slice(),
                &mut safe,
                now,
                delta,
                |_, id| {
                    people.push(id);
                    vehicles.push(instance);
                    damages.push(damage as f32);
                },
            );
        }
        self.hit_ids = people.into();
        self.hit_vehicles = vehicles.into();
        self.hit_damage = damages.into();
        self.hit_ids.len() as i64
    }

    /// `GSVehicleRunOver.step` for `owner`: takes its numbers, runs [method step_all] (or, for a script with its own
    /// `_sweep`, asks that once a fast vehicle) and writes its hit lists. How many hits.
    #[func(gd_self)]
    pub(crate) fn step_for(
        this: Gd<Self>,
        mut owner: Gd<Object>,
        fast: AnyArray,
        ids: PackedInt64Array,
        feet: PackedVector3Array,
        delta: f64,
    ) -> i64 {
        crate::calls::hit("GSSimVehicleRunOver.step_for");
        let number = |name: &str| owner.get(name).try_to_relaxed::<f64>().unwrap_or(0.0);
        let min_speed = number("min_speed");
        let per_speed = number("damage_per_speed");
        let (light, heavy) = (number("min_mass_scale"), number("max_mass_scale"));
        let now = number("_now");
        let mut solver = this.clone();
        {
            let mut s = solver.bind_mut();
            s.min_speed = min_speed;
            s.radius = number("radius");
            s.height = number("height");
            s.roof = number("roof");
            s.cooldown = number("cooldown");
            s.damage_per_speed = per_speed;
            s.min_mass_scale = light;
            s.max_mass_scale = heavy;
        }
        if !owner.get("_own_sweep").booleanize() {
            let safe = owner
                .get("_safe")
                .try_to::<VarDictionary>()
                .unwrap_or_default();
            let count = solver
                .bind_mut()
                .step_all(fast, ids, feet, safe, now, delta);
            let s = solver.bind();
            owner.set("hit_ids", &s.hit_ids.to_variant());
            owner.set("hit_vehicles", &s.hit_vehicles.to_variant());
            owner.set("hit_damage", &s.hit_damage.to_variant());
            return count;
        }
        // No borrow is held from here: the script's sweep may ask its base, which is `sweep` below.
        let mut people = Vec::new();
        let mut vehicles = Vec::new();
        let mut damages: Vec<f32> = Vec::new();
        for row in fast.iter_shared() {
            let Ok(Some(mut vehicle)) = row.try_to::<Option<Gd<Object>>>() else {
                continue;
            };
            let Ok(Some(body)) = vehicle
                .call("body", &[])
                .try_to::<Option<Gd<RigidBody3D>>>()
            else {
                continue;
            };
            let velocity = body.get_linear_velocity();
            let hit = owner.call(
                "_sweep",
                &[
                    body.get_global_transform().affine_inverse().to_variant(),
                    velocity.to_variant(),
                    vehicle.call("hull", &[]),
                    vehicle.call("hull_centre", &[]),
                    ids.to_variant(),
                    feet.to_variant(),
                    delta.to_variant(),
                ],
            );
            let weight = (f64::from(body.get_mass()) * 0.001).max(light).min(heavy);
            let speed = f64::from(Vec3::new(velocity.x, 0.0, velocity.z).length());
            let damage = (speed - min_speed * 0.5) * per_speed * weight;
            let instance = vehicle
                .get("instance_id")
                .try_to_relaxed::<i64>()
                .unwrap_or(0);
            for &i in hit
                .try_to::<PackedInt32Array>()
                .unwrap_or_default()
                .as_slice()
            {
                let Some(&id) = usize::try_from(i).ok().and_then(|i| ids.as_slice().get(i)) else {
                    continue;
                };
                people.push(id);
                vehicles.push(instance);
                #[allow(clippy::cast_possible_truncation)] // a damage
                damages.push(damage as f32);
            }
        }
        let count = i64::try_from(people.len()).unwrap_or(0);
        owner.set("hit_ids", &PackedInt64Array::from(people).to_variant());
        owner.set(
            "hit_vehicles",
            &PackedInt64Array::from(vehicles).to_variant(),
        );
        owner.set(
            "hit_damage",
            &PackedFloat32Array::from(damages).to_variant(),
        );
        count
    }

    /// The indices into [param feet] of the people one vehicle runs over now, for a script with its own `_sweep` that
    /// asks its base. [param inverse] is the body's inverted world transform, [param middle] the hull's middle.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn sweep(
        &self,
        inverse: Transform3D,
        velocity: Vector3,
        hull: Aabb,
        middle: Vector3,
        ids: PackedInt64Array,
        feet: PackedVector3Array,
        mut safe: VarDictionary,
        now: f64,
        delta: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimVehicleRunOver.sweep");
        let mut hits = PackedInt32Array::new();
        self.hits(
            xf(&inverse),
            velocity,
            hull,
            v3(middle),
            ids.as_slice(),
            feet.as_slice(),
            &mut safe,
            now,
            delta,
            |i, _| hits.push(i as i32),
        );
        hits
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleWalker {
    walks: HashMap<i64, Walk>,
}

#[godot_api]
impl GSSimVehicleWalker {
    /// Where [param bot] should walk this tick to get from [param from] to [param to]. [param path] is
    /// `func(from, to)` answering a `PackedVector3Array`, anything else to be asked again soon; invalid for none.
    #[func(gd_self)]
    fn next(
        mut this: Gd<Self>,
        bot: i64,
        from: Vector3,
        to: Vector3,
        delta: f64,
        path: Callable,
    ) -> Vector3 {
        crate::calls::hit("GSSimVehicleWalker.next");
        let search = this
            .bind_mut()
            .walks
            .entry(bot)
            .or_default()
            .tick(v3(to), delta);
        // No borrow is held: the script's path search may call back into this walker.
        let answer = (search && path.is_valid()).then(|| {
            let found = path.call(&[from.to_variant(), to.to_variant()]);
            // By type, as the script's `is`: a conversion would take null for an empty route.
            (found.get_type() == VariantType::PACKED_VECTOR3_ARRAY).then(|| {
                let points: PackedVector3Array = found.to();
                points.as_slice().iter().map(|&p| v3(p)).collect()
            })
        });
        let mut me = this.bind_mut();
        let walk = me.walks.entry(bot).or_default();
        if let Some(points) = answer {
            walk.found(v3(to), points);
        }
        let at = walk.ahead(v3(from), v3(to));
        Vector3::new(at.x, at.y, at.z)
    }

    #[func]
    fn forget(&mut self, bot: i64) {
        crate::calls::hit("GSSimVehicleWalker.forget");
        self.walks.remove(&bot);
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimVehicleWalker.clear");
        self.walks.clear();
    }
}

fn frame(t: Transform3D) -> Xform {
    Xform {
        rows: t.basis.rows.map(v3),
        origin: v3(t.origin),
    }
}

/// One bot pilot's looks and stick (`GSVehiclePilot`).
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehiclePilot {
    pilot: Pilot,
}

#[godot_api]
impl GSSimVehiclePilot {
    #[func]
    fn begin(&mut self, heli: bool, ground: f64) {
        crate::calls::hit("GSSimVehiclePilot.begin");
        self.pilot = Pilot::new(heli, ground);
    }

    /// The ends of the lines to look along: ahead, ahead to the left and right, down and up.
    #[func]
    fn looks(&mut self, at: Transform3D, velocity: Vector3) -> PackedVector3Array {
        crate::calls::hit("GSSimVehiclePilot.looks");
        self.pilot
            .looks(&frame(at), v3(velocity))
            .iter()
            .map(|p| Vector3::new(p.x, p.y, p.z))
            .collect()
    }

    /// The metres clear along each look, infinite where nothing was met.
    #[func]
    fn found(&mut self, clear: PackedFloat64Array) {
        crate::calls::hit("GSSimVehiclePilot.found");
        if let &[ahead, left, right, down, up] = clear.as_slice() {
            self.pilot.clear = Clear {
                ahead,
                left,
                right,
                down,
                up,
            };
        }
    }

    /// This tick's throttle, pitch, roll and yaw, and 1 where a gun along the nose bears.
    #[func]
    fn fly(&mut self, at: Transform3D, to: Vector3, mode: i64, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehiclePilot.fly");
        let s = self.pilot.fly(&frame(at), v3(to), mode, delta);
        let bears = if s.bears { 1.0 } else { 0.0 };
        PackedFloat64Array::from([s.throttle, s.pitch, s.roll, s.yaw, bears])
    }
}

/// The autopilot of a game's own may answer its command itself.
static PILOT: Stock = Stock::new("gs_vehicle_driver.gd", &["drive", "drive_from", "_blank"]);

names!(PilotKeys {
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
    state,
    index,
    stuck_for = "_stuck_for",
    reversing_for = "_reversing_for",
    last_command = "_last_command",
    blank = "_blank",
    log_stuck = "_log_stuck",
    throttle,
    steer,
    brake,
    handbrake,
});

thread_local! {
    static PILOT_KEYS: PilotKeys = PilotKeys::default();
}

/// `GSVehicleDriver.State`.
const IDLE: i64 = 0;
const REVERSING: i64 = 3;

/// An autopilot's command for `vehicle` this tick, for the spawner.
pub(crate) fn autopilot(pilot: &mut Gd<Object>, vehicle: &Gd<Object>, delta: f64) -> Variant {
    if !PILOT.extends(pilot) || PILOT.own(pilot) & 1 != 0 {
        return pilot.call("drive", vslice![*vehicle, delta]);
    }
    pilot_drive(pilot, Some(vehicle), delta)
}

fn pilot_drive(pilot: &mut Gd<Object>, vehicle: Option<&Gd<Object>>, delta: f64) -> Variant {
    let node = vehicle
        .filter(|vehicle| lives(vehicle))
        .and_then(|vehicle| KEYS.with(|k| alive::<Node3D>(vehicle, &k.node)));
    let (Some(vehicle), Some(node)) = (vehicle, node) else {
        return PILOT_KEYS.with(|k| {
            pilot.set(&k.state, &IDLE.to_variant());
            blank_command(pilot, k)
        });
    };
    let at = node.get_global_transform();
    let velocity = KEYS.with(|k| k.velocity_of(vehicle, hooks(vehicle)));
    let (forward, right) = (-at.basis.col_c(), at.basis.col_a());
    if PILOT.own(pilot) & 2 != 0 {
        return pilot.call(
            "drive_from",
            vslice![at.origin, forward, right, velocity, delta],
        );
    }
    pilot_from(pilot, at.origin, [forward, right, velocity], delta)
}

/// A fresh `GSVehicleCommand`, of the class the last one was; a driver's own `_blank` is asked for each.
fn blank_command(pilot: &mut Gd<Object>, k: &PilotKeys) -> Variant {
    if PILOT.extends(pilot)
        && PILOT.own(pilot) & 4 == 0
        && let Some(last) = alive::<Object>(pilot, &k.last_command)
        && let Some(script) = last.get_script()
    {
        let mut made = godot::classes::RefCounted::new_gd();
        made.set_script(&script);
        return made.to_variant();
    }
    pilot.call(&k.blank, &[])
}

/// The decision, the driver's timers and a fresh command (a caller may keep several).
fn pilot_from(
    pilot: &mut Gd<Object>,
    position: Vector3,
    [forward, right, velocity]: [Vector3; 3],
    delta: f64,
) -> Variant {
    PILOT_KEYS.with(|k| {
        let n = |name: &StringName| read::<f64>(pilot, name);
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
            counter_steer: read(pilot, &k.counter_steer_reversing),
        };
        let mut d = Drive {
            state: read(pilot, &k.state),
            index: read(pilot, &k.index),
            stuck_for: n(&k.stuck_for),
            reversing_for: n(&k.reversing_for),
        };
        let asked =
            alive::<Object>(pilot, &k.last_command).map_or(0.0, |last| read(&last, &k.throttle));
        let route: PackedVector3Array = read(pilot, &k.route);
        let points: Vec<Vec3> = route.as_slice().iter().map(|&p| v3(p)).collect();
        let at = Body {
            position: v3(position),
            forward: v3(forward),
            right: v3(right),
            velocity: v3(velocity),
        };
        let was = d.state;
        let s = setup.drive(&mut d, &points, &at, asked, delta);
        pilot.set(&k.state, &d.state.to_variant());
        pilot.set(&k.index, &d.index.to_variant());
        pilot.set(&k.stuck_for, &d.stuck_for.to_variant());
        pilot.set(&k.reversing_for, &d.reversing_for.to_variant());
        if d.state == REVERSING && was != REVERSING {
            pilot.call(&k.log_stuck, vslice![position]);
        }
        let command = blank_command(pilot, k);
        if let Ok(mut command) = command.try_to::<Gd<Object>>() {
            let safe = |v: f64, low: f64| {
                if v.is_finite() {
                    v.clamp(low, 1.0)
                } else {
                    0.0
                }
            };
            command.set(&k.throttle, &safe(s.throttle, -1.0).to_variant());
            command.set(&k.steer, &safe(s.steer, -1.0).to_variant());
            command.set(&k.brake, &safe(s.brake, 0.0).to_variant());
            command.set(&k.handbrake, &s.handbrake.to_variant());
        }
        pilot.set(&k.last_command, &command);
        command
    })
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleDriver {}

#[godot_api]
impl GSSimVehicleDriver {
    /// `GSVehicleDriver.drive`: one tick's command for [param vehicle].
    #[func]
    fn drive(mut driver: Gd<Object>, vehicle: Option<Gd<Object>>, delta: f64) -> Variant {
        crate::calls::hit("GSSimVehicleDriver.drive");
        pilot_drive(&mut driver, vehicle.as_ref(), delta)
    }

    /// `GSVehicleDriver.drive_from`: the same from raw numbers.
    #[func]
    fn drive_from(
        mut driver: Gd<Object>,
        position: Vector3,
        forward: Vector3,
        right: Vector3,
        velocity: Vector3,
        delta: f64,
    ) -> Variant {
        crate::calls::hit("GSSimVehicleDriver.drive_from");
        pilot_from(&mut driver, position, [forward, right, velocity], delta)
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleCrew {}

#[godot_api]
impl GSSimVehicleCrew {
    /// The crew's `angles` from [param from] to [param to] and its `_bears` over [param arcs], pairs of
    /// (`yaw_center_deg`, `yaw_limit_deg`) for the seat's mounts, on a body turned as [param basis]:
    /// yaw, pitch, and 1 where every arc reaches.
    #[func]
    fn look(
        from: Vector3,
        to: Vector3,
        basis: Basis,
        arcs: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCrew.look");
        let (yaw, pitch) = driver::angles(v3(from), v3(to));
        let rows = basis.rows.map(v3);
        let bears = arcs
            .as_slice()
            .as_chunks::<2>()
            .0
            .iter()
            .all(|a| driver::bears(&rows, yaw, pitch, a[0], a[1]));
        PackedFloat64Array::from([yaw as f64, pitch as f64, if bears { 1.0 } else { 0.0 }])
    }
}
