//! The first-person and watched Zee shot share the same outcome and kind numbers.
use super::{GSSimRigHooks, Obj};
use crate::stock::Stock;
use godot::classes::{MeshInstance3D, RandomNumberGenerator};
use godot::prelude::*;

static POSE: Stock = Stock::new("zee_weapon_pose.gd", &["punch", "swing", "throw"]);
static SIGHTS: Stock = Stock::new(
    "zee_view_model_aim.gd",
    &["flash_scale", "is_scoped", "aim_fov_scale"],
);
static VIEW: Stock = Stock::new(
    "zee_view_model.gd",
    &["ejects", "eject_transform", "eject_speed"],
);
static MUZZLE: Stock = Stock::new("zee_view_model_hands.gd", &["muzzle_transform"]);
static WORLD: Stock = Stock::new(
    "zee_world_model.gd",
    &[
        "muzzle_transform",
        "muzzle_direction",
        "swing",
        "throw",
        "_start_action",
        "_person",
        "_carrier_draws_its_own",
        "_shot_fx",
        "_carrier_body",
    ],
);
static RIG: Stock = Stock::new("zee_weapon_rig.gd", &["muzzle_transform", "shot_fx"]);
static BELT: Stock = Stock::new("zee_belt_feed.gd", &["step"]);
static CHARGE: Stock = Stock::new("zee_charge_fx.gd", &["note_fired"]);

pub(in crate::gs_weapon) fn used(model: &mut Gd<Node3D>, outcome: &Obj) {
    if !super::view(&model.clone().upcast(), 1) {
        model.call("on_used", vslice![*outcome]);
        return;
    }
    stock_used(model, outcome)
}

fn stock_used(model: &mut Gd<Node3D>, outcome: &Obj) {
    if !outcome.get("used").booleanize() {
        return;
    }
    let Ok(mut pose) = model.get("_pose").try_to::<Obj>() else {
        return;
    };
    pose.set("fire_interval", &model.get("fire_interval"));
    let recoil = outcome.get("recoil").to::<Vector2>();
    let signed = outcome.get("recoil_signed").booleanize();
    let own = if POSE.extends(&pose) {
        POSE.own(&pose)
    } else {
        u32::MAX
    };
    if own & 1 != 0 {
        pose.call("punch", vslice![recoil, signed]);
    }
    #[cfg(feature = "world_hold")]
    if own & 1 == 0
        && recoil.is_finite()
        && let Ok(mut motion) = pose
            .get("_motion")
            .try_to::<Gd<crate::zee_weapons::pose::GSSimZeePose>>()
    {
        let left = if signed {
            recoil.y < 0.0
        } else {
            pose.get("_rng")
                .try_to::<Gd<RandomNumberGenerator>>()
                .is_ok_and(|mut rng| rng.randf() < 0.5)
        };
        motion.bind_mut().punch(
            pose.clone().cast::<RefCounted>(),
            recoil,
            if left { -1.0 } else { 1.0 },
        );
    }
    let kind = outcome.get("kind").to::<StringName>();
    if kind == "shot"
        && let Ok(mut belt) = model.get("_belt").try_to::<Obj>()
    {
        if BELT.extends(&belt) && BELT.own(&belt) == 0 {
            let target = belt.get("_target").to::<f64>() + 1.0;
            belt.set("_target", &target.to_variant());
        } else {
            belt.call("step", &[]);
        }
    }
    if kind == "swing" || kind == "throw" {
        let throwing = kind == "throw";
        if own & (if throwing { 4 } else { 2 }) != 0 {
            pose.call(&kind, &[]);
            return;
        }
        #[cfg(feature = "world_hold")]
        if let Ok(mut motion) = pose
            .get("_motion")
            .try_to::<Gd<crate::zee_weapons::pose::GSSimZeePose>>()
            && let Ok(tunables) = pose.get("tunables").try_to::<Obj>()
        {
            let (keys, seconds) = if throwing {
                ("throw_keys", "throw_seconds")
            } else {
                ("swing_keys", "swing_seconds")
            };
            motion
                .bind_mut()
                .act(tunables.get(keys).to(), tunables.get(seconds).to());
        }
    }
}

fn note(model: &Gd<Node3D>) {
    let Ok(mut ball) = model.get("_charge_fx").try_to::<Obj>() else {
        return;
    };
    #[cfg(feature = "world_hold")]
    if CHARGE.extends(&ball) && CHARGE.own(&ball) == 0 {
        if let Ok(mut native) = ball
            .get("_drawn")
            .try_to::<Gd<crate::weapon_fx::charge::GSSimChargeFx>>()
        {
            native.bind_mut().note_fired()
        }
        return;
    }
    ball.call("note_fired", &[]);
}

fn flash(model: &Gd<Node3D>) -> f64 {
    if !SIGHTS.extends(model) || SIGHTS.own(model) != 0 {
        return model.clone().call("flash_scale", &[]).to();
    }
    let view = &model.clone().upcast::<Object>();
    if super::aim::is_scoped(view) {
        super::aim::aim_fov_scale(view).clamp(0.1, 1.0)
    } else {
        1.0
    }
}

fn muzzle(model: &Gd<Node3D>, world: bool) -> Transform3D {
    let Ok(gun) = model.get("_weapon").try_to::<Gd<Node3D>>() else {
        return model.get_global_transform();
    };
    let at = gun.get_global_transform();
    if !world {
        return at * Transform3D::new(Basis::IDENTITY, model.get("_muzzle").to());
    }
    let Ok(art) = model.get("_art").try_to::<Obj>() else {
        return model.get_global_transform();
    };
    let forward = art.get("model_forward").to::<Vector3>();
    let mut distance = art.get("muzzle_distance").to::<f64>();
    if distance <= 0.0
        && let Ok(mut provider) = model.get("art_provider").try_to::<Obj>()
    {
        static PROVIDER: Stock = Stock::new("zee_art_provider.gd", &["muzzle_distance"]);
        if PROVIDER.extends(&provider) && PROVIDER.own(&provider) == 0 {
            distance = super::distance_for(&art)
        } else {
            distance = provider
                .call("muzzle_distance", vslice![art.get("model_path"), forward])
                .to();
        }
    }
    let dressed = model.get("_dressed").to::<VarDictionary>();
    let reach = dressed.get("reach").map_or(0.0, |v| v.to::<f64>());
    let local = forward.normalized_or_zero() * distance.max(reach) as f32
        + art.get("muzzle_offset").to::<Vector3>();
    Transform3D::new(at.basis.orthonormalized(), at * local)
}

pub(in crate::gs_weapon) fn follow(owner: &Obj) -> Option<Transform3D> {
    if RIG.extends(owner) && RIG.own(owner) & 1 == 0 {
        for key in ["_view", "_world"] {
            if let Ok(model) = owner.get(key).try_to::<Obj>() {
                return follow(&model)
                    .or_else(|| model.clone().call("muzzle_transform", &[]).try_to().ok());
            }
        }
        return Some(Transform3D::IDENTITY);
    }
    if MUZZLE.extends(owner) && MUZZLE.own(owner) == 0 {
        return Some(muzzle(&owner.clone().try_cast::<Node3D>().ok()?, false));
    }
    if WORLD.extends(owner) && WORLD.own(owner) & 1 == 0 {
        return Some(muzzle(&owner.clone().try_cast::<Node3D>().ok()?, true));
    }
    None
}

fn bounds(gun: &Gd<Node3D>) -> Option<Aabb> {
    let mut pending = vec![(gun.clone().upcast::<Node>(), Transform3D::IDENTITY)];
    let mut result = None;
    while let Some((node, at)) = pending.pop() {
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>()
            && let Some(mesh) = mesh.get_mesh()
        {
            let part = at * mesh.get_aabb();
            result = Some(result.map_or(part, |bounds: Aabb| bounds.merge(part)));
        }
        for child in node.get_children().iter_shared() {
            let local = child
                .clone()
                .try_cast::<Node3D>()
                .map_or(at, |piece| at * piece.get_transform());
            pending.push((child, local));
        }
    }
    result
}

fn port(model: &Gd<Node3D>) -> Transform3D {
    let Ok(gun) = model.get("_weapon").try_to::<Gd<Node3D>>() else {
        return model.get_global_transform();
    };
    let at = gun.get_global_transform();
    let Some(bounds) = bounds(&gun).filter(|b| b.size != Vector3::ZERO) else {
        return at;
    };
    let f = model
        .get("_art")
        .try_to::<Obj>()
        .ok()
        .map(|art| art.get("eject_port").to::<Vector3>())
        .filter(|f| *f != Vector3::ZERO)
        .unwrap_or(Vector3::new(0.9, 0.72, 0.55));
    let mut local = bounds.position + bounds.size * f;
    local.x = (bounds.position.x + bounds.size.x) * f.x;
    Transform3D::new(at.basis.orthonormalized(), at * local)
}

pub(in crate::gs_weapon) fn draw(
    rig: &Obj,
    fx: &mut Gd<Node3D>,
    model: &Gd<Node3D>,
    outcome: &Obj,
    id: &StringName,
    kind: i64,
) {
    fx.set("first_person_flash_scale", &flash(model).to_variant());
    fx.set("rail_charge", &rig.get("charge_shown"));
    if super::view(&model.clone().upcast(), 16) {
        note(model)
    } else {
        model.clone().call("note_fired", &[]);
    }
    let at = follow(&model.clone().upcast())
        .unwrap_or_else(|| model.clone().call("muzzle_transform", &[]).to());
    super::fx::local(fx, outcome, at, id);
    if kind != 1 {
        return;
    }
    let own = if VIEW.extends(model) {
        VIEW.own(model)
    } else {
        u32::MAX
    };
    let art = model.get("_art").try_to::<Obj>().ok();
    let eject = if own & 1 == 0 {
        art.as_ref()
            .is_some_and(|art| art.get("ejects").booleanize())
            && !model.get("_weapon").is_nil()
    } else {
        model.has_method("ejects") && model.clone().call("ejects", &[]).booleanize()
    };
    if !eject {
        return;
    }
    let at = if own & 2 == 0 {
        port(model)
    } else {
        model.clone().call("eject_transform", &[]).to()
    };
    let speed = if own & 4 == 0 {
        art.map_or(1.0, |art| art.get("eject_speed").to::<f64>())
    } else if model.has_method("eject_speed") {
        model.clone().call("eject_speed", &[]).to()
    } else {
        1.0
    };
    super::fx::eject(fx, at, id, speed);
}

fn carrier(model: &mut Gd<Node3D>) -> bool {
    if WORLD.own(model) & 64 != 0 {
        return model.call("_carrier_draws_its_own", &[]).booleanize();
    }
    let mut node = model.get_parent();
    for _ in 0..8 {
        let Some(parent) = node else { break };
        for mut child in parent.get_children().iter_shared() {
            if RIG.extends(&child)
                && if RIG.own(&child) & 2 != 0 {
                    !child.call("shot_fx", &[]).is_nil()
                } else {
                    !child.get("_fx").is_nil()
                }
            {
                return true;
            }
        }
        node = parent.get_parent();
    }
    false
}

pub(super) fn person(model: &mut Gd<Node3D>) -> Option<Obj> {
    if WORLD.own(model) & 32 != 0 {
        return model.call("_person", &[]).try_to().ok();
    }
    if let Ok(person) = model.get("_owner_cache").try_to::<Gd<Node>>()
        && person.is_instance_valid()
        && person.is_ancestor_of(&*model)
    {
        return Some(person.upcast());
    }
    model.set("_owner_cache", &Variant::nil());
    let mut node = model.get_parent();
    for _ in 0..10 {
        let parent = node?;
        if parent.has_method("swing") && parent.has_method("set_hold") {
            model.set("_owner_cache", &parent.to_variant());
            return Some(parent.upcast());
        }
        node = parent.get_parent();
    }
    None
}

pub(super) fn body(model: &mut Gd<Node3D>) -> Option<Gd<Node>> {
    if WORLD.own(model) & 256 != 0 {
        return model.call("_carrier_body", &[]).try_to().ok();
    }
    let mut node = model.get_parent();
    for _ in 0..8 {
        let parent = node?;
        if parent.is_class("CollisionObject3D") {
            return Some(parent);
        }
        node = parent.get_parent();
    }
    None
}

fn collect(node: Gd<Node>, depth: usize, exclude: &mut Array<Rid>) {
    if let Ok(collider) = node.clone().try_cast::<godot::classes::CollisionObject3D>() {
        exclude.push(collider.get_rid())
    }
    if depth < 4 {
        for child in node.get_children().iter_shared() {
            collect(child, depth + 1, exclude)
        }
    }
}

fn effects(model: &mut Gd<Node3D>) -> Option<Gd<Node3D>> {
    if WORLD.own(model) & 128 != 0 {
        return model.call("_shot_fx", &[]).try_to().ok();
    }
    let sounds = model.get("sounds");
    if let Ok(mut fx) = model.get("_fx").try_to::<Gd<Node3D>>()
        && fx.is_instance_valid()
    {
        fx.set("sounds", &sounds);
        return Some(fx);
    }
    let mut script = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/zee_weapons/view/zee_shot_fx.gd",
    )
    .ok()?;
    let mut fx = script.call("new", &[]).try_to::<Gd<Node3D>>().ok()?;
    fx.set_name("ShotFx");
    fx.set("sounds", &sounds);
    model.set("_fx", &fx.to_variant());
    model.add_child(&fx);
    let carrier = body(model);
    static EXCLUDE: Stock = Stock::new("zee_shot_fx.gd", &["exclude_carrier", "_collect_bodies"]);
    if EXCLUDE.own(&fx) != 0 {
        fx.call("exclude_carrier", vslice![carrier]);
    } else if let Some(carrier) = carrier {
        let mut exclude = fx.get("exclude").to::<Array<Rid>>();
        exclude.clear();
        collect(carrier, 0, &mut exclude);
    }
    Some(fx)
}

fn action(model: &mut Gd<Node3D>, throwing: bool) {
    let own = WORLD.own(model);
    let method = if throwing { "throw" } else { "swing" };
    if own & (if throwing { 8 } else { 4 }) != 0 {
        model.call(method, &[]);
        return;
    }
    let Ok(script) = godot::tools::try_load::<godot::classes::GDScript>(
        "res://addons/zee_weapons/view/zee_world_model.gd",
    ) else {
        return;
    };
    let keys = script
        .get_script_constant_map()
        .get(if throwing { "THROW_KEYS" } else { "SWING_KEYS" })
        .unwrap_or_default();
    let seconds = if throwing { 0.55 } else { 0.5 };
    if own & 16 != 0 {
        model.call("_start_action", vslice![keys, seconds, throwing]);
    } else {
        if super::world(&model.clone().upcast(), 64) {
            super::reset(&mut model.clone().upcast::<Object>(), true)
        } else {
            model.call("_reset_slot", &[]);
        }
        model.set("_action_keys", &keys);
        model.set("_action_seconds", &seconds.to_variant());
        model.set("_action_hides", &throwing.to_variant());
        model.set("_action", &0.0f64.to_variant());
        model.set("_kick", &0.0f64.to_variant());
    }
    if throwing && let Some(mut person) = person(model) {
        #[cfg(feature = "figure")]
        crate::figure_strike::throw_in_hand(&mut person, false);
        #[cfg(not(feature = "figure"))]
        person.call("swing", vslice![StringName::from("slash")]);
    }
}

pub(crate) fn fired(model: &mut Gd<Node3D>, recoil: Vector2, kind: i64, shown: bool) {
    if !recoil.x.is_finite() {
        return;
    }
    if kind == 2 || kind == 5 {
        action(model, kind == 5)
    } else {
        let by = f64::from(recoil.x) * 0.008 * 0.35;
        let slot = model.get("_slot").to::<i64>();
        if slot < 0 {
            let kick = (model.get("_kick").to::<f64>() + by).min(0.08);
            model.set("_kick", &kick.to_variant());
        }
        #[cfg(feature = "world_hold")]
        if slot >= 0
            && let Ok(mut awake) = model
                .get("_awake_by")
                .try_to::<Gd<crate::world_awake::GSSimWorldAwake>>()
        {
            awake.bind_mut().kick(slot, by, 0.08)
        }
    }
    if !shown || !model.get("effects").booleanize() || !model.is_inside_tree() || carrier(model) {
        return;
    }
    note(model);
    let Some(mut fx) = effects(model) else {
        return;
    };
    let at =
        follow(&model.clone().upcast()).unwrap_or_else(|| model.call("muzzle_transform", &[]).to());
    let direction = if WORLD.own(model) & 2 != 0 {
        model.call("muzzle_direction", &[]).to()
    } else if let (Ok(gun), Ok(art)) = (
        model.get("_weapon").try_to::<Gd<Node3D>>(),
        model.get("_art").try_to::<Obj>(),
    ) {
        (gun.get_global_basis() * art.get("model_forward").to::<Vector3>()).normalized_or_zero()
    } else {
        -model.get_global_basis().col_c().normalized_or_zero()
    };
    super::fx::remote(
        &mut fx,
        kind,
        at,
        direction,
        model.get("_id").to(),
        model.get("_last_charge").to(),
    );
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn zee_used(mut model: Gd<Node3D>, outcome: Option<Obj>) {
        if let Some(outcome) = outcome {
            stock_used(&mut model, &outcome)
        }
    }
    #[func]
    fn zee_fired(mut model: Gd<Node3D>, recoil: Vector2, kind: i64, shown: bool) {
        fired(&mut model, recoil, kind, shown)
    }
    #[func]
    fn zee_muzzle(model: Gd<Node3D>, world: bool) -> Transform3D {
        muzzle(&model, world)
    }
    #[func]
    fn zee_port(model: Gd<Node3D>) -> Transform3D {
        port(&model)
    }
}
