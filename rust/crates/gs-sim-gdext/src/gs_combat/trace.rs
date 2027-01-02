//! `GSTrace`, `GSHitboxSet` and `GSHitbox` queries for script callers: each fills the `GSHitbox.Hit` it is handed.
//! Rust callers use [`super::resolve`] directly. Also `GSShot.scatter` and `GSSpread`, for a shot made by a script.

use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_weapon::bullet::{Found, WorldHit, WorldTrace, hits_bounds, set_ray, trace_ray};
use gs_sim_weapon::shot::{Shot, cone, fixed_cone, scatter};

use super::resolve::{
    Bodies, KEYS, Keys, Obj, Space, callable, clear_line, hitbox_of, list, notify_blast,
    notify_ray, v3, vec, vector, visible,
};
use crate::any_dict;
use crate::names::{held, names, read, write};

names!(Face {
    blocked,
    entity,
    entity_owner,
    fixed_pattern,
    hitbox,
    index,
    inside_start,
    pellet_count,
    spread,
});

thread_local! {
    static FACE: Face = Face::default();
}

/// The live sets of a script's list, their boxes not read yet.
fn bodies_of(k: &Keys, sets: AnyArray) -> Bodies {
    let mut out = Bodies::default();
    for item in any_dict::array(sets).iter_shared() {
        if let Some(node) = item.try_to::<Option<Gd<Node3D>>>().ok().flatten() {
            out.push(k, node);
        }
    }
    out
}

fn one(k: &Keys, set: Gd<Node3D>) -> Bodies {
    let mut out = Bodies::default();
    out.push(k, set);
    out
}

/// `GSHitboxSet.entity_owner()` or `GSHitbox.resolve_owner()`: the cached owner, else the script finds it by `ask`.
fn owner_of(k: &Keys, node: &Gd<Node3D>, ask: &StringName) -> Option<Obj> {
    held::<Object>(node, &k.owner).or_else(|| {
        node.clone()
            .call(ask, &[])
            .try_to::<Option<Obj>>()
            .ok()
            .flatten()
    })
}

/// Which of the sets the trace's `exclude` names, by the set or by its entity.
fn excluded(k: &Keys, trace: &Obj, bodies: &Bodies) -> Vec<bool> {
    let out: Vec<Obj> = list(trace, &k.exclude)
        .iter_shared()
        .filter_map(|v| v.try_to::<Option<Obj>>().ok().flatten())
        .collect();
    if out.is_empty() {
        return Vec::new();
    }
    let hidden = |id| out.iter().any(|o| o.instance_id() == id);
    bodies
        .nodes
        .iter()
        .map(|set| {
            hidden(set.instance_id())
                || FACE
                    .with(|f| owner_of(k, set, &f.entity_owner))
                    .is_some_and(|entity| hidden(entity.instance_id()))
        })
        .collect()
}

fn fill_world(k: &Keys, space: &Space, met: &WorldHit, inside_start: bool, hit: &mut Obj) {
    write(hit, &k.distance, met.distance);
    write(hit, &k.point, vector(met.point));
    write(hit, &k.normal, vector(met.normal));
    write(hit, &k.group, StringName::from("generic"));
    if let Some(body) = &space.met {
        hit.set(&k.collider, &body.collider);
        write(hit, &k.material, space.material(body));
    }
    FACE.with(|f| {
        write(hit, &f.blocked, true);
        write(hit, &f.inside_start, inside_start);
    });
}

fn fill_body(
    k: &Keys,
    node: &Gd<Node3D>,
    distance: f64,
    point: Vector3,
    normal: Vector3,
    hit: &mut Obj,
) {
    let group: StringName = read(node, &k.group);
    write(hit, &k.distance, distance);
    write(hit, &k.point, point);
    write(hit, &k.normal, normal);
    write(
        hit,
        &k.group,
        if group.is_empty() {
            StringName::from("generic")
        } else {
            group
        },
    );
    write(hit, &k.limb, read::<StringName>(node, &k.limb));
    let owner = owner_of(k, node, &k.resolve_owner);
    FACE.with(|f| {
        hit.set(&f.hitbox, &node.to_variant());
        hit.set(&f.entity, &owner.to_variant());
    });
}

fn warn_stranded(k: &Keys, space: &Space) {
    if space.stranded(k) {
        godot_warn!("combat.trace: no space state; trace ran outside a physics step");
    }
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimCombatTrace {}

#[godot_api]
impl GSSimCombatTrace {
    /// `GSTrace.ray`: the nearest of the world and the sets' boxes, in `hit`.
    #[func]
    fn ray(trace: Obj, from: Vector3, dir: Vector3, max: f64, sets: AnyArray, mut hit: Obj) {
        crate::calls::hit("GSSimCombatTrace.ray");
        KEYS.with(|k| {
            let mut space = Space::new(k, &trace);
            warn_stranded(k, &space);
            let mut bodies = bodies_of(k, sets);
            let skip = excluded(k, &trace, &bodies);
            let (start, line) = (v3(from), v3(dir));
            bodies.ready(k, start, line, max);
            let found = trace_ray(&mut space, &mut bodies.sets, &skip, start, line, max);
            match &found {
                Some(Found::World {
                    hit: met,
                    inside_start,
                }) => fill_world(k, &space, met, *inside_start, &mut hit),
                Some(Found::Body {
                    set,
                    index,
                    distance,
                    point,
                    normal,
                }) => fill_body(
                    k,
                    &bodies.boxes[*set][*index],
                    *distance,
                    vector(*point),
                    vector(*normal),
                    &mut hit,
                ),
                None => {}
            }
            if let Some(observer) = callable(&trace, &k.ray_observer) {
                notify_ray(
                    &observer,
                    from,
                    dir,
                    found.as_ref().map_or(max, Found::distance),
                );
            }
        });
    }

    /// The backend's own `_world_ray`; a subclass that calls `super` lands here, so its override is not asked again.
    #[func]
    fn world_ray(trace: Obj, from: Vector3, dir: Vector3, max: f64, mut hit: Obj) {
        crate::calls::hit("GSSimCombatTrace.world_ray");
        KEYS.with(|k| {
            let mut space = Space::plain(k, &trace);
            warn_stranded(k, &space);
            if let Some(met) = space.ray(v3(from), v3(dir), max) {
                fill_world(k, &space, &met, false, &mut hit);
            }
        });
    }

    #[func]
    fn line_of_sight(trace: Obj, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimCombatTrace.line_of_sight");
        clear_line(&trace, from, to)
    }

    /// `GSTrace.sphere_overlap`: the sets within `radius`, nearest first, appended to `out`.
    #[func]
    fn sphere_overlap(
        mut trace: Obj,
        centre: Vector3,
        radius: f64,
        sets: AnyArray,
        need_sight: bool,
        out: Variant,
    ) {
        crate::calls::hit("GSSimCombatTrace.sphere_overlap");
        KEYS.with(|k| {
            if let Some(observer) = callable(&trace, &k.sphere_observer) {
                notify_blast(&observer, centre, radius);
            }
            let mut bodies = bodies_of(k, sets);
            let skip = excluded(k, &trace, &bodies);
            let mut found: Vec<(f32, usize)> = Vec::new();
            for at in 0..bodies.sets.len() {
                if skip.get(at).copied().unwrap_or(false) || !near(&bodies, at, centre, radius) {
                    continue;
                }
                let Some(point) = bodies.nearest(k, at, centre, radius) else {
                    continue;
                };
                if need_sight && !visible(&mut trace, centre, point) {
                    continue;
                }
                found.push((centre.distance_to(point), at));
            }
            // Stable: sets at one distance keep the caller's order.
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, at) in found {
                out.call("append", &[bodies.nodes[at].to_variant()]);
            }
        });
    }

    /// `GSHitboxSet.intersect_ray`.
    #[func]
    fn set_ray(set: Gd<Node3D>, from: Vector3, dir: Vector3, max: f64, mut hit: Obj) {
        crate::calls::hit("GSSimCombatTrace.set_ray");
        KEYS.with(|k| {
            let mut bodies = one(k, set);
            bodies.ready(k, v3(from), v3(dir), max);
            if let Some((index, d, p, n)) = set_ray(&bodies.sets[0], v3(from), v3(dir), max) {
                fill_body(
                    k,
                    &bodies.boxes[0][index],
                    d,
                    vector(p),
                    vector(n),
                    &mut hit,
                );
            }
        });
    }

    /// `GSHitboxSet.may_be_hit`.
    #[func]
    fn set_may_be_hit(set: Gd<Node3D>, from: Vector3, dir: Vector3, max: f64) -> bool {
        crate::calls::hit("GSSimCombatTrace.set_may_be_hit");
        KEYS.with(|k| {
            let mut bodies = one(k, set);
            bodies.ready(k, v3(from), v3(dir), max);
            let set = &bodies.sets[0];
            !set.pending
                && set.enabled
                && !set.boxes.is_empty()
                && hits_bounds(set, v3(from), v3(dir), max)
        })
    }

    /// `GSHitboxSet.overlaps_sphere`; `contains_point` with no radius.
    #[func]
    pub(super) fn set_overlaps(set: Gd<Node3D>, centre: Vector3, radius: f64) -> bool {
        crate::calls::hit("GSSimCombatTrace.set_overlaps");
        KEYS.with(|k| {
            let mut bodies = one(k, set);
            near(&bodies, 0, centre, radius) && bodies.nearest(k, 0, centre, radius).is_some()
        })
    }

    /// `GSHitboxSet.closest_point`; a set that is off still answers.
    #[func]
    fn set_closest(set: Gd<Node3D>, point: Vector3) -> Vector3 {
        crate::calls::hit("GSSimCombatTrace.set_closest");
        KEYS.with(|k| {
            let mut bodies = one(k, set);
            bodies.fill(k, 0);
            bodies.sets[0].enabled = true;
            bodies
                .nearest(k, 0, point, f64::INFINITY)
                .unwrap_or_else(|| vector(bodies.sets[0].centre))
        })
    }

    /// `GSHitbox.intersect_ray`.
    #[func]
    fn box_ray(hitbox: Gd<Node3D>, from: Vector3, dir: Vector3, max: f64, mut hit: Obj) {
        crate::calls::hit("GSSimCombatTrace.box_ray");
        KEYS.with(|k| {
            if let Some((d, p, n)) = hitbox_of(k, &hitbox).intersect(v3(from), v3(dir), max) {
                fill_body(k, &hitbox, d, vector(p), vector(n), &mut hit);
            }
        });
    }

    #[func]
    fn box_overlaps(hitbox: Gd<Node3D>, centre: Vector3, radius: f64) -> bool {
        crate::calls::hit("GSSimCombatTrace.box_overlaps");
        KEYS.with(|k| hitbox_of(k, &hitbox).overlaps_sphere(v3(centre), radius))
    }

    #[func]
    fn box_closest(hitbox: Gd<Node3D>, point: Vector3) -> Vector3 {
        crate::calls::hit("GSSimCombatTrace.box_closest");
        KEYS.with(|k| vector(hitbox_of(k, &hitbox).closest_point(v3(point))))
    }

    /// `GSShot.scatter`: the shot's `pellets`, filled in place.
    #[func]
    fn scatter(shot: Obj) {
        crate::calls::hit("GSSimCombatTrace.scatter");
        KEYS.with(|k| {
            FACE.with(|f| {
                let Ok(mut into) = shot.get(&k.pellets).try_to::<Array<Vector3>>() else {
                    return;
                };
                let mut rays = Vec::new();
                scatter(
                    &Shot {
                        direction: vec(read(&shot, &k.direction)),
                        spread: read(&shot, &f.spread),
                        entity: read(&shot, &k.attacker),
                        tick: read(&shot, &k.tick),
                        index: read(&shot, &f.index),
                        pellet_count: read(&shot, &f.pellet_count),
                        fixed: read(&shot, &f.fixed_pattern),
                    },
                    &mut rays,
                );
                into.clear();
                for v in &rays {
                    into.push(Vector3::new(v.x, v.y, v.z));
                }
            });
        });
    }

    /// `GSSpread.cone`.
    #[func]
    fn cone(
        direction: Vector3,
        degrees: f64,
        entity: i64,
        tick: i64,
        shot: i64,
        pellet: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimCombatTrace.cone");
        let v = cone(vec(direction), degrees, entity, tick, shot, pellet);
        Vector3::new(v.x, v.y, v.z)
    }

    /// `GSSpread.fixed_cone`.
    #[func]
    fn fixed_cone(direction: Vector3, degrees: f64, pellet: i64, count: i64) -> Vector3 {
        crate::calls::hit("GSSimCombatTrace.fixed_cone");
        let v = fixed_cone(vec(direction), degrees, pellet, count);
        Vector3::new(v.x, v.y, v.z)
    }
}

/// Whether a sphere reaches the bounds of a set.
fn near(bodies: &Bodies, at: usize, centre: Vector3, radius: f64) -> bool {
    let set = &bodies.sets[at];
    f64::from(vector(set.centre).distance_to(centre)) <= set.radius + radius
}
