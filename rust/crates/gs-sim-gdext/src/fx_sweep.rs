//! `GSSimFxSweep`: the walks GameSpice FX makes every frame, over its blood splatters (`GSFxDecals.advance`), its live
//! effects (`GSFxManager.advance`) and a weather's volumes (`GSFxWeather`). The sums are the script's, in its precision.

use godot::builtin::{AnyArray, VarDictionary};
use godot::classes::{BaseMaterial3D, Decal, MeshInstance3D, ShaderMaterial};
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

/// `GSFxDecals._set_alpha`: a decal's modulate, or the albedo of a quad's own material.
fn fade(node: Gd<Node3D>, alpha: f32) {
    let quad = match node.try_cast::<Decal>() {
        Ok(mut decal) => {
            let mut colour = decal.get_modulate();
            colour.a = alpha;
            decal.set_modulate(colour);
            return;
        }
        Err(node) => node.try_cast::<MeshInstance3D>(),
    };
    let material = quad.ok().and_then(|q| q.get_material_override());
    if let Some(mut m) = material.and_then(|m| m.try_cast::<BaseMaterial3D>().ok()) {
        let mut colour = m.get_albedo();
        colour.a = alpha;
        m.set_albedo(colour);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxSweep {
    #[init(val = ["node", "age", "expires", "vol_count", "vol_min", "vol_max"].map(StringName::from))]
    k: [StringName; 6],
    near: Vec<(f32, Aabb)>,
}

impl GSSimFxSweep {
    fn number(&self, entry: &VarDictionary, key: usize) -> f64 {
        entry
            .get(&self.k[key])
            .and_then(|v| v.try_to::<f64>().ok())
            .unwrap_or(0.0)
    }

    fn node(&self, entry: &VarDictionary) -> Option<Gd<Node>> {
        entry.get(&self.k[0])?.try_to().ok()
    }
}

#[godot_api]
impl GSSimFxSweep {
    /// Ages every splatter of `blood` ({node, age}) by `delta` and fades those past `hold`. The indices of those `fade_sec`
    /// past it, in order, for the script to retire.
    #[func]
    fn age(&self, blood: AnyArray, delta: f64, hold: f64, fade_sec: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimFxSweep.age");
        let mut done = PackedInt32Array::new();
        for (i, entry) in array(blood).iter_shared().enumerate() {
            let mut entry = element(&entry);
            let age = self.number(&entry, 1) + delta;
            entry.set(&self.k[1], age);
            let over = age - hold;
            if over >= fade_sec {
                done.push(i as i32);
            } else if over > 0.0 {
                let node = self.node(&entry).and_then(|n| n.try_cast::<Node3D>().ok());
                if let Some(node) = node {
                    fade(node, (1.0 - over / fade_sec.max(0.001)) as f32);
                }
            }
        }
        done
    }

    /// The indices, last first, of the effects of `live` ({node, expires}) whose time is up at `now` or whose node is gone.
    #[func]
    fn expired(&self, live: AnyArray, now: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimFxSweep.expired");
        let mut done: Vec<i32> = Vec::new();
        for (i, entry) in array(live).iter_shared().enumerate() {
            let entry = element(&entry);
            let until = entry
                .get(&self.k[2])
                .and_then(|v| v.try_to::<i64>().ok())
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
        material.set_shader_parameter(&self.k[3], &count.to_variant());
        material.set_shader_parameter(&self.k[4], &PackedVector3Array::from(lo).to_variant());
        material.set_shader_parameter(&self.k[5], &PackedVector3Array::from(hi).to_variant());
        count
    }
}
