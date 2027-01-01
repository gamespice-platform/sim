//! `GSSimFxSweep`: the walks GameSpice FX makes every frame, over its live effects (`GSFxManager.advance`)
//! and a weather's volumes (`GSFxWeather`).

use godot::builtin::{AnyArray, VarDictionary};
use godot::classes::ShaderMaterial;
use godot::prelude::*;

use crate::any_dict::{array, element};

/// The box's far corner, as `AABB.end`.
fn end(b: Aabb) -> Vector3 {
    b.position + b.size
}

/// `AABB.has_point`: a face counts.
fn holds(b: Aabb, p: Vector3) -> bool {
    let (lo, hi) = (b.position, end(b));
    p.x >= lo.x && p.y >= lo.y && p.z >= lo.z && p.x <= hi.x && p.y <= hi.y && p.z <= hi.z
}

/// `AABB.intersects`: a shared face does not count.
fn meets(a: Aabb, b: Aabb) -> bool {
    let (a_hi, b_hi) = (end(a), end(b));
    a.position.x < b_hi.x
        && a_hi.x > b.position.x
        && a.position.y < b_hi.y
        && a_hi.y > b.position.y
        && a.position.z < b_hi.z
        && a_hi.z > b.position.z
}

/// `GSFxWeather._distance_to`.
fn distance(b: Aabb, p: Vector3) -> f32 {
    let (lo, hi) = (b.position, end(b));
    let near = Vector3::new(
        p.x.max(lo.x).min(hi.x),
        p.y.max(lo.y).min(hi.y),
        p.z.max(lo.z).min(hi.z),
    );
    let d = p - near;
    (d.x * d.x + d.y * d.y + d.z * d.z).sqrt()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxSweep {
    #[init(val = ["node", "expires", "vol_count", "vol_min", "vol_max"].map(StringName::from))]
    k: [StringName; 5],
    near: Vec<(f32, Aabb)>,
}

impl GSSimFxSweep {
    fn node(&self, entry: &VarDictionary) -> Option<Gd<Node>> {
        entry.get(&self.k[0])?.try_to().ok()
    }
}

#[godot_api]
impl GSSimFxSweep {
    /// The indices, last first, of the effects of `live` ({node, expires}) whose time is up at `now` or whose node is gone.
    #[func]
    fn expired(&self, live: AnyArray, now: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimFxSweep.expired");
        let mut done: Vec<i32> = Vec::new();
        for (i, entry) in array(live).iter_shared().enumerate() {
            let entry = element(&entry);
            let until = entry
                .get(&self.k[1])
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or(0);
            if now >= until || self.node(&entry).is_none() {
                done.push(i as i32);
            }
        }
        done.reverse();
        PackedInt32Array::from(done.as_slice())
    }

    /// Whether `point` is inside any of `volumes`.
    #[func]
    pub(crate) fn inside(&self, volumes: Array<Aabb>, point: Vector3) -> bool {
        crate::calls::hit("GSSimFxSweep.inside");
        volumes.iter_shared().any(|v| holds(v, point))
    }

    /// Tells a weather's `material` the volumes that reach into `region`, the `cap` nearest to `viewer` when more do.
    /// Returns how many.
    #[func]
    pub(crate) fn select(
        &mut self,
        volumes: Array<Aabb>,
        region: Aabb,
        viewer: Vector3,
        cap: i64,
        mut material: Gd<ShaderMaterial>,
    ) -> i64 {
        crate::calls::hit("GSSimFxSweep.select");
        let cap = cap.max(0) as usize;
        self.near.clear();
        for v in volumes.iter_shared().filter(|v| meets(*v, region)) {
            self.near.push((distance(v, viewer), v));
        }
        if self.near.len() > cap {
            self.near.sort_by(|a, b| a.0.total_cmp(&b.0));
            self.near.truncate(cap);
        }
        let mut lo = vec![Vector3::ZERO; cap];
        let mut hi = vec![Vector3::ZERO; cap];
        for (i, (_, v)) in self.near.iter().enumerate() {
            lo[i] = v.position;
            hi[i] = end(*v);
        }
        let count = self.near.len() as i64;
        material.set_shader_parameter(&self.k[2], &count.to_variant());
        material.set_shader_parameter(&self.k[3], &PackedVector3Array::from(lo).to_variant());
        material.set_shader_parameter(&self.k[4], &PackedVector3Array::from(hi).to_variant());
        count
    }
}
