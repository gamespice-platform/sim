//! `GSSimNpcLimbs`: which of an NPC's limbs a shot's point is in (gs-npc's `GSNpcLimbs.limb_at`).
//!
//! The script gathers each intact limb's polyline (its bones are scene reads); the distances and the pick
//! are one call.

mod events;
pub(crate) mod gibs;
pub(crate) use events::{attach, bind_view};
use godot::builtin::{AnyArray, VarDictionary};
use godot::classes::{Node, Node3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_math::Vec3;

#[inline]
fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// From `p` to the segment `a`-`b`.
fn segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let length = ab.length_squared() as f64;
    if length <= 0.000001 {
        return p.distance_to(a) as f64;
    }
    let t = ((p - a).dot(ab) as f64 / length).clamp(0.0, 1.0);
    p.distance_to(a + ab.scale(t)) as f64
}

/// [method GSSimNpcLimbs::pick] on slices.
fn deepest(points: &[Vector3], counts: &[i32], radii: &[f64], point: Vector3) -> i64 {
    let p = v3(point);
    let mut from = 0usize;
    let mut best = -1i64;
    let mut best_gap = 0.0f64;
    for (i, (&count, &radius)) in counts.iter().zip(radii).enumerate() {
        let to = (from + count.max(0) as usize).min(points.len());
        let line = &points[from..to];
        from = to;
        let mut near = f64::INFINITY;
        for (j, &a) in line.iter().enumerate() {
            let b = line[(j + 1).min(line.len() - 1)];
            near = near.min(segment(p, v3(a), v3(b)));
        }
        let gap = near - radius;
        if gap <= 0.0 && (best < 0 || gap < best_gap - 0.05) {
            best = i as i64;
            best_gap = gap;
        }
    }
    best
}

static LIMBS: crate::stock::Stock = crate::stock::Stock::new("gs_npc_limbs.gd", &["points_of"]);

/// A number a config wrote as a float or an int.
/// The catalogue caches each kind during setup. The authoritative body
/// scales its own copy, while a client uses the same shares unscaled.
pub(crate) fn configured(class: &Gd<Object>, kind: &StringName) -> VarDictionary {
    class
        .get("_configured_by_kind")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|cache| cache.get(kind))
        .and_then(|row| row.try_to::<VarDictionary>().ok())
        .map(|defs| defs.duplicate_deep())
        .unwrap_or_default()
}

fn number(value: Option<Variant>, fallback: f64) -> f64 {
    value
        .and_then(|v| {
            v.try_to::<f64>()
                .ok()
                .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
        })
        .unwrap_or(fallback)
}

fn rest_points(path: &GString) -> VarDictionary {
    let Ok(script) = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/gs_npc/runtime/gs_npc_limbs.gd",
    ) else {
        return VarDictionary::new();
    };
    let mut cache = script.get("_rest_cache").to::<VarDictionary>();
    if let Some(found) = cache.get(path) {
        return found.to();
    }
    let mut out = VarDictionary::new();
    if path.is_empty() || !godot::classes::ResourceLoader::singleton().exists(path) {
        return out;
    }
    let Some(root) = godot::tools::try_load::<godot::classes::PackedScene>(path)
        .ok()
        .and_then(|scene| scene.instantiate())
    else {
        return out;
    };
    let mut nodes = vec![root.clone()];
    while let Some(node) = nodes.pop() {
        if let Ok(sk) = node.clone().try_cast::<Skeleton3D>() {
            let mut transform = Transform3D::IDENTITY;
            let mut current = Some(node);
            while let Some(part) = current {
                if let Ok(child) = part.clone().try_cast::<Node3D>() {
                    transform = child.get_transform() * transform;
                }
                current = part.get_parent();
            }
            for i in 0..sk.get_bone_count() {
                let name = sk.get_bone_name(i);
                out.set(&name, transform * sk.get_bone_global_rest(i).origin);
                let parent = sk.get_bone_parent(i);
                if parent >= 0 {
                    out.set(format!("@{name}"), &sk.get_bone_name(parent));
                }
            }
            break;
        }
        nodes.extend(
            node.get_children()
                .iter_shared()
                .collect::<Vec<_>>()
                .into_iter()
                .rev(),
        );
    }
    root.free();
    if !out.is_empty() {
        cache.set(path, &out);
    }
    out
}

fn polyline(limbs: &Gd<Node>, d: &VarDictionary) -> Vec<Vector3> {
    let bones = d.get("bones").and_then(|v| v.try_to::<AnyArray>().ok());
    let mut out = Vec::new();
    let Some(bones) = bones else {
        return out;
    };
    let one = bones.len() == 1;
    if let Some(live) = crate::names::alive::<Skeleton3D>(limbs, &StringName::from("skeleton")) {
        let xf = live.get_global_transform();
        for b in bones.iter_shared() {
            let i = live.find_bone(&b.stringify());
            if i < 0 {
                continue;
            }
            out.push(xf * live.get_bone_global_pose(i).origin);
            if out.len() == 1 && one && live.get_bone_parent(i) >= 0 {
                let parent = live.get_bone_parent(i);
                out.insert(0, xf * live.get_bone_global_pose(parent).origin);
            }
        }
    } else {
        let path = limbs.get("rest_model").stringify();
        let rest = rest_points(&path);
        let host = limbs
            .get_parent()
            .and_then(|p| p.try_cast::<Node3D>().ok())
            .filter(|p| p.is_inside_tree());
        let xf = host.map_or(Transform3D::IDENTITY, |h| h.get_global_transform());
        for b in bones.iter_shared() {
            let name = b.stringify();
            let bone = StringName::from(&name);
            let Some(Ok(at)) = rest.get(&bone.to_variant()).map(|v| v.try_to::<Vector3>()) else {
                continue;
            };
            out.push(xf * at);
            if out.len() == 1 && one {
                let key = GString::from(format!("@{name}").as_str());
                let parent = rest
                    .get(&key.to_variant())
                    .and_then(|p| rest.get(&p))
                    .and_then(|v| v.try_to::<Vector3>().ok());
                if let Some(parent) = parent {
                    out.insert(0, xf * parent);
                }
            }
        }
    }
    let n = out.len();
    if n >= 2 {
        let dir = out[n - 1] - out[n - 2];
        if dir.length() > 0.001 {
            let tip = number(d.get("tip"), 0.0) as f32;
            out.push(out[n - 1] + dir.normalized() * tip);
        }
    } else if n == 1 {
        out.push(out[0]);
    }
    out
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcLimbs {}

#[godot_api]
impl GSSimNpcLimbs {
    /// Limb `i` is the next `counts[i]` points with radius `radii[i]`. The index of the limb holding
    /// `point` most deeply, or -1; a later limb has to be 5 cm deeper, so listed order breaks a tie.
    #[func]
    fn pick(
        points: PackedVector3Array,
        counts: PackedInt32Array,
        radii: PackedFloat64Array,
        point: Vector3,
    ) -> i64 {
        crate::calls::hit("GSSimNpcLimbs.pick");
        deepest(
            points.as_slice(),
            counts.as_slice(),
            radii.as_slice(),
            point,
        )
    }

    /// `GSNpcLimbs.points_of`: the world polyline of the limb `d`.
    #[func]
    fn points_of(&self, limbs: Gd<Node>, d: VarDictionary) -> PackedVector3Array {
        crate::calls::hit("GSSimNpcLimbs.points_of");
        PackedVector3Array::from(polyline(&limbs, &d).as_slice())
    }

    #[func]
    fn rest_points(path: GString) -> VarDictionary {
        crate::calls::hit("GSSimNpcLimbs.rest_points");
        rest_points(&path)
    }

    #[func]
    fn hit_limb(
        mut limbs: Gd<Node>,
        key: StringName,
        point: Vector3,
        damage: f64,
        impulse: Vector3,
    ) -> StringName {
        crate::calls::hit("GSSimNpcLimbs.hit_limb");
        hit(&mut limbs, &key, point, damage, impulse)
    }

    /// `GSNpcLimbs.limb_at`: the nearest intact limb whose region holds `point`, or empty.
    #[func]
    pub(crate) fn limb_at(&self, mut limbs: Gd<Node>, point: Vector3) -> StringName {
        crate::calls::hit("GSSimNpcLimbs.limb_at");
        let defs = limbs
            .get("defs")
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        let gone = limbs
            .get("_gone")
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        let own = LIMBS.own(&limbs) != 0;
        let mut names = Vec::new();
        let mut points = Vec::new();
        let mut counts = Vec::new();
        let mut radii = Vec::new();
        for (key, value) in defs.iter_shared() {
            if gone.contains_key(&key) {
                continue;
            }
            let Ok(d) = value.try_to::<VarDictionary>() else {
                continue;
            };
            let line = if own {
                limbs
                    .call("points_of", std::slice::from_ref(&value))
                    .try_to::<PackedVector3Array>()
                    .unwrap_or_default()
                    .to_vec()
            } else {
                polyline(&limbs, &d)
            };
            names.push(StringName::from(&key.stringify()));
            counts.push(line.len() as i32);
            points.extend(line);
            radii.push(number(d.get("radius"), 0.3));
        }
        let best = deepest(&points, &counts, &radii, point);
        usize::try_from(best)
            .ok()
            .and_then(|i| names.get(i).cloned())
            .unwrap_or_default()
    }
}

pub(crate) fn gore() -> Option<Gd<godot::classes::Script>> {
    godot::tools::try_load::<godot::classes::Script>("res://addons/gs_npc/core/gs_npc_gore.gd").ok()
}

pub(crate) fn hit(
    limbs: &mut Gd<Node>,
    key: &StringName,
    point: Vector3,
    damage: f64,
    impulse: Vector3,
) -> StringName {
    if key.is_empty() || damage <= 0. || limbs.get("_gone").to::<VarDictionary>().contains_key(key)
    {
        return StringName::default();
    }
    let Some(def) = limbs
        .get("defs")
        .to::<VarDictionary>()
        .get(key)
        .and_then(|value| value.try_to::<VarDictionary>().ok())
    else {
        return StringName::default();
    };
    let level = gore().map_or(0, |gore| gore.get("level").to::<i64>());
    if level < 1 {
        return StringName::default();
    }
    let scale = number(def.get("damage_scale"), 1.) / if level >= 3 { 0.6 } else { 1. };
    let mut health = limbs.get("_health").to::<VarDictionary>();
    let left = number(health.get(key), 0.) - damage * scale;
    health.set(key, left);
    if left > 0. {
        return StringName::default();
    }
    events::sever(limbs, key, point, impulse, false);
    key.clone()
}
