//! One hitbox set on its own: read as the tracer reads it, and asked where a ray meets its boxes.

use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_weapon::bullet::{HitSet, set_ray};

use super::resolve::{Bodies, KEYS, Keys, v3, vector};
use crate::names::read;

impl Bodies {
    /// Adds the set `node`; its boxes are read once a ray comes near.
    pub(super) fn push(&mut self, k: &Keys, node: Gd<Node3D>) {
        let offset: Vector3 = read(&node, &k.bounds_offset);
        self.sets.push(HitSet {
            centre: v3(node.get_global_transform() * offset),
            radius: read(&node, &k.bounds_radius),
            pending: true,
            ..HitSet::default()
        });
        self.nodes.push(node);
        self.boxes.push(Vec::new());
    }
}

/// `GSHitboxSet.intersect_ray` of `zones`: the point and the normal of the box met first, `dir` normalized.
pub(crate) fn body_ray(
    zones: Gd<Node3D>,
    from: Vector3,
    dir: Vector3,
    max: f64,
) -> Option<(Vector3, Vector3)> {
    KEYS.with(|k| {
        let mut one = Bodies::default();
        one.push(k, zones);
        one.ready(k, v3(from), v3(dir), max);
        let (_, _, point, normal) = set_ray(&one.sets[0], v3(from), v3(dir), max)?;
        Some((vector(point), vector(normal)))
    })
}
