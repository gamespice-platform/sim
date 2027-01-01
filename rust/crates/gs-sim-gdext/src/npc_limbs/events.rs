//! Severing and late joins share the same ordered mask. A replicated cut
//! updates the set before its signal so reentrant mask writes are harmless.
use super::{GSSimNpcLimbs, gore, number};
use crate::stock::Stock;
use godot::classes::{Node, Node3D, Skeleton3D};
use godot::prelude::*;

type Obj = Gd<Object>;
static LIMBS: Stock = Stock::new("gs_npc_limbs.gd", &["mask", "apply_mask", "sever"]);
static BODY: Stock = Stock::new("zz_zombie_body.gd", &["on_limbs_severed"]);

fn mask(limbs: &Gd<Node>) -> i64 {
    let defs = limbs.get("defs").to::<VarDictionary>();
    let gone = limbs.get("_gone").to::<VarDictionary>();
    let mut mask = 0;
    for (i, key) in defs.keys_array().iter_shared().enumerate() {
        if gone.contains_key(&key) {
            mask |= 1 << i;
        }
    }
    mask
}

fn apply(limbs: &mut Gd<Node>, bits: i64) {
    if !LIMBS.extends(limbs) || LIMBS.own(limbs) & 2 != 0 {
        limbs.call("apply_mask", vslice![bits]);
        return;
    }
    if bits == 0
        || !gore()
            .is_some_and(|g| g.get("level").to::<i64>() >= 1 && g.get("view_cap").to::<i64>() >= 1)
    {
        return;
    }
    let defs = limbs.get("defs").to::<VarDictionary>();
    let gone = limbs.get("_gone").to::<VarDictionary>();
    for (i, key) in defs.keys_array().iter_shared().enumerate() {
        if bits & (1 << i) != 0 && !gone.contains_key(&key) {
            sever(limbs, &key.to(), Vector3::INF, Vector3::ZERO, true);
        }
    }
}

fn draw(
    limbs: &Gd<Node>,
    key: &StringName,
    def: &VarDictionary,
    point: Vector3,
    impulse: Vector3,
    silent: bool,
) -> Vector3 {
    if let Ok(mut view) = limbs.get("view").try_to::<Gd<Node3D>>() {
        #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
        if let Some(joint) = crate::zz::view::cuts::draw(&mut view, key, def, impulse, silent) {
            return joint;
        }
        if silent && limbs.get("_view_stumps").booleanize() {
            return view.call("stump_limb", vslice![*key, *def]).to();
        }
        if limbs.get("_view_severs").booleanize() {
            return view.call("sever_limb", vslice![*key, *def, impulse]).to();
        }
    }
    if let (Ok(sk), Ok(model)) = (
        limbs.get("skeleton").try_to::<Gd<Skeleton3D>>(),
        limbs.get("model").try_to::<Gd<Node>>(),
    ) {
        let id = GString::from(&format!("{}/{}", limbs.get("species").stringify(), key));
        return super::gibs::cut(sk, &model, &id, key, def, impulse, silent);
    }
    point
}

pub(super) fn sever(
    limbs: &mut Gd<Node>,
    key: &StringName,
    point: Vector3,
    impulse: Vector3,
    silent: bool,
) {
    if !LIMBS.extends(limbs) || LIMBS.own(limbs) & 4 != 0 {
        limbs.call("sever", vslice![*key, point, impulse, silent]);
        return;
    }
    let mut gone = limbs.get("_gone").to::<VarDictionary>();
    if gone.contains_key(key) || !gore().is_some_and(|g| g.get("level").to::<i64>() >= 1) {
        return;
    }
    let Some(def) = limbs
        .get("defs")
        .to::<VarDictionary>()
        .get(key)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    gone.set(key, true);
    limbs.get("_health").to::<VarDictionary>().set(key, 0.);
    let mut at = draw(limbs, key, &def, point, impulse, silent);
    if !at.is_finite() {
        at = limbs
            .get_parent()
            .and_then(|n| n.try_cast::<Node3D>().ok())
            .filter(|n| n.is_inside_tree())
            .map_or(Vector3::ZERO, |n| n.get_global_position());
    }
    limbs.emit_signal(
        "severed",
        vslice![*key, vdict! {"point"=>at,"impulse"=>impulse,"def"=>&def}],
    );
}

fn body_severed(body: &mut Obj, limb: &StringName, info: &VarDictionary) {
    let Ok(mut limbs) = body.get("limbs").try_to::<Gd<Node>>() else {
        return;
    };
    let value: i64 = if !LIMBS.extends(&limbs) || LIMBS.own(&limbs) & 1 != 0 {
        limbs.call("mask", &[]).to()
    } else {
        mask(&limbs)
    };
    body.set("limb_mask", &value.to_variant());
    body.emit_signal("limb_severed", vslice![*limb, *info]);
}

fn rest(view: &mut Obj, kind: &StringName, variant: i64) -> Variant {
    #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
    if let Ok(mut class) = view.clone().try_cast::<godot::classes::Script>()
        && class.get_path().to_string().ends_with("/zz_zombie_view.gd")
    {
        return crate::zz::view::build::rest(&mut class, kind, variant).to_variant();
    }
    view.call("limb_rest", vslice![*kind, variant])
}

pub(crate) fn attach(
    body: &mut Obj,
    kind: &StringName,
    variant: i64,
    max: f64,
    mut view_class: Obj,
    limb_class: &mut Obj,
    defs: VarDictionary,
) -> Option<Gd<Node>> {
    if let Ok(node) = body.get("limbs").try_to::<Gd<Node>>() {
        return Some(node);
    }
    if defs.is_empty() {
        return None;
    }
    let mut node = limb_class.call("new", &[]).try_to::<Gd<Node>>().ok()?;
    let mut root = body.clone().try_cast::<Node>().ok()?;
    node.set_name("Limbs");
    root.add_child(&node);
    node.set("rest_model", &rest(&mut view_class, kind, variant));
    let mut held = VarDictionary::new();
    let mut health = VarDictionary::new();
    for (key, row) in defs.iter_shared() {
        let Ok(mut part) = row.try_to::<VarDictionary>() else {
            continue;
        };
        if !part
            .get("bones")
            .is_some_and(|v| v.get_type() == VariantType::ARRAY)
            || held.len() >= 8
        {
            continue;
        }
        if max > 0. && part.contains_key("share") {
            part.set("health", number(part.get("share"), 0.) * max);
        }
        let name = StringName::from(&key.stringify());
        health.set(&name, number(part.get("health"), 100.));
        held.set(&name, &part);
    }
    node.set("species", &kind.to_variant());
    node.set("defs", &held.to_variant());
    node.set("_health", &health.to_variant());
    if BODY.extends(body) && BODY.own(body) == 0 {
        let owner = body.clone();
        node.connect(
            "severed",
            &Callable::from_fn("limb_severed", move |args| {
                if owner.is_instance_valid() && args.len() == 2 {
                    body_severed(&mut owner.clone(), &args[0].to(), &args[1].to());
                }
                Ok(Variant::nil())
            }),
        );
    } else {
        node.connect("severed", &body.callable("on_limbs_severed"));
    }
    body.set("limbs", &node.to_variant());
    let bits = body.get("limb_mask").to::<i64>();
    if bits != 0 {
        apply(&mut node, bits)
    }
    Some(node)
}

pub(crate) fn bind_view(body: &Obj, view: &Gd<Node3D>) {
    let Ok(mut limbs) = body.get("limbs").try_to::<Gd<Node>>() else {
        return;
    };
    limbs.set("view", &view.to_variant());
    limbs.set("skeleton", &view.get("_skeleton"));
    limbs.set("model", &view.get("_model"));
    let defs = limbs.get("defs").to::<VarDictionary>();
    let gone = limbs.get("_gone").to::<VarDictionary>();
    for (key, def) in defs.iter_shared() {
        if gone.contains_key(&key) {
            #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
            if let (Ok(key), Ok(def)) = (
                key.try_to_relaxed::<StringName>(),
                def.try_to::<VarDictionary>(),
            )
                && crate::zz::view::cuts::draw(&mut view.clone(), &key, &def, Vector3::ZERO, true)
                    .is_some()
            {
                continue;
            }
            view.clone().call("stump_limb", vslice![key, def]);
        }
    }
}

#[godot_api(secondary)]
impl GSSimNpcLimbs {
    #[func]
    fn mask(limbs: Gd<Node>) -> i64 {
        mask(&limbs)
    }
    #[func]
    fn apply_mask(mut limbs: Gd<Node>, bits: i64) {
        let _entered = crate::stock::entered(&limbs, "apply_mask");
        apply(&mut limbs, bits)
    }
    #[func]
    fn sever(mut limbs: Gd<Node>, key: StringName, point: Vector3, impulse: Vector3, silent: bool) {
        let _entered = crate::stock::entered(&limbs, "sever");
        sever(&mut limbs, &key, point, impulse, silent)
    }
    #[func]
    fn body_severed(limb: StringName, info: VarDictionary, mut body: Obj) {
        body_severed(&mut body, &limb, &info)
    }
    #[func]
    fn attach(
        mut body: Obj,
        kind: StringName,
        variant: i64,
        max: f64,
        view: Obj,
        mut class: Obj,
        defs: VarDictionary,
    ) -> Option<Gd<Node>> {
        attach(&mut body, &kind, variant, max, view, &mut class, defs)
    }
    #[func]
    fn bind_view(body: Obj, view: Gd<Node3D>) {
        bind_view(&body, &view)
    }
}
