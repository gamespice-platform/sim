//! `GSSimDropRays`: the lying weapons a shot can cross. The script adds a body with its box when it drops it and
//! removes it when it goes; the ray reads each body's transform and does the slabs here.

use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_weapon::drop_ray;

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// The engine's own inverse: gdext's `affine_inverse` rounds differently, and the script's ray uses the engine's.
fn inverse(t: &Transform3D) -> Xform {
    Xform {
        rows: t.basis.rows.map(v3),
        origin: v3(t.origin),
    }
    .affine_inverse()
}

struct Drop {
    id: i64,
    body: Gd<Node3D>,
    centre: [f32; 3],
    half: [f32; 3],
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDropRays {
    drops: Vec<Drop>,
}

#[godot_api]
impl GSSimDropRays {
    /// Drop [param id] lies as [param body] with a box of [param half] sizes at [param centre] in its frame.
    /// Kept in the order added, as the script's dictionary.
    #[func]
    pub(crate) fn add(&mut self, id: i64, body: Gd<Node3D>, centre: Vector3, half: Vector3) {
        crate::calls::hit("GSSimDropRays.add");
        let drop = Drop {
            id,
            body,
            centre: [centre.x, centre.y, centre.z],
            half: [half.x, half.y, half.z],
        };
        match self.drops.iter_mut().find(|d| d.id == id) {
            Some(old) => *old = drop,
            None => self.drops.push(drop),
        }
    }

    #[func]
    pub(crate) fn remove(&mut self, id: i64) {
        crate::calls::hit("GSSimDropRays.remove");
        self.drops.retain(|d| d.id != id);
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimDropRays.count");
        self.drops.len() as i64
    }

    /// A sphere round each box, in the order added: [centres, radii].
    #[func]
    pub(crate) fn bounds(&self) -> VarArray {
        crate::calls::hit("GSSimDropRays.bounds");
        let mut centres = PackedVector3Array::new();
        let mut radii = PackedFloat64Array::new();
        for d in self.drops.iter().filter(|d| d.body.is_instance_valid()) {
            let t = d.body.get_global_transform();
            let pose = Xform {
                rows: t.basis.rows.map(v3),
                origin: v3(t.origin),
            };
            let at = pose.xform(Vec3::new(d.centre[0], d.centre[1], d.centre[2]));
            centres.push(Vector3::new(at.x, at.y, at.z));
            let half = Vec3::new(d.half[0], d.half[1], d.half[2]);
            radii.push(f64::from(half.length()));
        }
        varray![&centres, &radii]
    }

    /// The first box the segment from [param from] to [param to] enters, as [id, distance]; empty for none.
    #[func]
    pub(crate) fn raycast(&self, from: Vector3, to: Vector3) -> PackedFloat64Array {
        crate::calls::hit("GSSimDropRays.raycast");
        let mut out = PackedFloat64Array::new();
        let seg = to - from;
        let length = seg.length();
        if length < 0.0001 {
            return out;
        }
        let unit = seg / length;
        let mut best = (f64::INFINITY, 0i64);
        for d in &self.drops {
            if !d.body.is_instance_valid() {
                continue;
            }
            let inv = inverse(&d.body.get_global_transform());
            let o = inv.xform(v3(from));
            let dir = inv.basis_xform(v3(unit));
            let hit = drop_ray::entry(
                [o.x, o.y, o.z],
                [dir.x, dir.y, dir.z],
                d.centre,
                d.half,
                f64::from(length),
            );
            if let Some(t) = hit.filter(|t| *t < best.0) {
                best = (t, d.id);
            }
        }
        if best.0.is_finite() {
            out.push(best.1 as f64);
            out.push(best.0);
        }
        out
    }
}
