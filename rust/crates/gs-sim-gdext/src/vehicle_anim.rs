//! `GSSimVehicleAnim`: gs-vehicle's animator for one vehicle. The motion arithmetic is `gs_sim_vehicle::anim`; this
//! reads the body and writes the nodes, so one call a drawn frame does the whole vehicle.

use godot::classes::{
    BaseMaterial3D, INode, Node3D, PhysicsRayQueryParameters3D, RigidBody3D, VehicleWheel3D,
};
use godot::prelude::*;
use gs_sim_vehicle::anim::{Anim, Params};

const ROW: usize = 7;
/// Never fed, a vehicle faster than this counts as occupied.
const MOVING_SPEED: f32 = 1.3;
/// Past this from the camera the wheels stop feeling for the ground.
const RAY_RANGE: f32 = 80.0;
/// How far down the gear looks for the ground.
const HEIGHT_REACH: f32 = 200.0;

struct Wheel {
    /// The hub at rest, in the body's space.
    rest: Vector3,
    radius: f32,
    travel: f32,
    /// A `VehicleWheel3D` of a simulated body already moves itself.
    driven: bool,
}

/// What the physics tick asks of the world for one drawn vehicle.
struct Ground {
    body: Gd<Node3D>,
    ray: Gd<PhysicsRayQueryParameters3D>,
    wheels: Vec<Wheel>,
    rises: Vec<f64>,
    height: f64,
    height_wait: f64,
    last_at: Vector3,
    moving: bool,
}

enum Target {
    Node(Gd<Node3D>, Transform3D),
    Material(Gd<BaseMaterial3D>),
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
struct GSSimVehicleAnim {
    anim: Option<Anim>,
    targets: Vec<Target>,
    ops: Vec<f64>,
    sources: Vec<f64>,
    ground: Option<Ground>,
    inputs: Vec<f64>,
    /// 1 or 0 when the game feeds it, -1 to go by the speed.
    #[init(val = -1)]
    aboard: i64,
    /// The clip bits the script last played.
    #[init(val = -1)]
    played: i64,
}

#[godot_api]
impl GSSimVehicleAnim {
    /// `params` is `[wheelbase, half_track, max_steer_rad, top_speed, gear_height, gear_speed]`. `ops` is rows of
    /// `[target, op, source, gain, x, y, z]`, a target's rows together; `targets` are `Node3D`s or materials.
    #[func]
    fn setup(
        &mut self,
        params: PackedFloat64Array,
        ops: PackedFloat64Array,
        targets: VarArray,
    ) -> bool {
        crate::calls::hit("GSSimVehicleAnim.setup");
        let p = params.as_slice();
        if p.len() < 6 || !ops.len().is_multiple_of(ROW) {
            return false;
        }
        self.anim = Some(Anim::new(Params {
            wheelbase: p[0],
            half_track: p[1],
            max_steer: p[2],
            top_speed: p[3],
            gear_height: p[4],
            gear_speed: p[5],
        }));
        self.targets.clear();
        for target in targets.iter_shared() {
            if let Ok(node) = target.try_to::<Gd<Node3D>>() {
                let rest = node.get_transform();
                self.targets.push(Target::Node(node, rest));
            } else if let Ok(material) = target.try_to::<Gd<BaseMaterial3D>>() {
                self.targets.push(Target::Material(material));
            } else {
                return false;
            }
        }
        self.ops = ops.to_vec();
        true
    }

    /// Takes the ground queries: `ray` excludes the body already, `wheels` are the hubs that feel for the ground,
    /// with their `radius` and `travel` in the same order.
    #[func]
    fn rig_ground(
        &mut self,
        body: Gd<Node3D>,
        ray: Gd<PhysicsRayQueryParameters3D>,
        wheels: VarArray,
        radius: PackedFloat32Array,
        travel: PackedFloat32Array,
    ) -> bool {
        crate::calls::hit("GSSimVehicleAnim.rig_ground");
        let inverse = body.get_global_transform().affine_inverse();
        let mut rigged = Vec::with_capacity(wheels.len());
        for (i, wheel) in wheels.iter_shared().enumerate() {
            let (Ok(node), Some(&radius), Some(&travel)) = (
                wheel.try_to::<Gd<Node3D>>(),
                radius.as_slice().get(i),
                travel.as_slice().get(i),
            ) else {
                return false;
            };
            rigged.push(Wheel {
                rest: inverse * node.get_global_position(),
                radius,
                travel,
                driven: node.try_cast::<VehicleWheel3D>().is_ok(),
            });
        }
        let rises = vec![0.0; rigged.len()];
        let last_at = body.get_global_position();
        self.ground = Some(Ground {
            body,
            ray,
            wheels: rigged,
            rises,
            height: 0.0,
            height_wait: 0.0,
            last_at,
            moving: false,
        });
        true
    }

    /// One physics tick: the speed and the height over the ground four times a second, the wheels' rise every tick
    /// while a camera is near. `gear` says something needs the height.
    #[func]
    fn feel(&mut self, delta: f64, gear: bool) {
        crate::calls::hit("GSSimVehicleAnim.feel");
        let Some(ground) = self.ground.as_mut() else {
            return;
        };
        if !ground.body.is_instance_valid() || !ground.body.is_visible_in_tree() {
            return;
        }
        ground.height_wait -= delta;
        let measure = ground.height_wait <= 0.0;
        if measure {
            ground.height_wait = 0.25;
            let here = ground.body.get_global_position();
            ground.moving =
                here.distance_squared_to(ground.last_at) > MOVING_SPEED * MOVING_SPEED / 16.0;
            ground.last_at = here;
        }
        if !(measure && gear) && ground.wheels.is_empty() {
            return;
        }
        let Some(mut space) = ground
            .body
            .get_world_3d()
            .and_then(|w| w.get_direct_space_state())
        else {
            return;
        };
        if measure && gear {
            let from = ground.body.get_global_position();
            ground.ray.set_from(from);
            ground.ray.set_to(from + Vector3::DOWN * HEIGHT_REACH);
            let hit = space.intersect_ray(&ground.ray);
            ground.height = f64::from(
                hit.get("position")
                    .and_then(|p| p.try_to::<Vector3>().ok())
                    .map_or(HEIGHT_REACH, |p| from.y - p.y),
            );
        }
        if ground.wheels.is_empty() {
            return;
        }
        let at = ground.body.get_global_transform();
        let near = ground
            .body
            .get_viewport()
            .and_then(|v| v.get_camera_3d())
            .is_some_and(|c| {
                c.get_global_position().distance_squared_to(at.origin) < RAY_RANGE * RAY_RANGE
            });
        let up = at.basis.col_b();
        let simulated = ground
            .body
            .clone()
            .try_cast::<RigidBody3D>()
            .is_ok_and(|b| !b.is_freeze_enabled());
        for (wheel, rise) in ground.wheels.iter().zip(ground.rises.iter_mut()) {
            *rise = 0.0;
            if !near || (simulated && wheel.driven) {
                continue;
            }
            let hub = at * wheel.rest;
            ground.ray.set_from(hub + up * wheel.travel);
            ground.ray.set_to(hub - up * (wheel.radius + wheel.travel));
            let hit = space.intersect_ray(&ground.ray);
            *rise = f64::from(
                hit.get("position")
                    .and_then(|p| p.try_to::<Vector3>().ok())
                    .map_or(-wheel.travel, |p| {
                        ((p - hub).dot(up) + wheel.radius).clamp(-wheel.travel, wheel.travel)
                    }),
            );
        }
    }

    /// One drawn frame with what [`Self::feel`] found. `occupied` is 1 or 0 when the game feeds it, -1 to go by the
    /// speed; returns as [`Self::step`] does.
    #[func]
    fn step_felt(&mut self, delta: f64, body: Transform3D, occupied: i64, frozen: bool) -> i64 {
        crate::calls::hit("GSSimVehicleAnim.step_felt");
        let mut inputs = std::mem::take(&mut self.inputs);
        inputs.clear();
        let ground = self.ground.as_ref();
        let aboard = match occupied {
            0 => false,
            1 => true,
            _ => ground.is_some_and(|g| g.moving),
        };
        inputs.push(if aboard { 1.0 } else { 0.0 });
        inputs.push(ground.map_or(0.0, |g| g.height));
        inputs.push(if frozen { 1.0 } else { 0.0 });
        if let Some(ground) = ground {
            inputs.extend_from_slice(&ground.rises);
        }
        let flags = self.advance(delta, body, &inputs);
        self.inputs = inputs;
        flags
    }

    /// Whether anyone is aboard, from a game that knows.
    #[func]
    fn feed(&mut self, occupied: bool) {
        crate::calls::hit("GSSimVehicleAnim.feed");
        self.aboard = i64::from(occupied);
    }

    /// One drawn frame of the animator [param node]: poses a body that is shown, and calls the script's `_play` when the
    /// gear, canopy or stand bits changed.
    #[func(gd_self)]
    fn frame(mut this: Gd<Self>, mut node: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimVehicleAnim.frame");
        let flags = {
            let mut anim = this.bind_mut();
            let Some(body) = anim.ground.as_ref().map(|g| g.body.clone()) else {
                return;
            };
            if !body.is_instance_valid() || !body.is_visible_in_tree() {
                return;
            }
            let at = body.get_global_transform();
            let frozen = body
                .try_cast::<RigidBody3D>()
                .map_or(true, |b| b.is_freeze_enabled());
            let aboard = anim.aboard;
            let flags = anim.step_felt(delta, at, aboard, frozen);
            if flags == anim.played {
                return;
            }
            anim.played = flags;
            flags
        };
        node.call("_play", &[flags.to_variant()]);
    }

    /// The node, a child of the animator [param node], that runs [`Self::feel`] on every physics tick and
    /// [`Self::frame`] on every drawn frame. `gear` says something needs the height over the ground.
    #[func(gd_self)]
    fn ticker(this: Gd<Self>, node: Gd<Node>, gear: bool) -> Gd<Node> {
        crate::calls::hit("GSSimVehicleAnim.ticker");
        let mut ticker = GSSimVehicleAnimTicker::new_alloc();
        {
            let mut own = ticker.bind_mut();
            own.of = Some((this, node));
            own.gear = gear;
        }
        ticker.upcast()
    }

    /// Says `rotor` is a source here; a library without this has the suspension one place earlier.
    #[func]
    fn has_rotor(&self) -> bool {
        crate::calls::hit("GSSimVehicleAnim.has_rotor");
        true
    }

    #[func]
    fn fire(&mut self, index: i64) {
        crate::calls::hit("GSSimVehicleAnim.fire");
        if let (Some(anim), Ok(i)) = (self.anim.as_mut(), usize::try_from(index)) {
            anim.fire(i);
        }
    }

    /// One drawn frame. `inputs` is `[occupied, height, frozen, suspension..]`; returns the gear, canopy and stand
    /// bits, or -1 before `setup`.
    #[func]
    fn step(&mut self, delta: f64, body: Transform3D, inputs: PackedFloat64Array) -> i64 {
        crate::calls::hit("GSSimVehicleAnim.step");
        self.advance(delta, body, inputs.as_slice())
    }
}

impl GSSimVehicleAnim {
    fn advance(&mut self, delta: f64, body: Transform3D, inputs: &[f64]) -> i64 {
        let Some(anim) = self.anim.as_mut() else {
            return -1;
        };
        let wide = |v: Vector3| [f64::from(v.x), f64::from(v.y), f64::from(v.z)];
        let basis = [
            wide(body.basis.col_a()),
            wide(body.basis.col_b()),
            wide(body.basis.col_c()),
        ];
        let flags = anim.step(delta, wide(body.origin), basis, inputs, &mut self.sources);
        let rows = self.ops.len() / ROW;
        let mut first = 0;
        while first < rows {
            let target = self.ops[first * ROW] as usize;
            let mut end = first + 1;
            while end < rows && self.ops[end * ROW] as usize == target {
                end += 1;
            }
            pose(
                self.targets.get_mut(target),
                &self.ops[first * ROW..end * ROW],
                &self.sources,
            );
            first = end;
        }
        flags
    }
}

fn pose(target: Option<&mut Target>, ops: &[f64], sources: &[f64]) {
    let value = |row: &[f64]| sources.get(row[2] as usize).copied().unwrap_or(0.0) * row[3];
    let axis = |row: &[f64]| Vector3::new(row[4] as f32, row[5] as f32, row[6] as f32);
    match target {
        Some(Target::Material(material)) => {
            let mut offset = material.get_uv1_offset();
            for row in ops.as_chunks::<ROW>().0 {
                let turns = value(row).rem_euclid(1.0) as f32;
                offset = axis(row) * turns;
            }
            material.set_uv1_offset(offset);
        }
        Some(Target::Node(node, rest)) => {
            if !node.is_instance_valid() {
                return;
            }
            let mut origin = rest.origin;
            let mut basis = rest.basis;
            let mut scale = Vector3::ONE;
            for row in ops.as_chunks::<ROW>().0 {
                match row[1] as i64 {
                    0 => origin += axis(row) * value(row) as f32,
                    1 => {
                        let turn = value(row).rem_euclid(std::f64::consts::TAU) as f32;
                        basis = basis * Basis::from_axis_angle(axis(row), turn);
                    }
                    3 => {
                        let v = value(row) as f32;
                        scale += axis(row) * (v - 1.0);
                        node.set_visible(v > 0.02);
                    }
                    _ => {}
                }
            }
            if scale != Vector3::ONE {
                basis = basis * Basis::from_scale(scale.coord_max(Vector3::splat(0.01)));
            }
            node.set_transform(Transform3D::new(basis, origin));
        }
        None => {}
    }
}

/// `GSSimVehicleAnimTicker`: animates its vehicle, the world asked from the physics tick alone.
#[derive(GodotClass)]
#[class(base = Node, init)]
struct GSSimVehicleAnimTicker {
    of: Option<(Gd<GSSimVehicleAnim>, Gd<Node>)>,
    gear: bool,
}

#[godot_api]
impl INode for GSSimVehicleAnimTicker {
    fn physics_process(&mut self, delta: f64) {
        if let Some((anim, _)) = self.of.as_mut() {
            anim.bind_mut().feel(delta, self.gear);
        }
    }

    fn process(&mut self, delta: f64) {
        if let Some((anim, node)) = self.of.as_ref().filter(|(_, n)| n.is_instance_valid()) {
            GSSimVehicleAnim::frame(anim.clone(), node.clone(), delta);
        }
    }
}
