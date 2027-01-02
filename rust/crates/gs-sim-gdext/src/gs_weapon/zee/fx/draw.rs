//! The visible pieces of one Zee shot. The live rows and marks follow the native effect store in lockstep.
use super::{Obj, audio, retire, stock};
use crate::shot_effects::GSSimShotEffects;
use godot::classes::{MeshInstance3D, OmniLight3D, Script, Time};
use godot::global::{randf, randf_range};
use godot::prelude::*;

type Fx = Gd<Node3D>;
type Mesh = Gd<MeshInstance3D>;
fn native(fx: &mut Fx) -> Gd<GSSimShotEffects> {
    fx.get("_native_fx").try_to().unwrap_or_else(|_| {
        let native = GSSimShotEffects::new_gd();
        fx.set("_native_fx", &native.to_variant());
        native
    })
}

fn retire_oldest(fx: &mut Fx, rows: &mut Array<VarDictionary>) {
    if let Some(row) = rows.pop_front()
        && let Ok(mut pool) = fx.get("_pool").try_to::<Obj>()
    {
        retire(
            &mut pool,
            row,
            &fx.get("pool_effects"),
            &fx.get("pool_max_idle"),
        );
    }
}

fn asset(fx: &mut Fx, method: &str) -> Variant {
    let property = match method {
        "_shell_mesh_unit" => "_shell_mesh",
        "_brass_mat" => "_brass_material",
        "_hull_mat" => "_hull_material",
        "_streak_mesh" => "_streak",
        "_quad_mesh" => "_quad",
        "_tracer_mat" => "_tracer_material",
        "_beam_mat" => "_beam_material",
        "_flash_mat" => "_flash_material",
        "_petal_mat" => "_petal_material",
        "_hit_mat" => "_hit_material",
        "_mist_mat" => "_mist_material",
        "_spark_mat" => "_spark_material",
        "_puff_mat" => "_puff_material",
        "_mark_mat" => "_mark_material",
        _ => return fx.call(method, &[]),
    };
    super::assets::get(property)
}

pub(super) fn mesh(fx: &mut Fx, shape: &str, material: &str) -> Option<Mesh> {
    let mesh = asset(fx, shape);
    let material = asset(fx, material);
    if !stock(fx, 64) {
        return fx.call("_mesh", &[mesh, material]).try_to().ok();
    }
    let pool = fx.get("_pool").try_to::<Obj>().ok()?;
    let mut nodes = pool.get("_meshes").try_to::<Array<Mesh>>().ok()?;
    let mut node = if let Some(mut existing) = nodes.pop() {
        existing.set_transform(Transform3D::IDENTITY);
        existing.set_transparency(0.0);
        existing.set_visible(true);
        existing
    } else {
        let mut node = MeshInstance3D::new_alloc();
        node.set("cast_shadow", &0i64.to_variant());
        node.set_as_top_level(true);
        fx.add_child(&node);
        node
    };
    node.set("mesh", &mesh);
    node.set("material_override", &material);
    Some(node)
}

pub(super) fn add(fx: &mut Fx, node: Fx, mut row: VarDictionary, kind: i64) {
    if !stock(fx, 8192) {
        fx.call("_add", vslice![node, row]);
        return;
    }
    let mut native = native(fx);
    let mut live = fx.get("_live").to::<Array<VarDictionary>>();
    if live.len() >= 48 {
        native.bind_mut().pop_front();
        retire_oldest(fx, &mut live);
    }
    row.set("node", &node);
    let read = |key: &str| row.get(key).unwrap_or_default();
    let size = read("size").try_to_relaxed::<f64>().unwrap_or_default();
    let (a, b, p, q) = match kind {
        8 => (
            row.at("from").to(),
            row.at("to").to(),
            row.at("length").to(),
            row.at("width").to(),
        ),
        7 => (row.at("origin").to(), row.at("drift").to(), 0.0, 0.0),
        _ => (
            Vector3::ZERO,
            Vector3::ZERO,
            read("energy").try_to_relaxed::<f64>().unwrap_or_default(),
            0.0,
        ),
    };
    let light = read("light").try_to::<Gd<OmniLight3D>>().ok();
    live.push(&row);
    native
        .bind_mut()
        .push(node, kind, row.at("life").to(), size, a, b, p, q, light);
}

fn axis(z: Vector3) -> (Vector3, Vector3) {
    let up = if z.y.abs() < 0.98 {
        Vector3::UP
    } else {
        Vector3::RIGHT
    };
    let x = up.cross(z).normalized_or_zero();
    (x, z.cross(x).normalized_or_zero())
}

fn place(node: &mut Mesh, centre: Vector3, along: Vector3, span: f32, width: f32) {
    let z = along.normalized_or_zero();
    if !z.is_finite() || z.is_zero_approx() {
        return;
    }
    let (x, y) = axis(z);
    node.set_global_transform(Transform3D::new(
        Basis::from_cols(x * width, y * width, z * span.max(0.001)),
        centre,
    ));
}

pub(super) fn streak(fx: &mut Fx, from: Vector3, to: Vector3, beam: bool, rail: bool) {
    let (method, mask) = if rail {
        ("_rail_beam", 512)
    } else if beam {
        ("_beam", 256)
    } else {
        ("_tracer", 128)
    };
    if !stock(fx, mask) {
        fx.call(method, vslice![from, to]);
        return;
    }
    stock_streak(fx, from, to, beam, rail)
}

pub(super) fn stock_streak(fx: &mut Fx, from: Vector3, to: Vector3, beam: bool, rail: bool) {
    let total = from.distance_to(to);
    if total < 0.05 {
        return;
    }
    if !beam && !rail {
        let Some(mut node) = mesh(fx, "_streak_mesh", "_tracer_mat") else {
            return;
        };
        let life = f64::from(total / 420.0).clamp(0.045, 0.11);
        let length = f64::from(total * 0.3).clamp(0.6, 5.0);
        add(
            fx,
            node.clone().upcast(),
            vdict! {"kind"=>&StringName::from("tracer"),"life"=>life,"from"=>from,"to"=>to,"length"=>length,"width"=>0.004},
            8,
        );
        place(&mut node, from, to - from, 0.001, 0.001);
        return;
    }
    for (material, width, life) in [
        (
            "_beam_mat",
            if rail { 0.16 } else { 0.03 },
            if rail { 0.4 } else { 0.07 },
        ),
        ("_tracer_mat", 0.04, 0.26),
    ] {
        let Some(mut node) = mesh(fx, "_streak_mesh", material) else {
            return;
        };
        place(&mut node, (from + to) * 0.5, to - from, total, width);
        add(
            fx,
            node.upcast(),
            vdict! {"kind"=>&StringName::from("beam"),"life"=>life},
            1,
        );
        if !rail {
            return;
        }
    }
    if let Some(mut ring) = mesh(fx, "_quad_mesh", "_flash_mat") {
        ring.set_global_position(from);
        ring.set_scale(Vector3::ONE * 0.9);
        add(
            fx,
            ring.upcast(),
            vdict! {"kind"=>&StringName::from("flash"),"life"=>0.18,"size"=>0.9},
            9,
        );
    }
}

pub(super) fn mark(fx: &mut Fx, at: Vector3, facing: Vector3) {
    if !stock(fx, 4096) {
        fx.call("_mark", vslice![at, facing]);
        return;
    }
    stock_mark(fx, at, facing)
}

pub(super) fn stock_mark(fx: &mut Fx, at: Vector3, facing: Vector3) {
    let mut native = native(fx);
    let mut marks = fx.get("_marks").to::<Array<VarDictionary>>();
    if marks.len() >= 32 {
        native.bind_mut().pop_mark();
        retire_oldest(fx, &mut marks);
    }
    let Some(mut node) = mesh(fx, "_quad_mesh", "_mark_mat") else {
        return;
    };
    let (x, y) = axis(facing);
    let scale = fx
        .get_viewport()
        .and_then(|v| v.get_camera_3d())
        .map_or(1.0, |camera| {
            (camera.get_global_position().distance_to(at) / 6.0).clamp(1.0, 4.0)
        });
    let size = randf_range(0.09, 0.11) as f32 * scale;
    let spin = Basis::from_axis_angle(facing, randf() as f32 * std::f32::consts::TAU);
    node.set_global_transform(Transform3D::new(
        spin * Basis::from_cols(x * size, y * size, facing),
        at + facing * 0.004,
    ));
    marks.push(&vdict! {"node"=>&node});
    native.bind_mut().push_mark(node.upcast());
}

fn visible(fx: &Fx, at: Vector3) -> bool {
    fx.get("visuals").booleanize() && fx.is_inside_tree() && at.is_finite()
}

pub(super) fn hit(fx: &mut Fx, at: Vector3, normal: Vector3, collider: Option<Obj>) {
    if !stock(fx, 1024) {
        fx.call("play_impact", vslice![at, normal, collider]);
        return;
    }
    impact(fx, at, normal, collider)
}

pub(super) fn impact(fx: &mut Fx, at: Vector3, normal: Vector3, collider: Option<Obj>) {
    if !visible(fx, at) {
        return;
    }
    let body = collider
        .as_ref()
        .and_then(|collider| collider.clone().try_cast::<Node>().ok())
        .is_some_and(|node| {
            !node.is_in_group("zee_not_body")
                && (node.is_class("CharacterBody3D")
                    || node.is_class("PhysicalBone3D")
                    || node.is_in_group("zee_body"))
        });
    let marks = collider.is_some_and(|node| {
        !node.is_class("RigidBody3D")
            && !node.is_class("CharacterBody3D")
            && !node.is_class("AnimatableBody3D")
            && !node.is_class("PhysicalBone3D")
            && (node.is_class("StaticBody3D")
                || node.is_class("CSGShape3D")
                || node.is_class("GridMap"))
    });
    burst(fx, at, normal, body, marks)
}

pub(super) fn body_hit(fx: &mut Fx, at: Vector3, direction: Vector3) {
    if !visible(fx, at) {
        return;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    if now - fx.get("_last_body_msec").to::<i64>() < 200
        && fx.get("_last_body_at").to::<Vector3>().distance_to(at) < 0.5
    {
        return;
    }
    burst(fx, at, -direction, true, false)
}

pub(super) fn burst(fx: &mut Fx, at: Vector3, normal: Vector3, body: bool, marks: bool) {
    if !stock(fx, 2048) {
        fx.call(
            "_impact",
            vslice![
                at,
                normal,
                StringName::from(if body { "body" } else { "world" }),
                marks
            ],
        );
        return;
    }
    stock_burst(fx, at, normal, body, marks)
}

pub(super) fn stock_burst(fx: &mut Fx, at: Vector3, normal: Vector3, body: bool, marks: bool) {
    if fx.get("_live").to::<Array<VarDictionary>>().len() > 46 {
        return;
    }
    let facing = if normal.is_finite() && !normal.is_zero_approx() {
        normal.normalized_or_zero()
    } else {
        Vector3::UP
    };
    if body {
        fx.set("_last_body_at", &at.to_variant());
        fx.set(
            "_last_body_msec",
            &(Time::singleton().get_ticks_msec() as i64).to_variant(),
        );
    }
    let pieces = if body {
        [
            ("_hit_mat", "hit", 6, 0.06, 0.30, 0.40, 0.16),
            ("_mist_mat", "mist", 7, 0.1, 0.32, 0.42, 0.45),
        ]
    } else {
        [
            ("_spark_mat", "spark", 4, 0.02, 0.24, 0.32, 0.09),
            ("_puff_mat", "puff", 5, 0.07, 0.3, 0.4, 0.45),
        ]
    };
    for (material, name, kind, offset, min, max, life) in pieces {
        let Some(mut node) = mesh(fx, "_quad_mesh", material) else {
            return;
        };
        let origin = at + facing * offset;
        let size = randf_range(min, max);
        node.set_global_position(origin);
        node.set_scale(Vector3::ONE * size as f32);
        let mut row = vdict! {"kind"=>&StringName::from(name),"life"=>life,"size"=>size};
        if kind == 7 {
            row.set("origin", origin);
            row.set("drift", facing * 0.4);
        }
        add(fx, node.upcast(), row, kind);
    }
    if !body && marks {
        mark(fx, at, facing)
    }
    audio::impact(fx, at, if body { -10.0 } else { -8.0 });
}

pub(super) fn light(
    fx: &mut Fx,
    at: Transform3D,
    size: f64,
    profile: &VarDictionary,
) -> Option<Gd<OmniLight3D>> {
    if !stock(fx, 32768) {
        return fx
            .call("_flash_light", vslice![at, size, *profile])
            .try_to()
            .ok();
    }
    let scale = fx.get("flash_light_scale").to::<f64>();
    let live = fx.get("_live").to::<Array<VarDictionary>>();
    if scale <= 0.0
        || live
            .iter_shared()
            .filter(|row| row.contains_key("has_light"))
            .count() as i64
            >= fx.get("max_flash_lights").to::<i64>()
    {
        return None;
    }
    let pool = fx.get("_pool").try_to::<Obj>().ok()?;
    let mut idle = pool
        .get("_lights")
        .try_to::<Array<Gd<OmniLight3D>>>()
        .ok()?;
    let mut light = if let Some(mut idle) = idle.pop() {
        idle.set_visible(true);
        idle
    } else {
        let mut node = OmniLight3D::new_alloc();
        fx.add_child(&node);
        node.set_as_top_level(true);
        node
    };
    light.set(
        "light_color",
        &Color::from_rgb(1.0, 0.72, 0.38).to_variant(),
    );
    light.set("omni_range", &(4.5 * size).to_variant());
    let energy = 2.2 * size * profile.at("light").to::<f64>()
        / profile.at("size").to::<f64>().max(0.01)
        * scale;
    light.set("light_energy", &energy.to_variant());
    light.set("shadow_enabled", &false.to_variant());
    light.set_global_position(at.origin + at.basis.col_c().normalized_or_zero() * 0.05);
    Some(light)
}

fn lamp(row: &mut VarDictionary, light: &Gd<OmniLight3D>) {
    row.set("light", light);
    row.set("energy", &light.get("light_energy"));
    row.set("has_light", true);
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn pack(
    fx: &mut Fx,
    at: Transform3D,
    size: f64,
    scaled: f64,
    class: &StringName,
    id: &StringName,
    first: bool,
    profile: &VarDictionary,
) -> bool {
    if !stock(fx, 16384) {
        return fx
            .call("_pack_flash", vslice![at, size, *class, *id, first])
            .booleanize();
    }
    if !godot::classes::ResourceLoader::singleton()
        .exists("res://addons/gs_fx/runtime/gs_muzzle_flash.gd")
    {
        return false;
    }
    let def = fx
        .get("catalogue")
        .try_to::<Obj>()
        .ok()
        .and_then(|mut catalogue| crate::gs_weapon::inventory::catalogue_def(&mut catalogue, id));
    let name = def
        .as_ref()
        .and_then(|def| def.get("params").to::<VarDictionary>().get("muzzle_flash"))
        .map_or_else(GString::new, |v| v.stringify());
    let category = match class.to_string().as_str() {
        "light" => "pistol",
        "magnum" => "magnum",
        "smg" => "smg",
        "heavy" => "dmr",
        "sniper" => "sniper",
        "shotgun" | "launcher" => "shotgun",
        "minigun" => "lmg",
        _ => "rifle",
    };
    let key = GString::from(format!("{category}/{name}/{first}").as_str());
    let mut flashes = fx.get("_pack_flashes").to::<VarDictionary>();
    // A freed flash no longer converts to a node; a stored null (no such flash in the pack) stays as it is.
    if flashes.get(&key).is_none_or(|kept| {
        !kept.is_nil()
            && !kept
                .try_to::<Fx>()
                .is_ok_and(|node| node.is_instance_valid())
    }) {
        let made = crate::gs_weapon::muzzle::attach(
            fx,
            category,
            &name.to_string(),
            first,
            *class == "suppressed",
        )
        .to_variant();
        if let Ok(mut node) = made.try_to::<Fx>() {
            node.set_as_top_level(true)
        }
        flashes.set(&key, &made);
    }
    let Ok(mut flash) = flashes.at(&key).try_to::<Fx>() else {
        return true;
    };
    flash.set_global_transform(at);
    let scale = if first {
        fx.get("first_person_flash_scale").to::<f64>()
    } else {
        1.0
    };
    flash.set_scale(Vector3::ONE * scale as f32);
    crate::gs_fx::muzzle::flash::fire(&mut flash);
    if !stock(fx, 65536) {
        fx.call("_pack_flash_light", vslice![at, size, *class, flash]);
        return true;
    }
    for mut child in flash.get_children().iter_shared() {
        if let Some(mut lamp) = child
            .get_node_or_null("Light")
            .and_then(|node| node.try_cast::<Node3D>().ok())
        {
            lamp.set_visible(false);
        } else if child.get("light_enable").booleanize() {
            child.set("light_enable", &false.to_variant());
        }
    }
    if let Some(light) = light(fx, at, scaled, profile) {
        let mut row = vdict! {"kind"=>&StringName::from("flashlight"),"life"=>0.05};
        lamp(&mut row, &light);
        add(fx, light.upcast(), row, 2);
    }
    true
}

pub(super) fn flash(
    fx: &mut Fx,
    at: Transform3D,
    size: f64,
    class: &StringName,
    id: &StringName,
    first: bool,
) {
    let Ok(script) =
        godot::tools::try_load::<Script>("res://addons/zee_weapons/view/zee_shot_fx.gd")
    else {
        return;
    };
    let Some(table) = script
        .get_script_constant_map()
        .get("FLASH")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let profile = table
        .get(class)
        .unwrap_or_else(|| table.at(&StringName::from("rifle")))
        .to::<VarDictionary>();
    let scaled = size * profile.at("size").to::<f64>() * fx.get("flash_scale").to::<f64>();
    if fx.get("binbun_flash").booleanize() && pack(fx, at, size, scaled, class, id, first, &profile)
    {
        return;
    }
    if scaled <= 0.0 {
        return;
    }
    let Some(mut node) = mesh(fx, "_quad_mesh", "_flash_mat") else {
        return;
    };
    let forward = -at.basis.col_c().normalized_or_zero();
    node.set_global_position(at.origin);
    node.rotate_object_local(Vector3::FORWARD, randf() as f32 * std::f32::consts::TAU);
    let across = 0.12 * scaled * randf_range(0.85, 1.15);
    node.set_scale(Vector3::ONE * across as f32);
    let count = profile.at("petals").to::<i64>();
    let mut petals = Vec::new();
    for index in 0..count {
        let Some(mut petal) = mesh(fx, "_quad_mesh", "_petal_mat") else {
            break;
        };
        let length =
            (0.16 * scaled * profile.at("length").to::<f64>() * randf_range(0.85, 1.2)) as f32;
        let width = 0.05 * scaled as f32;
        let turn = std::f32::consts::PI * index as f32 / count as f32;
        let x = -axis(forward).0;
        let x = Basis::from_axis_angle(forward, turn) * x;
        petal.set_global_transform(Transform3D::new(
            Basis::from_cols(x * width, forward * length, x.cross(forward)),
            at.origin + forward * (length * 0.5),
        ));
        petals.push(petal);
    }
    let mut row = vdict! {"kind"=>&StringName::from("flash"),"life"=>0.06,"size"=>across};
    if let Some(light) = light(fx, at, scaled, &profile) {
        lamp(&mut row, &light)
    }
    add(fx, node.upcast(), row, 9);
    for petal in petals {
        add(
            fx,
            petal.upcast(),
            vdict! {"kind"=>&StringName::from("petal"),"life"=>0.05},
            1,
        )
    }
}
