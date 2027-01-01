//! Each report uses the view model's current transform, including the
//! medieval weapon's upright correction and the stock pistol's hand offset.
use super::{GSSimZzFrame, Obj};
use crate::{game_frame::obj, stock::Stock};
use godot::{classes::Node3D, prelude::*};

fn grip(anchor: &Gd<Node3D>, previous: Option<Obj>, two: bool) -> Option<Obj> {
    if let Some(previous) = previous
        && previous.get("anchor") == anchor.to_variant()
        && previous.get("support").to::<Vector3>().is_finite() == two
    {
        return Some(previous);
    }
    thread_local! {
        static GRIP:Option<Obj>=crate::zz_tick::global("GSViewGrip");
    }
    let mut script = GRIP.with(Clone::clone)?;
    let mut made = script.call("new", &[]).try_to::<Obj>().ok()?;
    made.set("anchor", &anchor.to_variant());
    Some(made)
}

fn medieval(item: &mut Obj, anchor: &Gd<Node3D>) -> Option<Obj> {
    static ITEM: Stock = Stock::new("zz_held_grips.gd", &["grip"]);
    if !ITEM.extends(item) || ITEM.own(item) != 0 {
        return item.call("grip", vslice![*anchor]).try_to().ok();
    }
    let kind = item.get("_kind").to::<StringName>();
    if kind.is_empty() {
        return None;
    }
    let weapon = obj(item, "_weapon")?.try_cast::<Node3D>().ok()?;
    let holder = weapon.get_parent()?.try_cast::<Node3D>().ok()?;
    let animated = holder.get_parent()?.try_cast::<Node3D>().ok()?;
    let into = animated.get_transform()
        * holder.get_transform()
        * weapon.get_transform()
        * item.get("_to_upright").to::<Transform3D>();
    let support = item.get("_support_point").to::<Vector3>();
    let two = support.is_finite();
    let mut made = grip(anchor, obj(item, "_made"), two)?;
    let drop = if kind == "crossbow" {
        Vector3::new(0., -0.07, 0.)
    } else {
        Vector3::ZERO
    };
    let point = if kind == "shield" {
        Vector3::new(0.28, -0.55, -0.3)
    } else if kind == "bow" {
        into * support + Vector3::DOWN * 0.5
    } else {
        into * item.get("_grip_point").to::<Vector3>() + drop
    };
    made.set("grip", &point.to_variant());
    if two {
        made.set("support", &(into * support + drop).to_variant());
    }
    made.set("kind", &kind.to_variant());
    made.set(
        "forward",
        &(into.basis * Vector3::UP).normalized().to_variant(),
    );
    made.set(
        "up",
        &(into.basis * Vector3::BACK).normalized().to_variant(),
    );
    item.set("_made", &made.to_variant());
    Some(made)
}

fn depth(anchor: &Gd<Node3D>) -> f32 {
    if anchor.get_name() != "HandsFrame" || !anchor.is_inside_tree() {
        return 1.;
    }
    let Some(animated) = anchor
        .get_parent()
        .and_then(|node| node.get_node_or_null("Animated"))
        .and_then(|node| node.try_cast::<Node3D>().ok())
    else {
        return 1.;
    };
    let scale = animated.get_global_basis().col_b().length()
        / anchor.get_global_basis().col_b().length().max(0.000001);
    if scale.is_finite() { scale.max(1.) } else { 1. }
}

#[cfg(feature = "arms")]
fn regular(
    client: &Obj,
    anchor: &Gd<Node3D>,
    point: Vector3,
    fore: Vector3,
    pose: &StringName,
) -> Option<Obj> {
    crate::arms_tick::held_view::grip(obj(client, "_held_grip"), anchor, point, fore, pose)
}

#[cfg(not(feature = "arms"))]
fn regular(
    client: &Obj,
    anchor: &Gd<Node3D>,
    point: Vector3,
    fore: Vector3,
    pose: &StringName,
) -> Option<Obj> {
    let kind = match pose.to_string().as_str() {
        "pistol" => "pistol",
        "heavy" => "launcher",
        "melee" => "knife",
        "thrown" => "grenade",
        "fists" => "fists",
        _ => "rifle",
    };
    let two = !matches!(kind, "knife" | "grenade" | "fists");
    let mut made = grip(anchor, obj(client, "_held_grip"), two)?;
    let mut held = point;
    let mut support = fore;
    if kind == "pistol" {
        held.y -= 0.055;
        support.y = support.y.min(held.y - 0.05);
        support.z = support.z.max(point.z);
    }
    made.set("grip", &held.to_variant());
    if two {
        made.set("support", &support.to_variant());
    }
    made.set("kind", &StringName::from(kind).to_variant());
    Some(made)
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn model_ready(&self, id: StringName, weapon: Option<Gd<Node3D>>, mut client: Obj) {
        client.set("_held_grip", &Variant::nil());
        let Some(mut item) = obj(&client, "_held_medieval") else {
            return;
        };
        static ITEM: Stock = Stock::new("zz_held_grips.gd", &["hold"]);
        if !ITEM.extends(&item) || ITEM.own(&item) != 0 {
            item.call("hold", vslice![id, weapon]);
        } else {
            hold(&mut item, &id, weapon);
        }
    }

    #[func]
    fn medieval_grip(mut item: Obj, anchor: Gd<Node3D>) -> Option<Obj> {
        let _entered = crate::stock::entered(&item, "grip");
        medieval(&mut item, &anchor)
    }

    #[func]
    fn hold_grip(mut item: Obj, id: StringName, weapon: Option<Gd<Node3D>>) {
        hold(&mut item, &id, weapon);
    }

    #[func]
    fn hands_reached(
        &self,
        anchor: Gd<Node3D>,
        point: Vector3,
        fore: Vector3,
        pose: StringName,
        mut client: Obj,
    ) {
        client.set("_held_pose", &pose.to_variant());
        if let Some(mut rig) = obj(&client, "view_arms")
            && client.get("_native_draw_depth").booleanize()
        {
            rig.set("draw_depth", &depth(&anchor).to_variant());
        }
        let made = obj(&client, "_held_medieval")
            .and_then(|mut item| medieval(&mut item, &anchor))
            .or_else(|| regular(&client, &anchor, point, fore, &pose));
        client.set("_held_grip", &made.to_variant());
    }
}

fn hold(item: &mut Obj, id: &StringName, weapon: Option<Gd<Node3D>>) {
    item.set("_kind", &StringName::default().to_variant());
    item.set("_made", &Variant::nil());
    item.set("_weapon", &weapon.to_variant());
    if weapon.is_none() {
        return;
    }
    let Some(arms) = crate::zz_tick::global("ZzMedievalSharedArms")
        .and_then(|s| s.try_cast::<godot::classes::Script>().ok())
    else {
        return;
    };
    let Some(table) = crate::zz_tick::global("ZzMedievalArtTable") else {
        return;
    };
    let constants = arms.get_script_constant_map();
    let Some(kind) = constants
        .get("KINDS")
        .and_then(|v| v.to::<VarDictionary>().get(id))
        .and_then(|v| v.try_to_relaxed::<StringName>().ok())
    else {
        return;
    };
    let one = constants
        .get("ONE_HAND")
        .is_some_and(|v| v.to::<Array<StringName>>().contains(id));
    let row = table
        .get("_grips")
        .to::<VarDictionary>()
        .get(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let align = row
        .get("align")
        .map_or(Vector3::ZERO, |v| v.to::<Vector3>());
    let basis = Basis::from_euler(
        godot::builtin::EulerOrder::YXZ,
        Vector3::new(
            align.x.to_radians(),
            align.y.to_radians(),
            align.z.to_radians(),
        ),
    );
    let origin = row.get("grip").map_or(Vector3::ZERO, |v| v.to::<Vector3>());
    let upright = Transform3D::new(basis, -origin).affine_inverse();
    let mut support = if kind == "bow" || kind == "shield" {
        Vector3::ZERO
    } else if one {
        Vector3::INF
    } else {
        row.get("offhand")
            .map_or(Vector3::INF, |v| v.to::<Vector3>())
    };
    if kind == "haft" && support.is_finite() {
        support = support.limit_length(Some(0.22));
    }
    item.set("_kind", &kind.to_variant());
    item.set("_to_upright", &upright.to_variant());
    item.set("_grip_point", &Vector3::ZERO.to_variant());
    item.set("_support_point", &support.to_variant());
}
