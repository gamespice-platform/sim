//! Effects emitted by a Zee shot, and retirement of its marks, flashes and spent cases.
use super::{GSSimRigHooks, Obj, audio};
use crate::any_dict::AnyPush as _;
use crate::stock::Stock;
use godot::classes::{MeshInstance3D, PhysicsRayQueryParameters3D};
use godot::global::randf_range;
use godot::prelude::*;
mod assets;
#[cfg(feature = "present")]
mod draw;
static FX: Stock = Stock::new(
    "zee_shot_fx.gd",
    &[
        "play_use",
        "play_remote",
        "play_eject",
        "_trace",
        "_flash",
        "advance",
        "_mesh",
        "_tracer",
        "_beam",
        "_rail_beam",
        "play_impact",
        "_impact",
        "_mark",
        "_add",
        "_pack_flash",
        "_flash_light",
        "_pack_flash_light",
        "play_body_hit",
    ],
);
static NATIVE: Stock = Stock::new(
    "zee_shot_fx_native.gd",
    &[
        "_advance_marks",
        "_fly_shells_native",
        "_draw_live_native",
        "_add_shell",
        "_pop_oldest_shell",
    ],
);
static POOL: Stock = Stock::new("zee_shot_fx_pool.gd", &["retire_fx", "retire"]);
static LAYERS: Stock = Stock::new("zee_shot_layers.gd", &["probe"]);

fn stock(fx: &Gd<Node3D>, bit: u32) -> bool {
    FX.extends(fx) && FX.own(fx) & bit == 0
}

pub(super) fn local(fx: &mut Gd<Node3D>, outcome: &Obj, at: Transform3D, id: &StringName) {
    if !stock(fx, 1) {
        fx.call("play_use", vslice![*outcome, at, *id]);
        return;
    }
    use_shot(fx, outcome, at, id)
}

pub(crate) fn body_hit(fx: &mut Gd<Node3D>, at: Vector3, direction: Vector3) {
    #[cfg(feature = "present")]
    draw::body_hit(fx, at, direction);
}

fn use_shot(fx: &mut Gd<Node3D>, outcome: &Obj, at: Transform3D, id: &StringName) {
    if !fx.is_inside_tree() || !outcome.get("used").booleanize() {
        return;
    }
    let kind = outcome.get("kind").to::<StringName>();
    audio::report(fx, id, &kind, at.origin);
    if !fx.get("visuals").booleanize() || kind == "swing" || kind == "throw" {
        return;
    }
    let class = audio::class(id, &kind);
    if kind == "spawn" {
        flash(fx, at, 1.4, &"launcher".into(), id, true);
        return;
    }
    let beam = kind == "beam";
    if !beam {
        flash(fx, at, 1.0, &class, id, true)
    }
    let rail = fx.get("rail_charge").to::<f64>() >= 0.98 && class == "charge";
    let mut drawn = 0;
    for shot in outcome.get("shots").to::<VarArray>().iter_shared() {
        let Ok(shot) = shot.try_to::<Obj>() else {
            continue;
        };
        let eye = shot.get("origin").to::<Vector3>();
        let reach = shot.get("max_range").to::<f64>();
        let mut directions = shot.get("pellets").to::<Array<Vector3>>();
        if directions.is_empty() {
            directions = Array::new();
            directions.push(shot.get("direction").to::<Vector3>());
        }
        for dir in directions.iter_shared() {
            if drawn >= 6 {
                return;
            }
            trace(fx, at.origin, eye, dir, reach, beam, rail);
            drawn += 1;
        }
    }
}

pub(super) fn remote(
    fx: &mut Gd<Node3D>,
    kind: i64,
    at: Transform3D,
    dir: Vector3,
    id: StringName,
    charge: f64,
) {
    if !stock(fx, 2) {
        fx.call("play_remote", vslice![kind, at, dir, id, charge]);
        return;
    }
    seen(fx, kind, at, dir, id, charge)
}

fn seen(
    fx: &mut Gd<Node3D>,
    kind: i64,
    at: Transform3D,
    dir: Vector3,
    id: StringName,
    charge: f64,
) {
    if !fx.is_inside_tree() {
        return;
    }
    let name = StringName::from(match kind {
        0 => "none",
        2 => "swing",
        3 => "spawn",
        4 => "beam",
        5 => "throw",
        _ => "shot",
    });
    audio::report(fx, &id, &name, at.origin);
    if !fx.get("visuals").booleanize() || matches!(kind, 0 | 2 | 5) {
        return;
    }
    if kind == 3 {
        flash(fx, at, 1.4, &"launcher".into(), &id, false);
        return;
    }
    let class = audio::class(&id, &name);
    let beam = kind == 4;
    if !beam {
        flash(fx, at, 0.3, &class, &id, false)
    }
    let rail = charge >= 0.98 && class == "charge";
    trace(
        fx,
        at.origin,
        at.origin,
        dir,
        fx.get("miss_distance").to(),
        beam,
        rail,
    )
}

fn flash(
    fx: &mut Gd<Node3D>,
    at: Transform3D,
    size: f64,
    class: &StringName,
    id: &StringName,
    first: bool,
) {
    #[cfg(feature = "present")]
    if stock(fx, 16) {
        draw::flash(fx, at, size, class, id, first);
        return;
    }
    fx.call("_flash", vslice![at, size, *class, *id, first]);
}

fn trace(
    fx: &mut Gd<Node3D>,
    muzzle: Vector3,
    eye: Vector3,
    dir: Vector3,
    reach: f64,
    beam: bool,
    rail: bool,
) {
    if !stock(fx, 8) {
        fx.call("_trace", vslice![muzzle, eye, dir, reach, beam, rail]);
        return;
    }
    stock_trace(fx, muzzle, eye, dir, reach, beam, rail)
}

fn stock_trace(
    fx: &mut Gd<Node3D>,
    muzzle: Vector3,
    eye: Vector3,
    dir: Vector3,
    reach: f64,
    beam: bool,
    rail: bool,
) {
    let dir = dir.normalized_or_zero();
    if !dir.is_finite() || dir.is_zero_approx() {
        return;
    }
    let mut end = eye + dir * reach.min(fx.get("miss_distance").to()) as f32;
    let mut found = VarDictionary::new();
    if let Some(mut space) = fx.get_world_3d().and_then(|w| w.get_direct_space_state())
        && let Some(mut ray) = PhysicsRayQueryParameters3D::create(eye, eye + dir * reach as f32)
    {
        ray.set_collision_mask(fx.get("collision_mask").to::<i64>() as u32);
        ray.set_exclude(&fx.get("exclude").to::<Array<Rid>>());
        ray.set_collide_with_areas(false);
        found = space.intersect_ray(&ray);
        if let Some(at) = found.get("position") {
            end = at.to()
        }
    }
    #[cfg(feature = "present")]
    {
        draw::streak(fx, muzzle, end, beam, rail);
        if !found.is_empty() {
            draw::hit(
                fx,
                end,
                found.at("normal").to(),
                found.get("collider").and_then(|v| v.try_to::<Obj>().ok()),
            )
        }
    }
}

pub(super) fn eject(fx: &mut Gd<Node3D>, at: Transform3D, id: &StringName, speed: f64) {
    if !stock(fx, 4) {
        fx.call("play_eject", vslice![at, *id, speed]);
        return;
    }
    case(fx, at, id, speed)
}

fn case(fx: &mut Gd<Node3D>, at: Transform3D, id: &StringName, speed: f64) {
    let cap = fx.get("max_shells").to::<i64>();
    if cap <= 0
        || !fx.is_inside_tree()
        || !fx.get("visuals").booleanize()
        || !fx.get("eject_shells").booleanize()
        || !at.origin.is_finite()
    {
        return;
    }
    let Ok(script) = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/zee_weapons/view/zee_shot_fx.gd",
    ) else {
        return;
    };
    let class = audio::class(id, &"shot".into());
    let Some(profile) = script
        .get_script_constant_map()
        .get("FLASH")
        .and_then(|table| table.to::<VarDictionary>().get(&class))
    else {
        return;
    };
    let profile = profile.to::<VarDictionary>();
    let Some(length) = profile.get("case") else {
        return;
    };
    let delay = profile.get("delay").map_or(0.0, |v| v.to::<f64>());
    audio::casing(fx, at.origin, delay);
    let hull = profile.get("hull").is_some_and(|v| v.booleanize());
    let length = (length.to::<f64>() * fx.get("shell_scale").to::<f64>()) as f32;
    let width = length * if hull { 0.42 } else { 0.3 };
    let mut pool = fx.get("_shell_pool").to::<Array<Gd<MeshInstance3D>>>();
    let mut shells = fx.get("_shells").to::<Array<VarDictionary>>();
    let Some(mut node) = (if !pool.is_empty() {
        pool.pop()
    } else if shells.len() < cap as usize {
        #[cfg(feature = "present")]
        {
            draw::mesh(fx, "_shell_mesh_unit", "_brass_mat")
        }
        #[cfg(not(feature = "present"))]
        {
            fx.call(
                "_mesh",
                vslice![assets::get("_shell_mesh"), assets::get("_brass_material")],
            )
            .try_to()
            .ok()
        }
    } else {
        oldest(fx, &mut shells)
    }) else {
        return;
    };
    if !node.is_instance_valid() {
        return;
    }
    let material = assets::get(if hull {
        "_hull_material"
    } else {
        "_brass_material"
    });
    node.set("material_override", &material);
    node.set_visible(false);
    let scale = Vector3::new(width, length, width);
    node.set_scale(scale);
    let speed = (randf_range(1.0, 1.5) * speed) as f32;
    let out = at.basis.col_a().normalized_or_zero();
    let up = at.basis.col_b().normalized_or_zero();
    let back = at.basis.col_c().normalized_or_zero();
    let vel =
        (out + up * randf_range(0.5, 0.9) as f32 + back * randf_range(0.0, 0.35) as f32) * speed;
    let spin = Vector3::new(
        randf_range(-18.0, 18.0) as f32,
        randf_range(-18.0, 18.0) as f32,
        randf_range(-18.0, 18.0) as f32,
    );
    let basis = at.basis.orthonormalized();
    let row = vdict! {"node"=>&node,"pos"=>at.origin,"vel"=>vel,"spin"=>spin,"delay"=>delay,"basis"=>basis};
    if !NATIVE.extends(fx) || NATIVE.own(fx) & 8 != 0 {
        fx.call("_add_shell", vslice![row]);
        return;
    }
    #[cfg(feature = "present")]
    {
        use crate::shells::GSSimShells;
        let mut native = fx
            .get("_native_shells")
            .try_to::<Gd<GSSimShells>>()
            .unwrap_or_else(|_| {
                let made = GSSimShells::new_gd();
                fx.set("_native_shells", &made.to_variant());
                made
            });
        shells.push(&row);
        native.bind_mut().push(
            node.upcast(),
            at.origin,
            vel,
            9.8,
            spin,
            basis,
            delay,
            1.0,
            scale,
        );
    }
}

fn oldest(fx: &mut Gd<Node3D>, shells: &mut Array<VarDictionary>) -> Option<Gd<MeshInstance3D>> {
    if !NATIVE.extends(fx) || NATIVE.own(fx) & 16 != 0 {
        return fx.call("_pop_oldest_shell", &[]).try_to().ok();
    }
    #[cfg(feature = "present")]
    if let Ok(mut native) = fx
        .get("_native_shells")
        .try_to::<Gd<crate::shells::GSSimShells>>()
    {
        native.bind_mut().pop_front()
    }
    shells.pop_front()?.get("node")?.try_to().ok()
}

fn probe(fx: &mut Gd<Node3D>, delta: f64) {
    let Ok(mut layers) = fx.get("_layers").try_to::<Obj>() else {
        return;
    };
    let Some(camera) = fx.get_viewport().and_then(|v| v.get_camera_3d()) else {
        return;
    };
    let space = fx.get_world_3d().and_then(|w| w.get_direct_space_state());
    let at = camera.get_global_position();
    if !LAYERS.extends(&layers) || LAYERS.own(&layers) != 0 {
        layers.call("probe", vslice![delta, at, space]);
        return;
    }
    if layers.get("_ready_ok").booleanize()
        && let Ok(mut enclosure) = layers.get("enclosure").try_to::<Obj>()
    {
        crate::shot_frame::probe_room(&mut enclosure, delta, at, space);
    }
}

#[cfg(feature = "present")]
pub(crate) fn advance(fx: &mut Gd<Node3D>, delta: f64) {
    use crate::shot_effects::GSSimShotEffects;
    probe(fx, delta);
    let own = if NATIVE.extends(fx) {
        NATIVE.own(fx)
    } else {
        u32::MAX
    };
    let native = fx.get("_native_fx").try_to::<Gd<GSSimShotEffects>>().ok();
    let marks = fx.get("_marks");
    let pooled = fx.get("pool_effects");
    let max = fx.get("pool_max_idle");
    let pool = fx.get("_pool").try_to::<Obj>().ok();
    if !marks.to::<Array<VarDictionary>>().is_empty() {
        if own & 1 != 0 {
            fx.call("_advance_marks", vslice![delta]);
        } else if let (Some(mut native), Some(pool)) = (native.clone(), pool.clone()) {
            native
                .bind_mut()
                .retire_marks(delta, 8.0, marks, pool, pooled.clone(), max.clone());
        }
    }
    let mut shells = fx.get("_shells").to::<Array<VarDictionary>>();
    if !shells.is_empty() {
        let life = fx.get("shell_life").to::<f64>();
        if own & 2 != 0 {
            fx.call("_fly_shells_native", vslice![delta, life]);
        } else if let Ok(mut flying) = fx
            .get("_native_shells")
            .try_to::<Gd<crate::shells::GSSimShells>>()
        {
            let ended = flying.bind_mut().advance(delta, life, 0.0, 1.0);
            let mut idle = fx.get("_shell_pool").to::<Array<Gd<MeshInstance3D>>>();
            for (gone, index) in ended.as_slice().iter().enumerate() {
                let row = shells.at(*index as usize - gone);
                shells.remove(*index as usize - gone);
                if let Some(mut node) = row
                    .get("node")
                    .and_then(|v| v.try_to::<Gd<MeshInstance3D>>().ok())
                    .filter(Gd::is_instance_valid)
                {
                    node.set_visible(false);
                    idle.push(&node);
                }
            }
        }
    }
    let mut live = fx.get("_live").to::<Array<VarDictionary>>();
    if live.is_empty() {
        return;
    }
    if own & 4 != 0 {
        fx.call("_draw_live_native", vslice![delta]);
        return;
    }
    let (Some(mut native), Some(mut pool)) = (native, pool) else {
        return;
    };
    let camera = fx.get_viewport().and_then(|v| v.get_camera_3d());
    let eye = camera
        .as_ref()
        .map_or(Vector3::ZERO, |c| c.get_global_position());
    let ended = native.bind_mut().advance(delta, camera.is_some(), eye);
    for (gone, index) in ended.as_slice().iter().enumerate() {
        let row = live.at(*index as usize - gone);
        live.remove(*index as usize - gone);
        retire(&mut pool, row, &pooled, &max);
    }
}

#[cfg(feature = "present")]
pub(crate) fn retire(pool: &mut Obj, row: VarDictionary, pooled: &Variant, max: &Variant) {
    if !POOL.extends(pool) || POOL.own(pool) != 0 {
        pool.call("retire_fx", vslice![row, *pooled, *max]);
        return;
    }
    let node = row.get("node").unwrap_or_default();
    let light = row.get("light").unwrap_or_default();
    for value in [if light == node { Variant::nil() } else { light }, node] {
        let Ok(mut part) = value.try_to::<Gd<Node3D>>() else {
            continue;
        };
        if !part.is_instance_valid() {
            continue;
        }
        if pooled.booleanize() && part.get_parent().to_variant() == pool.get("_host") {
            let key = if part.is_class("MeshInstance3D") {
                "_meshes"
            } else if part.is_class("OmniLight3D") {
                "_lights"
            } else {
                ""
            };
            if !key.is_empty() {
                let mut idle = pool.get(key).to::<godot::builtin::AnyArray>();
                if max.to::<i64>() <= 0 || (idle.len() as i64) < max.to::<i64>() {
                    part.set_visible(false);
                    idle.push(&part.to_variant());
                    continue;
                }
            }
        }
        part.queue_free();
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn zee_trace(
        mut fx: Gd<Node3D>,
        muzzle: Vector3,
        eye: Vector3,
        direction: Vector3,
        reach: f64,
        beam: bool,
        rail: bool,
    ) {
        stock_trace(&mut fx, muzzle, eye, direction, reach, beam, rail)
    }
    #[func]
    fn zee_streak(mut fx: Gd<Node3D>, from: Vector3, to: Vector3, beam: bool, rail: bool) {
        #[cfg(feature = "present")]
        draw::stock_streak(&mut fx, from, to, beam, rail)
    }
    #[func]
    fn zee_flash(
        mut fx: Gd<Node3D>,
        at: Transform3D,
        size: f64,
        class: StringName,
        id: StringName,
        first: bool,
    ) {
        #[cfg(feature = "present")]
        draw::flash(&mut fx, at, size, &class, &id, first)
    }
    #[func]
    fn zee_burst(mut fx: Gd<Node3D>, at: Vector3, normal: Vector3, body: bool, mark: bool) {
        #[cfg(feature = "present")]
        draw::stock_burst(&mut fx, at, normal, body, mark)
    }
    #[func]
    fn zee_mark(mut fx: Gd<Node3D>, at: Vector3, normal: Vector3) {
        #[cfg(feature = "present")]
        draw::stock_mark(&mut fx, at, normal)
    }
    #[func]
    fn zee_body_hit(mut fx: Gd<Node3D>, at: Vector3, direction: Vector3) {
        body_hit(&mut fx, at, direction)
    }
    #[func]
    fn zee_impact(mut fx: Gd<Node3D>, at: Vector3, normal: Vector3, collider: Option<Obj>) {
        #[cfg(feature = "present")]
        draw::impact(&mut fx, at, normal, collider)
    }
    #[func]
    fn zee_shot(mut fx: Gd<Node3D>, outcome: Option<Obj>, at: Transform3D, id: StringName) {
        if let Some(outcome) = outcome {
            use_shot(&mut fx, &outcome, at, &id)
        }
    }
    #[func]
    fn zee_seen(
        mut fx: Gd<Node3D>,
        kind: i64,
        at: Transform3D,
        dir: Vector3,
        id: StringName,
        charge: f64,
    ) {
        seen(&mut fx, kind, at, dir, id, charge)
    }
    #[func]
    fn zee_eject(mut fx: Gd<Node3D>, at: Transform3D, id: StringName, speed: f64) {
        case(&mut fx, at, &id, speed)
    }
    #[func]
    fn zee_effects(mut fx: Gd<Node3D>, delta: f64) {
        #[cfg(feature = "present")]
        advance(&mut fx, delta);
    }
}
