//! Build or reuse the physical weapon a drop puts on the floor.
use super::{GSSimWeaponTicks, Obj, drops, pickup};
mod hooks;
use crate::drop_rays::GSSimDropRays;
use crate::gs_weapon::inventory;
use crate::stock::Stock;
use godot::classes::{
    BoxMesh, BoxShape3D, CollisionShape3D, MeshInstance3D, PhysicsMaterial, RandomNumberGenerator,
    RigidBody3D,
};
use godot::prelude::*;

type Body = Gd<RigidBody3D>;
const SIZE: Vector3 = Vector3::new(0.12, 0.14, 0.7);
static DROPS: Stock = Stock::new(
    "gs_weapon_drops.gd",
    &[
        "throw",
        "drop_dead",
        "spawn",
        "_make",
        "_build",
        "_configure",
        "_fit_scale",
        "_fit_of",
        "_bounds",
        "_shape",
        "_centre",
        "_half_extents",
        "_add_row",
        "_put_out",
    ],
);
static RULES: Stock = Stock::new("gs_weapon_drop_rules.gd", &["model_length_m"]);

fn custom(drops: &Obj, mask: u32) -> bool {
    !DROPS.extends(drops) || DROPS.own(drops) & mask != 0
}

fn bounds(root: &Gd<Node3D>) -> Aabb {
    let mut out = None;
    let mut stack = vec![root.clone().upcast::<Node>()];
    let inv = root
        .is_inside_tree()
        .then(|| root.get_global_transform().affine_inverse());
    while let Some(node) = stack.pop() {
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>() {
            let rel = inv.map_or_else(
                || mesh.get_transform(),
                |inv| inv * mesh.get_global_transform(),
            );
            let box_ = rel * mesh.get_aabb();
            out = Some(out.map_or(box_, |old: Aabb| old.merge(box_)));
        }
        stack.extend(node.get_children().iter_shared());
    }
    out.unwrap_or_default()
}

fn fit(drops: &mut Obj, weapon: &StringName, look: Option<&Gd<Node3D>>) -> (Vector3, Vector3) {
    if let Some(look) = look
        && custom(drops, 128)
    {
        let row = drops
            .call("_fit_of", vslice![*weapon, *look])
            .to::<VarArray>();
        return (row.at(0).to(), row.at(1).to());
    }
    let mut cache = drops.get("_fits").to::<VarDictionary>();
    if let Some(row) = cache.get(weapon) {
        let row = row.to::<VarArray>();
        return (row.at(0).to(), row.at(1).to());
    }
    let Some(look) = look else {
        return (SIZE, Vector3::ZERO);
    };
    let bounds = if custom(drops, 256) {
        drops.call("_bounds", vslice![*look]).to()
    } else {
        bounds(look)
    };
    let (size, centre) = if bounds.size.length() > 0.05 {
        let v = bounds.size;
        (
            Vector3::new(v.x.max(0.06), v.y.max(0.06), v.z.max(0.06)),
            bounds.position + v * 0.5,
        )
    } else {
        (SIZE, Vector3::ZERO)
    };
    cache.set(weapon, &varray![size, centre]);
    (size, centre)
}

fn scale(drops: &mut Obj, size: Vector3) -> f32 {
    if custom(drops, 64) {
        return drops.call("_fit_scale", vslice![size]).to::<f64>() as f32;
    }
    let mut rules = drops.get("rules").to::<Obj>();
    let length = if RULES.own(&rules) != 0 {
        rules.call("model_length_m", &[]).to::<f64>()
    } else {
        let cap = rules.get("model_length").to::<f64>();
        if cap < 0.0 {
            rules.get("pickup_radius").to()
        } else {
            cap
        }
    };
    let longest = size.x.max(size.y).max(size.z);
    if length <= 0.0 || longest <= length as f32 {
        1.0
    } else {
        length as f32 / longest
    }
}

fn configure(drops: &mut Obj, body: &mut Body) {
    if custom(drops, 32) {
        drops.call("_configure", vslice![*body]);
        return;
    }
    let rules = drops.get("rules").to::<Obj>();
    body.set("mass", &rules.get("mass"));
    let friction = rules.get("friction");
    let bounce = rules.get("bounce");
    let material = drops
        .get("_material")
        .try_to::<Gd<PhysicsMaterial>>()
        .ok()
        .filter(|mat| mat.get("friction") == friction && mat.get("bounce") == bounce)
        .unwrap_or_else(|| {
            let mut mat = PhysicsMaterial::new_gd();
            mat.set("friction", &friction);
            mat.set("bounce", &bounce);
            drops.set("_material", &mat.to_variant());
            mat
        });
    body.set("physics_material_override", &material.to_variant());
}

fn build(drops: &mut Obj, weapon: &StringName, at: Transform3D) -> (Body, Vector3) {
    if custom(drops, 16) {
        let built = drops.call("_build", vslice![*weapon, at]).to::<VarArray>();
        return (built.at(0).to(), built.at(1).to());
    }
    let draws = drops.get("draws").booleanize();
    let mut body = RigidBody3D::new_alloc();
    body.set_collision_layer(0);
    body.set_collision_mask(drops.get("collision_mask").to());
    body.set("linear_damp", &0.15f64.to_variant());
    body.set("angular_damp", &1.2f64.to_variant());
    body.set_meta("weapon", &weapon.to_variant());
    body.set_meta("draws", &draws.to_variant());
    configure(drops, &mut body);
    drops.clone().cast::<Node>().add_child(&body);
    body.set_global_transform(at);
    let factory = drops.get("look_of").to::<Callable>();
    let look = if factory.is_valid()
        && (draws
            || !drops
                .get("_fits")
                .to::<VarDictionary>()
                .contains_key(weapon))
    {
        factory.callv(&varray![weapon]).try_to::<Gd<Node3D>>().ok()
    } else {
        None
    };
    let has_look = look.is_some();
    if let Some(look) = &look {
        body.add_child(look)
    }
    let (size, centre) = fit(drops, weapon, look.as_ref());
    let factor = scale(drops, size);
    if let Some(mut look) = look {
        if draws {
            if factor != 1.0 {
                let old = look.get_scale();
                look.set_scale(old * factor)
            }
        } else {
            look.call(
                "propagate_call",
                vslice![StringName::from("set_mesh"), varray![&Variant::nil()]],
            );
            look.free();
        }
    }
    let size = size * factor;
    let centre = centre * factor;
    let shape = if custom(drops, 512) {
        drops
            .call("_shape", vslice![size, centre])
            .to::<Gd<CollisionShape3D>>()
    } else {
        let mut shape = CollisionShape3D::new_alloc();
        let mut cube = BoxShape3D::new_gd();
        cube.set_size(size);
        shape.set_shape(&cube);
        shape.set_position(centre);
        shape
    };
    body.add_child(&shape);
    if draws && !has_look {
        let mut visual = MeshInstance3D::new_alloc();
        let mut cube = BoxMesh::new_gd();
        cube.set_size(size);
        visual.set_mesh(&cube);
        body.add_child(&visual);
    }
    body.set_meta("half_extents", &(size * 0.5).to_variant());
    body.set_meta("shape_centre", &centre.to_variant());
    (body, size)
}

fn reused(drops: &mut Obj, weapon: &StringName, at: Transform3D) -> Option<(Body, Vector3)> {
    let mut parked = drops
        .get("_parked")
        .to::<VarDictionary>()
        .get(weapon)?
        .to::<VarArray>();
    let draws = drops.get("draws").booleanize();
    while let Some(row) = parked.pop() {
        let row = row.to::<VarArray>();
        let mut body = row.at(0).to::<Body>();
        let old = body
            .get_meta_ex("draws")
            .default(&false.to_variant())
            .done()
            .booleanize();
        if old != draws {
            body.free();
            continue;
        }
        configure(drops, &mut body);
        drops.clone().cast::<Node>().add_child(&body);
        body.set_global_transform(at);
        body.set_freeze_enabled(false);
        body.set_sleeping(false);
        return Some((body, row.at(1).to()));
    }
    None
}

/// Where the body's box is, from its first collision shape; kept on the body, whose box is fixed once built.
fn box_centre(body: &mut Body) -> Vector3 {
    if body.has_meta("shape_centre") {
        return body.get_meta("shape_centre").to();
    }
    let centre = body
        .get_children()
        .iter_shared()
        .find_map(|child| child.try_cast::<CollisionShape3D>().ok())
        .map_or(Vector3::ZERO, |shape| shape.get_position());
    body.set_meta("shape_centre", &centre.to_variant());
    centre
}

fn dimensions(drops: &mut Obj, body: &mut Body, size: Vector3) -> (Vector3, Vector3) {
    let half = if custom(drops, 2048) {
        drops.call("_half_extents", vslice![*body]).to()
    } else if body.has_meta("half_extents") {
        body.get_meta("half_extents").to()
    } else {
        let half = size * 0.5;
        body.set_meta("half_extents", &half.to_variant());
        half
    };
    let centre = if custom(drops, 1024) {
        drops.call("_centre", vslice![*body]).to()
    } else {
        box_centre(body)
    };
    (half, centre)
}

struct Item {
    id: i64,
    state: VarDictionary,
    at: Transform3D,
    velocity: Vector3,
    owner: i64,
    life: f64,
    delay: f64,
    team: i64,
}

fn make(drops: &mut Obj, item: Item) {
    let Item {
        id,
        state,
        at,
        velocity,
        owner,
        life,
        delay,
        team,
    } = item;
    if custom(drops, 8) {
        drops.call(
            "_make",
            vslice![id, state, at, velocity, owner, life, delay, team],
        );
        return;
    }
    let weapon = StringName::from(&state.at("id").stringify());
    let (mut body, size) = reused(drops, &weapon, at).unwrap_or_else(|| build(drops, &weapon, at));
    body.set_name(&format!("Drop{id}"));
    let rules = drops.get("rules").to::<Obj>();
    let ccd = rules.get("ccd_speed").to::<f64>();
    body.set(
        "continuous_cd",
        &(ccd <= 0.0 || f64::from(velocity.length()) >= ccd).to_variant(),
    );
    body.set_linear_velocity(velocity);
    let spin = if drops.get("is_authority").booleanize() {
        let mut rng = drops.get("rng").to::<Gd<RandomNumberGenerator>>();
        Vector3::new(
            rng.randf_range(-2.0, 2.0),
            rng.randf_range(-1.0, 1.0),
            rng.randf_range(-2.0, 2.0),
        )
    } else {
        Vector3::ZERO
    };
    body.set_angular_velocity(spin);
    drops::bump(drops, "_order");
    let clock = drops.get("_clock").to::<f64>();
    let mut row = VarDictionary::new();
    row.set("body", &body);
    row.set("state", &state);
    row.set("age", 0.0);
    row.set("life", life);
    row.set("delay", delay);
    row.set("still", 0.0);
    row.set("rest", false);
    row.set("size", size);
    row.set("owner", owner);
    row.set("order", &drops.get("_order"));
    row.set("team", team);
    row.set("touched", clock);
    row.set("origin", at.origin);
    row.set("last", at.origin);
    drops::entries(drops).set(id, &row);
    let (half, centre) = dimensions(drops, &mut body, size);
    if let Ok(mut rays) = drops.get("_rays").try_to::<Gd<GSSimDropRays>>() {
        rays.bind_mut().add(id, body.clone().upcast(), centre, half);
    }
    if let Some(mut rows) = drops::rows(drops) {
        if custom(drops, 4096) {
            drops.call("_add_row", vslice![rows, id]);
        } else {
            let times = PackedFloat64Array::from(&[0.0, life, delay, 0.0, 0.0, clock, 0.0, -1.0]);
            rows.bind_mut()
                .add(id, body, size, half, at.origin, at.origin, times);
        }
    }
    drops::bump(drops, "_revision");
    drops::bump(drops, "_contents_revision");
    let mut log = drops.get("_log_type").to::<Obj>();
    let channels = log.get("_channel_levels").to::<VarDictionary>();
    let level = channels
        .get("weapon.drop")
        .unwrap_or_else(|| log.get("_level"))
        .to::<i64>();
    if level <= 1 {
        let mut data = VarDictionary::new();
        data.set("id", id);
        data.set("weapon", &GString::from(&weapon));
        log.call("debug", vslice!["weapon.drop", "weapon dropped", data]);
    }
}

pub(crate) fn spawn(
    drops: &mut Obj,
    state: VarDictionary,
    origin: Vector3,
    velocity: Vector3,
    owner: i64,
    rules: &Obj,
    face: Vector3,
) -> i64 {
    if custom(drops, 4) {
        return drops
            .call(
                "spawn",
                vslice![state, origin, velocity, owner, *rules, face],
            )
            .to();
    }
    let id = drops.get("_next_id").to::<i64>();
    drops.set("_next_id", &(id + 1).to_variant());
    let mut facing = if face.length() > 0.001 {
        face.normalized()
    } else if velocity.length() > 0.1 {
        velocity.normalized()
    } else {
        Vector3::FORWARD
    };
    let flat = rules.get("lie_flat").booleanize();
    if flat {
        facing.y = 0.0;
        facing = if facing.length() > 0.05 {
            facing.normalized()
        } else {
            Vector3::FORWARD
        };
    }
    let up = if facing.dot(Vector3::UP).abs() > 0.999 {
        Vector3::FORWARD
    } else {
        Vector3::UP
    };
    let mut basis = Basis::looking_at_ex(facing).up(up).done();
    if flat {
        let mut rng = drops.get("rng").to::<Gd<RandomNumberGenerator>>();
        let angle = (90.0 + rng.randf_range(-25.0, 25.0)).to_radians();
        basis = basis.rotated(facing, angle);
    }
    let at = Transform3D { basis, origin };
    let team = pickup::team(drops, owner);
    make(
        drops,
        Item {
            id,
            state: state.clone(),
            at,
            velocity,
            owner,
            life: rules.get("lifetime").to(),
            delay: rules.get("pickup_delay").to(),
            team,
        },
    );
    drops.emit_signal("dropped", vslice![id, state, at, velocity, owner]);
    drops::cap(drops, rules.get("max_count").to(), id);
    drops::active(drops, id);
    id
}

pub(super) fn put_out(
    drops: &mut Obj,
    state: VarDictionary,
    lay: Vector3,
    at: Vector3,
    aim: Vector3,
    taker: i64,
    rules: &Obj,
) {
    if custom(drops, 8192) {
        drops.call("_put_out", vslice![state, lay, at, aim, taker, *rules]);
        return;
    }
    if !at.is_finite() {
        spawn(
            drops,
            state,
            lay,
            Vector3::UP * 1.5,
            taker,
            rules,
            Vector3::ZERO,
        );
        return;
    }
    let dir = if aim.length() > 0.001 {
        aim.normalized()
    } else {
        Vector3::ZERO
    };
    let velocity = drops.get("velocity_of").to::<Callable>();
    let moving = if velocity.is_valid() {
        velocity.callv(&varray![taker]).to::<Vector3>()
    } else {
        Vector3::ZERO
    };
    let pos = at - Vector3::UP * rules.get("swap_drop_below").to::<f64>() as f32;
    let toss = moving + dir * rules.get("swap_toss").to::<f64>() as f32;
    spawn(drops, state, pos, toss, taker, rules, dir);
}

pub(crate) fn throw(
    drops: &mut Obj,
    arsenal: Option<Obj>,
    origin: Vector3,
    aim: Vector3,
    owner: i64,
    source: &Variant,
    inherit: Vector3,
) -> i64 {
    if custom(drops, 1) {
        return drops
            .call(
                "throw",
                vslice![arsenal, origin, aim, owner, *source, inherit],
            )
            .to();
    }
    let Some(mut arsenal) = arsenal else { return 0 };
    let base = drops.get("rules").to::<Obj>();
    let rules = pickup::resolved(&base, source);
    if !drops.get("is_authority").booleanize()
        || !rules.get("enabled").booleanize()
        || !rules.get("key_enabled").booleanize()
    {
        return 0;
    }
    let state = inventory::drop_current(&mut arsenal, &drops.get("keep_slots").to());
    if state.is_empty() {
        return 0;
    }
    let dir = if aim.length() > 0.001 {
        aim.normalized()
    } else {
        Vector3::FORWARD
    };
    let speed = rules.get("throw_force").to::<f64>() as f32;
    let up = rules.get("throw_up").to::<f64>() as f32;
    let velocity = inherit + dir * speed + Vector3::UP * up;
    let id = spawn(
        drops,
        state,
        origin + dir * 0.5,
        velocity,
        owner,
        &rules,
        Vector3::ZERO,
    );
    if rules.get("swap").booleanize() {
        pickup::walk(
            drops,
            arsenal,
            origin,
            owner,
            pickup::resolved(&base, source),
        );
    }
    id
}

pub(crate) fn dead(
    drops: &mut Obj,
    mut arsenal: Obj,
    origin: Vector3,
    velocity: Vector3,
    owner: i64,
    source: &Variant,
) -> i64 {
    if custom(drops, 2) {
        return drops
            .call(
                "drop_dead",
                vslice![arsenal, origin, velocity, owner, *source],
            )
            .to();
    }
    let rules = pickup::resolved(&drops.get("rules").to(), source);
    if !drops.get("is_authority").booleanize()
        || !rules.get("enabled").booleanize()
        || !rules.get("on_death").booleanize()
    {
        return 0;
    }
    let state = inventory::drop_current(&mut arsenal, &drops.get("keep_slots").to());
    if state.is_empty() {
        return 0;
    }
    spawn(drops, state, origin, velocity, owner, &rules, Vector3::ZERO)
}

/// A drop the server told of: a class's own `_make` is asked first.
pub(super) fn mirrored(
    drops: &mut Obj,
    id: i64,
    state: VarDictionary,
    at: Transform3D,
    velocity: Vector3,
    life: f64,
    team: i64,
) {
    make(
        drops,
        Item {
            id,
            state,
            at,
            velocity,
            owner: 0,
            life,
            delay: 0.0,
            team,
        },
    );
}

#[godot_api(secondary)]
impl GSSimWeaponTicks {
    #[func]
    fn spawn_drop(
        mut drops: Obj,
        state: VarDictionary,
        origin: Vector3,
        velocity: Vector3,
        owner: i64,
        rules: Option<Obj>,
        face: Vector3,
    ) -> i64 {
        let _entered = crate::stock::entered(&drops, "spawn");
        let rules = rules.unwrap_or_else(|| drops.get("rules").to());
        spawn(&mut drops, state, origin, velocity, owner, &rules, face)
    }
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn make_drop(
        mut drops: Obj,
        id: i64,
        state: VarDictionary,
        at: Transform3D,
        velocity: Vector3,
        owner: i64,
        life: f64,
        delay: f64,
        team: i64,
    ) {
        let _entered = crate::stock::entered(&drops, "_make");
        make(
            &mut drops,
            Item {
                id,
                state,
                at,
                velocity,
                owner,
                life,
                delay,
                team,
            },
        )
    }
    #[func]
    fn throw_drop(
        mut drops: Obj,
        arsenal: Option<Obj>,
        origin: Vector3,
        aim: Vector3,
        owner: i64,
        source: Option<Obj>,
        inherit: Vector3,
    ) -> i64 {
        let _entered = crate::stock::entered(&drops, "throw");
        throw(
            &mut drops,
            arsenal,
            origin,
            aim,
            owner,
            &source.to_variant(),
            inherit,
        )
    }
    #[func]
    fn drop_dead(
        mut drops: Obj,
        arsenal: Obj,
        origin: Vector3,
        velocity: Vector3,
        owner: i64,
        source: Option<Obj>,
    ) -> i64 {
        let _entered = crate::stock::entered(&drops, "drop_dead");
        dead(
            &mut drops,
            arsenal,
            origin,
            velocity,
            owner,
            &source.to_variant(),
        )
    }
    #[func]
    fn put_out(
        mut drops: Obj,
        state: VarDictionary,
        lay: Vector3,
        at: Vector3,
        aim: Vector3,
        taker: i64,
        rules: Option<Obj>,
    ) {
        let _entered = crate::stock::entered(&drops, "_put_out");
        let rules = rules.unwrap_or_else(|| drops.get("rules").to());
        put_out(&mut drops, state, lay, at, aim, taker, &rules)
    }
    #[func]
    fn build_drop(mut drops: Obj, weapon: StringName, at: Transform3D) -> VarArray {
        let _entered = crate::stock::entered(&drops, "_build");
        let (body, size) = build(&mut drops, &weapon, at);
        varray![&body, size]
    }
}
