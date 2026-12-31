//! The single segment a simulated bullet flies, with the hit record the bridge publishes.
use super::*;
static RAY: Stock = Stock::new("gs_trace_physics.gd", &["ray", "_is_excluded"]);
static BOX: Stock = Stock::new(
    "gs_hitbox.gd",
    &["resolve_owner", "effective_group", "intersect_ray"],
);
static SET: Stock = Stock::new("gs_hitbox_set.gd", &["intersect_ray", "may_be_hit"]);

fn new_hit() -> Option<Obj> {
    let class = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/gs_combat/core/gs_hitbox.gd",
    )
    .ok()?;
    let mut hit = class
        .get_script_constant_map()
        .get("Hit")?
        .try_to::<Obj>()
        .ok()?;
    hit.call("new", &[]).try_to().ok()
}

fn stock(
    k: &Keys,
    manager: &Obj,
    trace: &Obj,
    from: Vector3,
    direction: Vector3,
    dist: f64,
    shooter: Option<Obj>,
    bodies: bool,
) -> Option<Obj> {
    let mut caster = if bodies {
        Caster::open(manager)?
    } else {
        Caster {
            space: Space::new(k, trace),
            bodies: Bodies::default(),
            observer: callable(trace, &k.ray_observer),
        }
    };
    let hidden = shooter.as_ref().map(|set| set.instance_id());
    let skip: Vec<_> = caster
        .bodies
        .nodes
        .iter()
        .map(|node| Some(node.instance_id()) == hidden)
        .collect();
    caster.bodies.ready(k, v3(from), v3(direction), dist);
    if !RAY.extends(trace)
        || RAY.own(trace) != 0
        || caster.bodies.nodes.iter().enumerate().any(|(i, node)| {
            !skip[i]
                && caster.bodies.sets[i].enabled
                && (SET.own(node) != 0
                    || caster.bodies.boxes[i]
                        .iter()
                        .any(|box_| BOX.own(box_) & 4 != 0))
        })
    {
        let mut args = vslice![from, direction, dist].to_vec();
        if bodies {
            args.push(crate::gs_combat::hitbox_sets(&mut manager.clone()))
        }
        let hit = trace.clone().call("ray", &args).try_to::<Obj>().ok()?;
        return (hit.get("distance").to::<f64>() >= 0.0).then_some(hit);
    }
    let found = trace_ray(
        &mut caster.space,
        &mut caster.bodies.sets,
        &skip,
        v3(from),
        v3(direction),
        dist,
    );
    if let Some(observer) = &caster.observer {
        let reach = found.as_ref().map_or(dist, Found::distance);
        observer.call(&vslice![from, direction, reach]);
    }
    let found = found?;
    let mut out = new_hit()?;
    match found {
        Found::Body {
            set,
            index,
            distance,
            point,
            normal,
            ..
        } => {
            let mut hitbox = caster.bodies.boxes[set][index].clone();
            let owner = held::<Object>(&hitbox, &k.owner)
                .filter(|_| BOX.own(&hitbox) & 1 == 0)
                .or_else(|| hitbox.call("resolve_owner", &[]).try_to().ok());
            let group = if BOX.own(&hitbox) & 2 != 0 {
                hitbox.call("effective_group", &[]).to::<StringName>()
            } else {
                let name = hitbox.get("group").to::<StringName>();
                if name.is_empty() {
                    StringName::from("generic")
                } else {
                    name
                }
            };
            write(&mut out, &k.distance, distance);
            write(&mut out, &k.point, vector(point));
            write(&mut out, &k.normal, vector(normal));
            write(&mut out, &k.group, group);
            out.set("limb", &hitbox.get("limb"));
            out.set("entity", &owner.to_variant());
            out.set("hitbox", &hitbox.to_variant());
        }
        Found::World { hit, inside_start } => {
            write(&mut out, &k.distance, hit.distance);
            write(&mut out, &k.point, vector(hit.point));
            write(&mut out, &k.normal, vector(hit.normal));
            out.set("blocked", &true.to_variant());
            out.set("inside_start", &inside_start.to_variant());
            if let Some(met) = caster.space.met.as_ref() {
                out.set("collider", &met.collider);
                write(&mut out, &k.material, caster.space.material(met));
            }
        }
    }
    Some(out)
}

pub(crate) fn knife(
    manager: &mut Obj,
    from: Vector3,
    direction: Vector3,
    dist: f64,
    owner: i64,
    bodies: bool,
) -> Option<Obj> {
    let mut trace = manager.get("trace").try_to::<Obj>().ok()?;
    let shooter = crate::gs_combat::hitboxes_of(manager, owner)
        .try_to::<Obj>()
        .ok();
    let mut excluded = VarArray::new();
    if let Some(shooter) = &shooter {
        excluded.push(&shooter.to_variant())
    }
    trace.set("exclude", &excluded.to_variant());
    let hit = KEYS.with(|k| stock(k, manager, &trace, from, direction, dist, shooter, bodies));
    excluded.clear();
    hit
}

pub(crate) fn health_hit(health: &mut Obj, damage: &mut Obj, victim: i64) {
    if !HEALTHS.extends(health) || HEALTHS.own(health) != 0 {
        health.call("apply", &vslice![damage]);
    } else {
        KEYS.with(|k| hurt(k, health, damage, victim));
    }
}

/// A drop's visibility test uses the shot trace's sight mask, including the FC
/// aquarium's separate sight rule. A game-specific trace can replace the query.
pub(crate) fn visible(see: &Callable, from: Vector3, to: Vector3) -> bool {
    if !see.is_valid() {
        return true;
    }
    if see.method_name() != Some("line_of_sight".into()) || see.get_bound_arguments_count() != 0 {
        return see.call(&vslice![from, to]).booleanize();
    }
    let Some(trace) = see.object() else {
        return true;
    };
    let offset = to - from;
    let dist = offset.length();
    if dist <= 0.0001 {
        return true;
    }
    let dir = offset / dist;
    static FLAT: Stock = Stock::new(
        "gs_trace_flat.gd",
        &["line_of_sight", "_world_ray", "prepare", "repack"],
    );
    static PHYSICS: Stock = Stock::new("gs_trace_physics.gd", &["line_of_sight", "_world_ray"]);
    static GLASS: Stock = Stock::new("fc_glass_trace.gd", &["line_of_sight", "_world_ray"]);
    if FLAT.extends(&trace) && FLAT.own(&trace) == 0
        || PHYSICS.extends(&trace) && PHYSICS.own(&trace) == 0
        || GLASS.extends(&trace) && GLASS.own(&trace) == 0
    {
        return cast_world(&trace, from, dir, f64::from(dist), true).is_none();
    }
    see.call(&vslice![from, to]).booleanize()
}

/// A world-only ray, as used when placing a dropped flag ahead of the carrier.
pub(crate) fn world_hit(trace: &Obj, from: Vector3, dir: Vector3, limit: f64) -> Option<Vector3> {
    cast_world(trace, from, dir, limit, false)
}

fn cast_world(
    trace: &Obj,
    from: Vector3,
    dir: Vector3,
    limit: f64,
    sight: bool,
) -> Option<Vector3> {
    #[cfg(feature = "trace")]
    {
        static FLAT: Stock = Stock::new("gs_trace_flat.gd", &["_world_ray", "prepare", "repack"]);
        if FLAT.extends(trace) && FLAT.own(trace) == 0 {
            use gs_sim_trace::Found;
            let xyz = |v: Vector3| [v.x, v.y, v.z];
            let floor = trace.get("floor_y").to::<f64>();
            let bvh = crate::flat_trace::prepare(&mut trace.clone());
            if let Some(bvh) = bvh {
                return match bvh.bind().world_ray(floor, xyz(from), xyz(dir), limit) {
                    Found::Floor(t) | Found::Box(_, t) => Some(from + dir * t as f32),
                    Found::Miss => None,
                };
            }
            let reach = (floor - f64::from(from.y)) / f64::from(dir.y);
            return (dir.y < -0.000001 && (0.0..=limit).contains(&reach))
                .then(|| from + dir * reach as f32);
        }
    }
    static PHYSICS: Stock = Stock::new("gs_trace_physics.gd", &["_world_ray"]);
    static GLASS: Stock = Stock::new("fc_glass_trace.gd", &["_world_ray"]);
    let glass = GLASS.extends(trace) && GLASS.own(trace) == 0;
    if glass || PHYSICS.extends(trace) && PHYSICS.own(trace) == 0 {
        let mut space = trace
            .get("_world")
            .try_to::<World3D>()
            .ok()?
            .get_direct_space_state()?;
        let mut mask = trace.get("collision_mask").to::<i64>();
        if glass && let Ok(rule) = trace.get("glass").try_to::<Obj>() {
            let layer = rule.get("glass_mask").to::<i64>();
            if sight {
                mask &= !layer;
            } else if rule.get("block_shots").booleanize()
                && f64::from(from.distance_to(rule.get("centre").to::<Vector3>()))
                    < rule.get("radius").to::<f64>()
            {
                mask |= layer;
            } else {
                mask &= !(layer & !rule.get("world_mask").to::<i64>());
            }
        }
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_from(from);
        ray.set_to(from + dir * limit as f32);
        ray.set_collision_mask(mask as u32);
        ray.set_exclude(&trace.get("exclude_rids").to::<Array<Rid>>());
        return space.intersect_ray(&ray).get("position")?.try_to().ok();
    }
    let hit = trace
        .clone()
        .call("_world_ray", &vslice![from, dir, limit])
        .try_to::<Obj>()
        .ok()?;
    (hit.get("distance").to::<f64>() >= 0.0).then(|| hit.get("point").to::<Vector3>())
}

pub(crate) fn blocked(manager: &Obj, from: Vector3, direction: Vector3, dist: f64) -> bool {
    let Ok(trace) = manager.get("trace").try_to::<Obj>() else {
        return false;
    };
    KEYS.with(|k| stock(k, manager, &trace, from, direction, dist, None, false).is_some())
}

pub(crate) fn cast(bridge: &mut Obj, from: Vector3, to: Vector3, owner: i64) -> VarDictionary {
    let mut result = VarDictionary::new();
    let offset = to - from;
    let dist = offset.length();
    if dist <= 0.0 {
        return result;
    }
    let Some(mut manager) = bridge.get("combat").try_to::<Obj>().ok() else {
        return result;
    };
    let Some(mut trace) = manager.get("trace").try_to::<Obj>().ok() else {
        return result;
    };
    let shooter = crate::gs_combat::hitboxes_of(&mut manager, owner)
        .try_to::<Obj>()
        .ok();
    let exclude = bridge.get("_exclude");
    exclude.call("clear", &[]);
    if let Some(shooter) = &shooter {
        exclude.call("append", &vslice![shooter]);
    }
    trace.set("exclude", &exclude);
    let hit = KEYS.with(|k| {
        stock(
            k,
            &manager,
            &trace,
            from,
            offset / dist,
            f64::from(dist),
            shooter,
            true,
        )
    });
    if let Some(hit) = hit {
        result.set("position", hit.get("point"));
        result.set("trace", hit);
    }
    result
}
