//! `GSSimVehicles` and `GSSimVehicleRig`: every stock gs-vehicle vehicle's steering, engine, brakes or hover springs in
//! one call a tick. `GSSimVehicleBreakage`: what one vehicle's body felt and what its damaged wheels do to it.
//!
//! The arithmetic is gs-sim-vehicle's. A script that overrides a step keeps its vehicle on the GDScript path, and what
//! a hit or a landing breaks stays script: it is handed back.
//! `GSSimVehicleCraft`: the tracked, bike, boat, jet and helicopter chassis' arithmetic and ray loops, and turret traverse.

pub(crate) mod wheeled;
use std::cell::OnceCell;

use godot::builtin::AnyArray;
use godot::classes::{
    Node3D, PhysicsDirectBodyState3D, PhysicsRayQueryParameters3D, PhysicsServer3D, RigidBody3D,
    VehicleBody3D, VehicleWheel3D,
};
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_vehicle::{
    Command, Contact, Handling, Hover, Motion, Rolling, Rub, Wheel, craft, deg_to_rad, felt,
    right_of, up_of,
};

/// Numbers per vehicle in [method GSSimVehicles.drive]'s inputs: throttle, steer, brake, handbrake, steering, then a
/// hover's ride height, lateral damping and ground mask.
pub(crate) const STRIDE: usize = 8;

pub(crate) fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub(crate) fn vector(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

pub(crate) fn xf(t: &Transform3D) -> Xform {
    Xform {
        rows: t.basis.rows.map(v3),
        origin: v3(t.origin),
    }
}

/// A script property as a float; 0 when it is not a number.
pub(crate) fn number(from: &Gd<Object>, name: &StringName) -> f64 {
    let v = from.get(name);
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}

fn push(body: &mut Gd<RigidBody3D>, force: Vec3, arm: Vec3) {
    body.apply_force_ex(vector(force))
        .position(vector(arm))
        .done();
}

pub(crate) fn motion(body: &Gd<RigidBody3D>) -> Motion {
    Motion {
        at: xf(&body.get_global_transform()),
        linear: v3(body.get_linear_velocity()),
        angular: v3(body.get_angular_velocity()),
    }
}

/// The `GSVehicleTunables` property names, made once.
pub(crate) struct Names {
    handling: [StringName; 9],
    hover: [StringName; 3],
}

impl Default for Names {
    fn default() -> Self {
        Self {
            handling: [
                "engine_force",
                "top_speed",
                "reverse_fraction",
                "brake_force",
                "handbrake_force",
                "steering_limit_deg",
                "steering_rate_deg",
                "steering_speed_falloff",
                "steering_return_deg",
            ]
            .map(StringName::from),
            hover: ["suspension_stiffness", "damping_compression", "mass"].map(StringName::from),
        }
    }
}

impl Names {
    fn hovering(&self, tunables: &Gd<Object>, ride_height: f64, lateral_damping: f64) -> Hover {
        let [stiffness, damping, mass] = std::array::from_fn(|i| number(tunables, &self.hover[i]));
        Hover {
            ride_height,
            lateral_damping,
            stiffness,
            damping,
            mass,
        }
    }

    fn handling(&self, tunables: &Gd<Object>) -> Handling {
        let [
            engine_force,
            top_speed,
            reverse_fraction,
            brake_force,
            handbrake_force,
            limit_deg,
            rate_deg,
            falloff,
            return_deg,
        ] = std::array::from_fn(|i| number(tunables, &self.handling[i]));
        Handling {
            engine_force,
            top_speed,
            reverse_fraction,
            brake_force,
            handbrake_force,
            limit_deg,
            rate_deg,
            falloff,
            return_deg,
        }
    }
}

struct Wheeled {
    body: Gd<VehicleBody3D>,
    /// Each wheel, and whether the handbrake acts on it.
    wheels: Vec<(Gd<VehicleWheel3D>, bool)>,
    driven: usize,
    held: usize,
}

struct Floating {
    body: Gd<RigidBody3D>,
    mounts: Vec<Vec3>,
    query: Gd<PhysicsRayQueryParameters3D>,
}

enum Kind {
    Wheeled(Wheeled),
    Hover(Floating),
}

/// One vehicle as [GSSimVehicles] drives it: its body, its tunables and what holds it up.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleRig {
    tunables: Option<Gd<Object>>,
    kind: Option<Kind>,
    /// Made by the first [method push]; a stock rig is driven with [GSSimVehicles]' names.
    names: OnceCell<Names>,
}

#[godot_api]
impl GSSimVehicleRig {
    /// The `_drive` half of one tick for a chassis whose own script has answered the rest: `row` is its [`STRIDE`] numbers
    /// with the steering already moved, `engine` its `engine_force_for`, `forward_speed` its vehicle's and `step` its
    /// `step_seconds`.
    #[func]
    fn push(
        &mut self,
        row: PackedFloat64Array,
        engine: f64,
        forward_speed: f64,
        step: f64,
        delta: f64,
    ) {
        crate::calls::hit("GSSimVehicleRig.push");
        let Some(&row) = row.as_slice().first_chunk::<STRIDE>() else {
            return;
        };
        let (Some(tunables), Some(kind)) = (&self.tunables, &mut self.kind) else {
            return;
        };
        if !tunables.is_instance_valid() {
            return;
        }
        let names = self.names.get_or_init(Names::default);
        let h = names.handling(tunables);
        let [
            throttle,
            steer,
            brake,
            handbrake,
            steering,
            ride_height,
            lateral_damping,
            mask,
        ] = row;
        let cmd = Command {
            throttle,
            steer,
            brake,
            handbrake: handbrake != 0.0,
        };
        match kind {
            Kind::Wheeled(w) if w.body.is_instance_valid() => {
                w.push(&h, &cmd, steering, engine, step);
            }
            Kind::Hover(f) if f.body.is_instance_valid() => {
                let hover = names.hovering(tunables, ride_height, lateral_damping);
                f.push(
                    &h,
                    &hover,
                    &cmd,
                    steering,
                    [engine, forward_speed],
                    mask as u32,
                    delta,
                );
            }
            _ => {}
        }
    }

    /// A `GSVehicleWheeled`: `handbrake` is 1 for each of `wheels` the handbrake acts on, `driven` how many have traction.
    #[func]
    fn set_wheeled(
        &mut self,
        body: Gd<VehicleBody3D>,
        tunables: Gd<Object>,
        wheels: AnyArray,
        handbrake: PackedByteArray,
        driven: i64,
    ) -> bool {
        crate::calls::hit("GSSimVehicleRig.set_wheeled");
        let held = handbrake.as_slice();
        let rows: Vec<_> = wheels
            .iter_shared()
            .zip(held)
            .filter_map(|(w, h)| Some((w.try_to::<Gd<VehicleWheel3D>>().ok()?, *h != 0)))
            .collect();
        if rows.is_empty() || rows.len() != wheels.len() {
            return false;
        }
        self.tunables = Some(tunables);
        self.kind = Some(Kind::Wheeled(Wheeled {
            body,
            held: rows.iter().filter(|(_, h)| *h).count(),
            wheels: rows,
            driven: usize::try_from(driven).unwrap_or(0),
        }));
        true
    }

    /// A `GSVehicleHover`, pushed up at `mounts` (body space).
    #[func]
    fn set_hover(
        &mut self,
        body: Gd<RigidBody3D>,
        tunables: Gd<Object>,
        mounts: PackedVector3Array,
    ) -> bool {
        crate::calls::hit("GSSimVehicleRig.set_hover");
        let mut query = PhysicsRayQueryParameters3D::new_gd();
        query.set_exclude(&array![body.get_rid()]);
        self.tunables = Some(tunables);
        self.kind = Some(Kind::Hover(Floating {
            body,
            mounts: mounts.as_slice().iter().map(|m| v3(*m)).collect(),
            query,
        }));
        true
    }
}

impl GSSimVehicleRig {
    pub(crate) fn floats(&self) -> bool {
        matches!(self.kind, Some(Kind::Hover(_)))
    }

    /// One tick; returns the steering after it.
    pub(crate) fn drive(
        &mut self,
        names: &Names,
        row: &[f64; STRIDE],
        fallback: f64,
        delta: f64,
    ) -> f64 {
        let [
            throttle,
            steer,
            brake,
            handbrake,
            steering,
            ride_height,
            lateral_damping,
            mask,
        ] = *row;
        let cmd = Command {
            throttle,
            steer,
            brake,
            handbrake: handbrake != 0.0,
        };
        let (Some(tunables), Some(kind)) = (&self.tunables, &mut self.kind) else {
            return steering;
        };
        if !tunables.is_instance_valid() {
            return steering;
        }
        let h = names.handling(tunables);
        match kind {
            Kind::Wheeled(w) => w.drive(&h, &cmd, steering, fallback, delta),
            Kind::Hover(f) => {
                let hover = names.hovering(tunables, ride_height, lateral_damping);
                f.drive(&h, &hover, &cmd, steering, mask as u32, delta)
            }
        }
    }
}

impl Wheeled {
    fn drive(&mut self, h: &Handling, cmd: &Command, was: f64, fallback: f64, delta: f64) -> f64 {
        if !self.body.is_instance_valid() {
            return was;
        }
        let speed = motion(&self.body.clone().upcast()).forward_speed();
        let steering = h.steer(was, cmd.steer, speed, delta);
        let step = Some(&self.body)
            .filter(|b| b.is_inside_tree())
            .map(|b| b.get_physics_process_delta_time())
            .filter(|s| *s > 0.0)
            .unwrap_or(fallback);
        self.push(h, cmd, steering, h.engine(cmd.throttle, speed), step);
        steering
    }

    /// `GSVehicleWheeled._drive`: the steering, the pull and the brakes, onto the body and its wheels.
    fn push(&mut self, h: &Handling, cmd: &Command, steering: f64, force: f64, step: f64) {
        self.body.set_steering((-steering) as f32);
        self.body
            .set_engine_force((-force / self.driven.max(1) as f64) as f32);
        let (foot, hand) = h.brakes(cmd, step, self.wheels.len(), self.held);
        for (wheel, held) in &mut self.wheels {
            if wheel.is_instance_valid() {
                wheel.set_brake((foot + if *held { hand } else { 0.0 }) as f32);
            }
        }
    }
}

impl Floating {
    fn drive(
        &mut self,
        h: &Handling,
        hover: &Hover,
        cmd: &Command,
        was: f64,
        mask: u32,
        delta: f64,
    ) -> f64 {
        if !self.body.is_instance_valid() {
            return was;
        }
        let now = motion(&self.body);
        let speed = now.forward_speed();
        let steering = h.steer(was, cmd.steer, speed, delta);
        let engine = h.engine(cmd.throttle, speed);
        self.push(h, hover, cmd, steering, [engine, speed], mask, delta);
        steering
    }

    /// `GSVehicleHover._drive`: the springs, then the thrust, the brakes, the turn and the lateral damper. `ask` is the
    /// engine force and the forward speed.
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        h: &Handling,
        hover: &Hover,
        cmd: &Command,
        steering: f64,
        ask: [f64; 2],
        mask: u32,
        delta: f64,
    ) {
        let now = motion(&self.body);
        let Some(mut space) = self
            .body
            .get_world_3d()
            .and_then(|w| w.get_direct_space_state())
        else {
            return;
        };
        self.query.set_collision_mask(mask);
        let mut grounded = false;
        for mount in &self.mounts {
            let (from, to) = hover.ray(&now.at, *mount);
            self.query.set_from(vector(from));
            self.query.set_to(vector(to));
            let hit = space.intersect_ray(&self.query);
            let Some(ground) = hit.get("position").and_then(|p| p.try_to::<Vector3>().ok()) else {
                continue;
            };
            grounded = true;
            let (force, arm) = hover.spring(&now, from, v3(ground));
            push(&mut self.body, force, arm);
        }
        if !grounded {
            return;
        }
        let [engine, speed] = ask;
        let thrust = hover.thrust_by(h, &now, cmd, steering, engine, speed, delta);
        self.body.apply_central_force(vector(thrust.engine));
        if let Some(braking) = thrust.braking {
            self.body.apply_central_force(vector(braking));
        }
        self.body.apply_torque(vector(thrust.torque));
        self.body.apply_central_force(vector(thrust.lateral));
    }
}

/// Drives rigs, all of a tick's in one call.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicles {
    names: Names,
}

#[godot_api]
impl GSSimVehicles {
    /// Steers and drives each of `rigs` by its [`STRIDE`] numbers of `inputs`, in order. `step` is the physics step of
    /// a body outside the tree. Returns each one's steering after the tick, in radians.
    #[func]
    fn drive(
        &mut self,
        rigs: AnyArray,
        inputs: PackedFloat64Array,
        delta: f64,
        step: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicles.drive");
        let rows = inputs.as_slice().as_chunks::<STRIDE>().0;
        rigs.iter_shared()
            .zip(rows)
            .map(|(rig, row)| match rig.try_to::<Gd<GSSimVehicleRig>>() {
                Ok(mut rig) => rig.bind_mut().drive(&self.names, row, step, delta),
                Err(_) => row[4],
            })
            .collect()
    }
}

struct Corner {
    node: Gd<VehicleWheel3D>,
    phase: f64,
    was_in_contact: bool,
    last_v: Vec3,
}

/// The `GSVehicleDamage` property names, made once.
struct DamageNames {
    wheels: StringName,
    state: StringName,
    wear: StringName,
    rub: [StringName; 4],
}

impl Default for DamageNames {
    fn default() -> Self {
        Self {
            wheels: "wheels".into(),
            state: "state".into(),
            wear: "wear".into(),
            rub: ["popped_drag", "hub_drag", "popped_wobble", "worn_wobble"].map(StringName::from),
        }
    }
}

/// The per-tick half of one `GSVehicleBreakage`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleBreakage {
    body: Option<Gd<RigidBody3D>>,
    damage: Option<Gd<Object>>,
    wheels: Vec<Corner>,
    names: DamageNames,
    prev_v: Vec3,
    mirror_last: Vec3,
}

#[godot_api]
impl GSSimVehicleBreakage {
    /// Watches `body` and its `wheels` from rest; `damage` is the model that says what is left of each wheel.
    #[func]
    fn load(&mut self, body: Gd<RigidBody3D>, damage: Gd<Object>, wheels: AnyArray) -> bool {
        crate::calls::hit("GSSimVehicleBreakage.load");
        let corners: Vec<Corner> = wheels
            .iter_shared()
            .filter_map(|w| w.try_to::<Gd<VehicleWheel3D>>().ok())
            .map(|node| Corner {
                node,
                phase: 0.0,
                was_in_contact: true,
                last_v: Vec3::default(),
            })
            .collect();
        if corners.len() != wheels.len() {
            return false;
        }
        self.wheels = corners;
        self.body = Some(body);
        self.damage = Some(damage);
        self.prev_v = Vec3::default();
        self.mirror_last = Vec3::default();
        true
    }

    /// Another damage model for the same body and wheels, which stay as they are.
    #[func]
    fn set_damage(&mut self, damage: Gd<Object>) {
        crate::calls::hit("GSSimVehicleBreakage.set_damage");
        self.damage = Some(damage);
    }

    /// What the body felt in the last step: `[-1, x, y, z, dv]` for a hit (world position), after which the script calls
    /// [method land] from 0; `[wheel, down]` for a wheel that came down hard, then [method land] from the next; or empty.
    #[func]
    fn feel(&mut self, hit_threshold: f64, landing_threshold: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleBreakage.feel");
        let Some(body) = self.body.clone().filter(Gd::is_instance_valid) else {
            return PackedFloat64Array::new();
        };
        let Some(state) = PhysicsServer3D::singleton().body_get_direct_state(body.get_rid()) else {
            return PackedFloat64Array::new();
        };
        let linear = v3(body.get_linear_velocity());
        let lost =
            self.prev_v - linear + v3(state.get_total_gravity()).scale(f64::from(state.get_step()));
        self.prev_v = linear;
        let hit = felt(
            contacts(&state),
            lost,
            f64::from(body.get_mass()),
            hit_threshold,
        );
        if let Some((at, dv)) = hit {
            let [x, y, z] = [at.x, at.y, at.z].map(f64::from);
            return PackedFloat64Array::from([-1.0, x, y, z, dv]);
        }
        self.landing(&body, 0, landing_threshold)
    }

    /// The first wheel from `from` on that came down at `landing_threshold` or faster: `[wheel, down]`, or empty.
    #[func]
    fn land(&mut self, from: i64, landing_threshold: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleBreakage.land");
        match self.body.clone().filter(Gd::is_instance_valid) {
            Some(body) => {
                self.landing(&body, usize::try_from(from).unwrap_or(0), landing_threshold)
            }
            None => PackedFloat64Array::new(),
        }
    }

    /// Puts the damaged wheels' drag and shake on the body; a mirror (`simulate` off) only scrapes. Returns five
    /// numbers for each wheel throwing sparks: wheel, position, speed.
    #[func]
    fn drag(&mut self, delta: f64, simulate: bool) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleBreakage.drag");
        let mut out = PackedFloat64Array::new();
        let live = self.body.clone().filter(Gd::is_instance_valid);
        let (Some(mut body), Some(damage)) = (live, self.damage.clone()) else {
            return out;
        };
        self.rub(&mut body, &damage, delta, simulate, &mut out);
        self.mirror_last = v3(body.get_global_position());
        out
    }
}

fn contacts(state: &Gd<PhysicsDirectBodyState3D>) -> impl Iterator<Item = Contact> {
    (0..state.get_contact_count()).map(|i| Contact {
        impulse: v3(state.get_contact_impulse(i)),
        at: v3(state.get_contact_local_position(i)),
        normal: v3(state.get_contact_local_normal(i)),
    })
}

fn scrape(out: &mut PackedFloat64Array, wheel: usize, at: Vec3, speed: f64) {
    out.push(wheel as f64);
    for v in [at.x, at.y, at.z] {
        out.push(f64::from(v));
    }
    out.push(speed);
}

impl GSSimVehicleBreakage {
    fn landing(
        &mut self,
        body: &Gd<RigidBody3D>,
        from: usize,
        threshold: f64,
    ) -> PackedFloat64Array {
        let now = motion(body);
        for (i, wheel) in self.wheels.iter_mut().enumerate().skip(from) {
            if !wheel.node.is_instance_valid() {
                continue;
            }
            let contact = wheel.node.is_in_contact();
            let arm = now.at.basis_xform(v3(wheel.node.get_position()));
            let point_v = now.linear + now.angular.cross(arm);
            let landed = contact && !wheel.was_in_contact;
            let before = std::mem::replace(&mut wheel.last_v, point_v);
            wheel.was_in_contact = contact;
            if !landed {
                continue;
            }
            let down = -f64::from(before.dot(v3(wheel.node.get_contact_normal())));
            if down >= threshold {
                return PackedFloat64Array::from([i as f64, down]);
            }
        }
        PackedFloat64Array::new()
    }

    fn rub(
        &mut self,
        body: &mut Gd<RigidBody3D>,
        damage: &Gd<Object>,
        delta: f64,
        simulate: bool,
        out: &mut PackedFloat64Array,
    ) {
        let Ok(left) = damage.get(&self.names.wheels).try_to::<AnyArray>() else {
            return;
        };
        let hurt: Vec<(usize, Wheel, f64)> = left
            .iter_shared()
            .take(self.wheels.len())
            .enumerate()
            .filter_map(|(i, w)| self.hurt(i, &w))
            .collect();
        if hurt.is_empty() {
            return;
        }
        let [popped_drag, hub_drag, popped_wobble, worn_wobble] =
            std::array::from_fn(|i| number(damage, &self.names.rub[i]));
        let rub = Rub {
            popped_drag,
            hub_drag,
            popped_wobble,
            worn_wobble,
        };
        let now = motion(body);
        let mass = f64::from(body.get_mass());
        let load = mass * 9.8 / self.wheels.len().max(1) as f64;
        let moved = f64::from((now.at.origin - self.mirror_last).length())
            / gs_sim_math::maxf(delta, 0.001);
        for (i, state, worn) in hurt {
            let wheel = &mut self.wheels[i];
            if !wheel.node.is_instance_valid() {
                continue;
            }
            let radius = f64::from(wheel.node.get_radius());
            if !simulate {
                if state != Wheel::Intact && moved > 2.0 && moved < 80.0 {
                    let at = v3(wheel.node.get_global_position()) - up_of(&now.at).scale(radius);
                    scrape(out, i, at, moved);
                }
                continue;
            }
            if !wheel.node.is_in_contact() {
                continue;
            }
            let arm = now.at.basis_xform(v3(wheel.node.get_position()));
            let rolling = Rolling {
                state,
                worn,
                radius,
                point_v: now.linear + now.angular.cross(arm),
                right: right_of(&now.at),
                mass,
                load,
            };
            let did = rub.step(&rolling, &mut wheel.phase, delta);
            for force in [did.drag, did.shake].into_iter().flatten() {
                push(body, force, arm);
            }
            if state == Wheel::Lost && did.speed > 2.0 {
                scrape(out, i, v3(wheel.node.get_contact_point()), did.speed);
            }
        }
    }

    /// Wheel `i` with its state and wear, when it is worn enough to be felt.
    fn hurt(&self, i: usize, wheel: &Variant) -> Option<(usize, Wheel, f64)> {
        let wheel = wheel.try_to::<Gd<Object>>().ok()?;
        match number(&wheel, &self.names.state) as i64 {
            0 => {
                let wear = number(&wheel, &self.names.wear);
                (wear >= 0.3).then_some((i, Wheel::Intact, wear))
            }
            1 => Some((i, Wheel::Popped, 1.0)),
            _ => Some((i, Wheel::Lost, 1.0)),
        }
    }
}

/// A chassis input long enough to read; empty forces for a short one.
fn solve(input: &PackedFloat64Array, f: fn(&[f64]) -> Vec<f64>) -> PackedFloat64Array {
    let input = input.as_slice();
    if input.len() < craft::ROWS {
        return PackedFloat64Array::new();
    }
    PackedFloat64Array::from(f(input))
}

/// What a water callback answered; anything but a number is no water.
fn height_of(answer: &Variant) -> f64 {
    answer.try_to_relaxed::<f64>().unwrap_or(f64::NAN)
}

/// The water over one hull point; NaN is none.
fn surface(row: &mut [f64; craft::ROW], height: f64) {
    if !height.is_nan() {
        row[3] = 1.0;
        row[4] = height;
    }
}

/// `GSVehicleMounts._pose`: each mount's nodes turned to its row; a node already there is not written.
pub(crate) fn turn_mounts(
    rows: &[f64],
    rests: &PackedVector2Array,
    yaw_nodes: &AnyArray,
    pitch_nodes: &AnyArray,
) {
    let nodes = yaw_nodes.iter_shared().zip(pitch_nodes.iter_shared());
    for ((row, rest), (yaw, pitch)) in rows
        .as_chunks::<{ craft::MOUNT_ROW }>()
        .0
        .iter()
        .zip(rests.as_slice())
        .zip(nodes)
    {
        if let Ok(Some(mut node)) = yaw.try_to::<Option<Gd<Node3D>>>() {
            let mut turn = node.get_rotation();
            let wanted = rest.x + row[0] as f32;
            if turn.y != wanted {
                turn.y = wanted;
                node.set_rotation(turn);
            }
        }
        if let Ok(Some(mut node)) = pitch.try_to::<Option<Gd<Node3D>>>() {
            let mut turn = node.get_rotation();
            let wanted = rest.y + row[1] as f32;
            if turn.x != wanted {
                turn.x = wanted;
                node.set_rotation(turn);
            }
        }
    }
}

/// gs-vehicle's `gs_vehicle_physics.gd` and the ray loops of `gs_vehicle_craft.gd`, `gs_vehicle_boat.gd`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
struct GSSimVehicleCraft {
    cache: Option<Box<Cache>>,
    last_at: Vector3,
    last_velocity: Vector3,
    moving: bool,
}

/// The chassis properties [`GSSimVehicleCraft::tick`] reads, in [`KEYS`]' order.
const KEYS: [&str; 39] = [
    "steering",
    "_state",
    "_extent",
    "_inertia_mass",
    "ground_mask",
    "crash_speed",
    "turn_rate_deg",
    "grip_along",
    "grip_across",
    "grip",
    "wheelie_deg",
    "max_lean_deg",
    "air_pitch_rate_deg",
    "draft",
    "side_damping",
    "drag_along",
    "rudder",
    "heave_damping",
    "water_height",
    "water_level",
    "boost_multiple",
    "stall_speed",
    "stall_angle_deg",
    "corner_speed",
    "pitch_rate_deg",
    "roll_rate_deg",
    "yaw_rate_deg",
    "nose_wheel_deg",
    "zero_lift_drag",
    "lever_rate",
    "suspension_travel",
    "_crew_on",
    "spool_up",
    "spool_down",
    "climb",
    "sink",
    "forward_drag",
    "max_tilt_deg",
    "stability",
];

struct Cache {
    names: Names,
    keys: [StringName; KEYS.len()],
}

impl Cache {
    fn get(&self, from: &Gd<Object>, key: &str) -> Variant {
        let i = KEYS.iter().position(|k| *k == key).unwrap_or(0);
        from.get(&self.keys[i])
    }

    fn number(&self, from: &Gd<Object>, key: &str) -> f64 {
        let i = KEYS.iter().position(|k| *k == key).unwrap_or(0);
        number(from, &self.keys[i])
    }
}

impl GSSimVehicleCraft {
    /// `GSVehicleChassis` craft's `_feel_crash`: the speed change of a crash, or 0.
    fn felt(&mut self, at: Vector3, v: Vector3, crash_speed: f64, g: f64, delta: f64) -> f64 {
        let placed = f64::from(at.distance_to(self.last_at))
            > (f64::from(self.last_velocity.length()) + f64::from(v.length())) * delta + 1.0;
        self.last_at = at;
        let change = f64::from(
            (v - self.last_velocity + Vector3::new(0.0, (g * delta) as f32, 0.0)).length(),
        );
        self.last_velocity = v;
        let had = std::mem::replace(&mut self.moving, true);
        if had && !placed && crash_speed > 0.0 && change > crash_speed {
            change
        } else {
            0.0
        }
    }
}

#[godot_api]
impl GSSimVehicleCraft {
    /// One ray of `length` down the body from each of `mounts`, as rows of nine.
    #[func]
    fn probe(
        &mut self,
        body: Gd<RigidBody3D>,
        mounts: PackedVector3Array,
        sides: PackedFloat64Array,
        length: f64,
        mask: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.probe");
        let mut out = vec![0.0; mounts.len() * craft::ROW];
        let Some(mut space) = body.get_world_3d().and_then(|w| w.get_direct_space_state()) else {
            return PackedFloat64Array::from(out);
        };
        let mut query = PhysicsRayQueryParameters3D::new_gd();
        query.set_collision_mask(mask as u32);
        let mut exclude = Array::new();
        exclude.push(body.get_rid());
        query.set_exclude(&exclude);
        let at = body.get_global_transform();
        let down = -at.basis.col_b();
        for ((row, mount), side) in out
            .as_chunks_mut::<{ craft::ROW }>()
            .0
            .iter_mut()
            .zip(mounts.as_slice())
            .zip(sides.as_slice())
        {
            let from = at * *mount;
            row[0] = f64::from(from.x);
            row[1] = f64::from(from.y);
            row[2] = f64::from(from.z);
            row[8] = *side;
            query.set_from(from);
            query.set_to(from + down * length as f32);
            let hit = space.intersect_ray(&query);
            let (Some(position), Some(normal)) = (hit.get("position"), hit.get("normal")) else {
                continue;
            };
            let normal = normal.to::<Vector3>();
            row[3] = 1.0;
            row[4] = f64::from(from.distance_to(position.to::<Vector3>()));
            row[5] = f64::from(normal.x);
            row[6] = f64::from(normal.y);
            row[7] = f64::from(normal.z);
        }
        PackedFloat64Array::from(out)
    }

    /// The water's height at each of `mounts`, from `water(x, z)`; NaN is no water.
    #[func]
    fn water(
        &mut self,
        body: Gd<RigidBody3D>,
        mounts: PackedVector3Array,
        sides: PackedFloat64Array,
        water: Callable,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.water");
        let mut out = vec![0.0; mounts.len() * craft::ROW];
        let at = body.get_global_transform();
        for ((row, mount), side) in out
            .as_chunks_mut::<{ craft::ROW }>()
            .0
            .iter_mut()
            .zip(mounts.as_slice())
            .zip(sides.as_slice())
        {
            let point = at * *mount;
            row[0] = f64::from(point.x);
            row[1] = f64::from(point.y);
            row[2] = f64::from(point.z);
            row[8] = *side;
            let height = water.call(&[
                f64::from(point.x).to_variant(),
                f64::from(point.z).to_variant(),
            ]);
            surface(row, height_of(&height));
        }
        PackedFloat64Array::from(out)
    }

    /// One whole tick of a stock chassis: read `body`, probe the ground (or `water`, a Callable or a flat height),
    /// solve and push. `numbers` is the command's nine then the chassis' own. Returns the four state numbers.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        kind: i64,
        mut body: Gd<RigidBody3D>,
        numbers: PackedFloat64Array,
        mounts: PackedVector3Array,
        sides: PackedFloat64Array,
        length: f64,
        mask: i64,
        gravity: f64,
        delta: f64,
        water: Variant,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.step");
        let at = body.get_global_transform();
        let com = at * body.get_center_of_mass();
        let mut input = Vec::with_capacity(craft::ROWS + mounts.len() * craft::ROW);
        for v in [
            at.basis.col_a(),
            at.basis.col_b(),
            at.basis.col_c(),
            at.origin,
            body.get_linear_velocity(),
            body.get_angular_velocity(),
        ] {
            input.extend([f64::from(v.x), f64::from(v.y), f64::from(v.z)]);
        }
        let i = body.get_inertia();
        input.extend([f64::from(body.get_mass()), delta]);
        input.extend([f64::from(i.x), f64::from(i.y), f64::from(i.z), gravity]);
        input.extend([f64::from(com.x), f64::from(com.y), f64::from(com.z)]);
        input.extend_from_slice(numbers.as_slice());
        input.resize(craft::ROWS, 0.0);
        let rows = if water.is_nil() {
            self.probe(body.clone(), mounts, sides, length, mask)
        } else if let Ok(water) = water.try_to::<Callable>() {
            self.water(body.clone(), mounts, sides, water)
        } else {
            let height = height_of(&water);
            let mut out = vec![0.0; mounts.len() * craft::ROW];
            for ((row, mount), side) in out
                .as_chunks_mut::<{ craft::ROW }>()
                .0
                .iter_mut()
                .zip(mounts.as_slice())
                .zip(sides.as_slice())
            {
                let point = at * *mount;
                row[0] = f64::from(point.x);
                row[1] = f64::from(point.y);
                row[2] = f64::from(point.z);
                row[8] = *side;
                surface(row, height);
            }
            PackedFloat64Array::from(out)
        };
        input.extend_from_slice(rows.as_slice());
        let Some(out) = craft::solve(kind, &input) else {
            return PackedFloat64Array::new();
        };
        let at3 = |i: usize| Vector3::new(out[i] as f32, out[i + 1] as f32, out[i + 2] as f32);
        let torque = at3(4);
        if torque != Vector3::ZERO {
            body.apply_torque(torque);
        }
        for f in (craft::HEAD..out.len()).step_by(6) {
            body.apply_force_ex(at3(f)).position(at3(f + 3)).done();
        }
        PackedFloat64Array::from(&out[..4])
    }

    /// A stock craft chassis' whole tick: the steering, its `_params`, the step and the crash check.
    /// `command` is throttle, steer, brake, handbrake, pitch, roll, yaw, boost, stunt, already sanitised.
    /// Answers the steering, the four state numbers and the speed change of a crash (0 for none).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn tick(
        &mut self,
        kind: i64,
        mut chassis: Gd<Object>,
        tunables: Gd<Object>,
        body: Gd<RigidBody3D>,
        command: PackedFloat64Array,
        mounts: PackedVector3Array,
        sides: PackedFloat64Array,
        gravity: f64,
        delta: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.tick");
        let cache = self.cache.take().unwrap_or_else(|| {
            Box::new(Cache {
                names: Names::default(),
                keys: KEYS.map(StringName::from),
            })
        });
        let cmd = command.as_slice();
        if cmd.len() < 9 {
            self.cache = Some(cache);
            return PackedFloat64Array::new();
        }
        let h = cache.names.handling(&tunables);
        let at = body.get_global_transform();
        let v = body.get_linear_velocity();
        let forward = f64::from(v.dot(-at.basis.col_c()));
        let steering = h.steer(cache.number(&chassis, "steering"), cmd[1], forward, delta);
        let mut state = cache
            .get(&chassis, "_state")
            .try_to::<PackedFloat64Array>()
            .map(|s| s.to_vec())
            .unwrap_or_default();
        state.resize(4, 0.0);
        let g = gravity * f64::from(body.get_gravity_scale());
        let mut change = 0.0;
        if body.is_inside_tree() && delta > 0.0 {
            let mass = f64::from(body.get_mass());
            if mass != cache.number(&chassis, "_inertia_mass") {
                chassis.call("_fit_inertia", &[body.to_variant()]);
            }
            let extent = cache
                .get(&chassis, "_extent")
                .try_to::<Vector3>()
                .unwrap_or_default();
            let travel = number(&tunables, &cache.keys[30]);
            let ray = f64::from(extent.y) + travel;
            let n = |key: &str| cache.number(&chassis, key);
            let rad = |key: &str| deg_to_rad(cache.number(&chassis, key));
            let mut numbers = cmd[..9].to_vec();
            let mut water = Variant::nil();
            match kind {
                0 => numbers.extend([
                    f64::from(extent.x) * 0.85,
                    h.top_speed,
                    h.reverse_fraction,
                    h.engine_force,
                    h.brake_force,
                    rad("turn_rate_deg"),
                    ray,
                    travel * 0.5,
                    n("grip_along"),
                    n("grip_across"),
                    state[0],
                ]),
                1 => numbers.extend([
                    h.engine(cmd[0], forward),
                    h.brake_force,
                    steering,
                    f64::from(extent.z) * 1.8,
                    ray,
                    travel * 0.5,
                    n("grip"),
                    rad("wheelie_deg"),
                    rad("max_lean_deg"),
                    rad("air_pitch_rate_deg"),
                    f64::from(extent.z) * 0.9,
                ]),
                2 => {
                    let surface = cache.get(&chassis, "water_height");
                    water = match surface.try_to::<Callable>() {
                        Ok(c) if c.is_valid() => surface,
                        _ => cache.get(&chassis, "water_level"),
                    };
                    numbers.extend([
                        h.engine(cmd[0], forward),
                        n("draft"),
                        n("side_damping"),
                        n("drag_along"),
                        steering,
                        n("rudder"),
                        n("heave_damping"),
                        f64::from(extent.z),
                        state[0],
                    ]);
                }
                4 => numbers.extend([
                    state[0],
                    h.engine_force,
                    n("_crew_on"),
                    n("spool_up"),
                    n("spool_down"),
                    n("climb"),
                    n("sink"),
                    n("heave_damping"),
                    n("forward_drag"),
                    ray,
                    travel * 0.5,
                    rad("pitch_rate_deg"),
                    rad("roll_rate_deg"),
                    rad("yaw_rate_deg"),
                    rad("max_tilt_deg"),
                    n("stability"),
                ]),
                _ => {
                    let stall = n("stall_speed");
                    let cl = 0.15 + 4.5 * rad("stall_angle_deg");
                    let tunable_mass = number(&tunables, &cache.names.hover[2]);
                    numbers.extend([
                        state[0],
                        h.engine_force,
                        n("boost_multiple"),
                        tunable_mass * gravity / (0.6125 * stall * stall * cl),
                        rad("pitch_rate_deg"),
                        rad("roll_rate_deg"),
                        rad("yaw_rate_deg"),
                        n("corner_speed"),
                        rad("stall_angle_deg"),
                        ray,
                        travel * 0.5,
                        h.brake_force,
                        rad("nose_wheel_deg"),
                        n("zero_lift_drag"),
                        n("lever_rate"),
                    ]);
                }
            }
            let mask = cache
                .get(&chassis, "ground_mask")
                .try_to::<i64>()
                .unwrap_or(1);
            let out = self.step(
                kind,
                body,
                PackedFloat64Array::from(numbers),
                mounts,
                sides,
                ray,
                mask,
                g,
                delta,
                water,
            );
            if out.len() == 4 {
                state = out.to_vec();
            }
            change = self.felt(
                at.origin,
                v,
                cache.number(&chassis, "crash_speed"),
                g,
                delta,
            );
        }
        self.cache = Some(cache);
        let mut answer = vec![steering];
        answer.extend(state);
        answer.push(change);
        PackedFloat64Array::from(answer)
    }

    #[func]
    fn tracked(&mut self, input: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.tracked");
        solve(&input, craft::tracked)
    }

    #[func]
    fn bike(&mut self, input: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.bike");
        solve(&input, craft::bike)
    }

    #[func]
    fn boat(&mut self, input: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.boat");
        solve(&input, craft::boat)
    }

    #[func]
    fn jet(&mut self, input: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.jet");
        solve(&input, craft::jet)
    }

    #[func]
    fn heli(&mut self, input: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.heli");
        solve(&input, craft::heli)
    }

    /// `GSVehicleMounts.step`: the timers and aim of every mount, and the nodes turned to match.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn mounts_step(
        &mut self,
        rows: PackedFloat64Array,
        delta: f64,
        rests: PackedVector2Array,
        yaw_nodes: AnyArray,
        pitch_nodes: AnyArray,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.mounts_step");
        let mut out = rows.to_vec();
        craft::mounts(&mut out, delta);
        turn_mounts(&out, &rests, &yaw_nodes, &pitch_nodes);
        PackedFloat64Array::from(out)
    }

    /// `GSVehicleMounts._pose` alone, for rows that came over the wire.
    #[func]
    fn mounts_pose(
        &mut self,
        rows: PackedFloat64Array,
        rests: PackedVector2Array,
        yaw_nodes: AnyArray,
        pitch_nodes: AnyArray,
    ) {
        crate::calls::hit("GSSimVehicleCraft.mounts_pose");
        turn_mounts(rows.as_slice(), &rests, &yaw_nodes, &pitch_nodes);
    }

    /// Turret rows stepped by `delta`.
    #[func]
    fn mounts(&mut self, rows: PackedFloat64Array, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.mounts");
        let mut out = rows.to_vec();
        craft::mounts(&mut out, delta);
        PackedFloat64Array::from(out)
    }
}

/// The rig a chassis with its own hooks writes through (`GSVehicleChassis._push_rig`), made again when the body or
/// the tunables are swapped.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehiclePush {
    tunables: Option<InstanceId>,
    node: Option<InstanceId>,
    made: Option<Gd<RefCounted>>,
}

#[godot_api]
impl GSSimVehiclePush {
    /// `chassis._make_rig()` for these tunables and this node, kept until either changes.
    #[func]
    fn rig(
        &mut self,
        mut chassis: Gd<Object>,
        tunables: Option<Gd<Object>>,
        node: Option<Gd<Object>>,
    ) -> Option<Gd<RefCounted>> {
        crate::calls::hit("GSSimVehiclePush.rig");
        let tunables = tunables.map(|t| t.instance_id());
        let node = node.map(|n| n.instance_id());
        if (self.tunables, self.node) != (tunables, node) {
            self.tunables = tunables;
            self.node = node;
            self.made = chassis.call("_make_rig", &[]).try_to().ok().flatten();
        }
        self.made.clone()
    }
}
