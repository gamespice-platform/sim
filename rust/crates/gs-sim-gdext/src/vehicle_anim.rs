//! `GSSimVehicleAnim`: gs-vehicle's animator for one vehicle. The motion arithmetic is `gs_sim_vehicle::anim`; this
//! reads the body and writes the nodes, so one call a drawn frame does the whole vehicle.

use godot::classes::{BaseMaterial3D, Node3D};
use godot::prelude::*;
use gs_sim_vehicle::anim::{Anim, Params};

const ROW: usize = 7;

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
        let Some(anim) = self.anim.as_mut() else {
            return -1;
        };
        let wide = |v: Vector3| [f64::from(v.x), f64::from(v.y), f64::from(v.z)];
        let basis = [
            wide(body.basis.col_a()),
            wide(body.basis.col_b()),
            wide(body.basis.col_c()),
        ];
        let flags = anim.step(
            delta,
            wide(body.origin),
            basis,
            inputs.as_slice(),
            &mut self.sources,
        );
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
