//! A change of weapon on a watched player. The first snapshot for that
//! player still establishes a baseline without replaying the last shot.
use super::{GSSimModernWorld, World, pose};
use crate::stock::Stock;
use crate::zz_modern::equip::art;
use godot::classes::{Mesh, Script};
use godot::prelude::*;

type Obj = Gd<Object>;
static MODEL: Stock = Stock::new(
    "zz_world_model.gd",
    &[
        "set_weapon",
        "carry_class",
        "carry_style",
        "_box_magazine",
        "_mag_size",
    ],
);

fn class(entry: &VarDictionary, id: &StringName) -> Option<StringName> {
    let kind = art::kind(entry, id);
    match kind.to_string().as_str() {
        "knife" | "grenade" | "fists" => None,
        "launcher" => Some("heavy".into()),
        "rifle"
            if entry
                .get("style")
                .is_some_and(|v| v.stringify().to_string() == "smg") =>
        {
            Some("smg".into())
        }
        _ => Some(kind),
    }
}

fn carry_style(kind: Option<&StringName>) -> Option<Obj> {
    let kind = kind?;
    #[cfg(feature = "figure")]
    let mut style = crate::carry_state::pose::stock_style(kind)?;
    #[cfg(not(feature = "figure"))]
    let mut style =
        godot::tools::try_load::<Script>("res://addons/gs_player_char/nodes/gs_humanoid_carry.gd")
            .ok()?
            .call("for_class", &vslice![kind])
            .try_to::<Obj>()
            .ok()?;
    if kind.to_string() != "pistol" {
        style.set("swap_grip", &super::HAND_GRIP.to_variant());
        style.set("swap_turn", &super::HAND_TURN.to_variant());
    }
    Some(style)
}

fn tell(carry: &mut Obj, style: Option<Obj>) {
    #[cfg(feature = "figure")]
    if let Ok(mut native) = carry
        .clone()
        .try_cast::<crate::carry_state::pose::GSSimCarryPose>()
    {
        native.bind_mut().set_class(style.to_variant());
        return;
    }
    carry.call("set_class", &vslice![style]);
}

fn strap(world: &mut World) {
    if !world.get("_strap").is_nil() {
        return;
    }
    let Ok(mut class) =
        godot::tools::try_load::<Script>("res://addons/zz_modern_weapons/view/zz_sling_strap.gd")
    else {
        return;
    };
    let Ok(strap) = class.call("new", &[]).try_to::<World>() else {
        return;
    };
    world.add_child(&strap);
    world.set("_strap", &strap.to_variant());
}

fn loose(id: &StringName) -> Option<Gd<Mesh>> {
    let mut class =
        godot::tools::try_load::<Script>("res://addons/zz_modern_weapons/zz_magazine_cut.gd")
            .ok()?;
    let cache = class.get("_loose_mags").to::<VarDictionary>();
    if let Some(mesh) = cache.get(id) {
        return mesh.try_to().ok();
    }
    class.call("loose_magazine", &vslice![id]).try_to().ok()
}

fn set_weapon(world: &mut World, id: &StringName) {
    if MODEL.own(world) & 1 != 0 {
        world.call("set_weapon", &vslice![id]);
        return;
    }
    if let Ok(model) = world.get("_model").try_to::<World>() {
        if world.get("weapon_id").to::<StringName>() == *id {
            return;
        }
        world.remove_child(&model);
        model.free();
        world.set("_model", &Variant::nil());
    }
    world.set("weapon_id", &id.to_variant());
    world.set("_quiet", &false.to_variant());
    let Some(mut source) = art::source() else {
        return;
    };
    let entry = art::row(&source, id);
    let Ok(mut pose) = world.get("pose").try_to::<Obj>() else {
        return;
    };
    pose.set("scale_factor", &world.get("motion_scale"));
    pose::set_weapon(&mut pose, id, &mut source);
    let kind = class(&entry, id);
    let slings = kind
        .as_ref()
        .is_none_or(|name| name.to_string() != "pistol");
    world.set("_slings", &slings.to_variant());

    let points = art::sockets(&mut source, id);
    let muzzle = art::muzzle(&mut source, id);
    let front = points.get("underbarrel").map_or(muzzle * 0.6, |v| v.to());
    let grip = points.get("grip").map_or(Vector3::ZERO, |v| v.to());
    let swivels = PackedVector3Array::from(
        &[
            Vector3::new(0., front.y - 0.03, grip.z + (front.z - grip.z) * 0.4),
            Vector3::new(0., grip.y + 0.06, grip.z + 0.25),
        ][..],
    );
    world.set("_swivels", &swivels.to_variant());
    let boxed = !art::magazine(&mut source, id).is_empty();
    world.set("_boxed", &boxed.to_variant());
    let mag = boxed.then(|| loose(id)).flatten();
    world.set("_mag_look", &mag.to_variant());
    let foot = points.get("magazine").map_or(Vector3::ZERO, |v| v.to());
    world.set("_mag_well", &foot.to_variant());
    let pistol = entry
        .get("style")
        .is_some_and(|v| v.stringify().to_string() == "pistol");
    let size = if !pistol && art::motion(&entry) == StringName::from("gun") {
        Vector3::new(0.026, 0.11, 0.04)
    } else {
        Vector3::new(0.022, 0.08, 0.03)
    };
    world.set("_mag_size_hint", &size.to_variant());
    if let Ok(mut old) = world.get("_held_mag").try_to::<World>() {
        old.queue_free();
        world.set("_held_mag", &Variant::nil());
    }
    if slings {
        strap(world);
    }
    let support = if entry.is_empty() {
        0.
    } else {
        pose.get("profile")
            .to::<VarDictionary>()
            .get("support")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or_default()
    };
    world.set("_support_z", &support.to_variant());
    if let Ok(mut carry) = world.get("carry").try_to::<Obj>() {
        let style = if MODEL.own(world) & 4 != 0 {
            world.call("carry_style", &vslice![id]).try_to().ok()
        } else {
            carry_style(kind.as_ref())
        };
        tell(&mut carry, style);
    }
    let Some(model) = art::models::instantiate(&source, id) else {
        return;
    };
    world.set("_model", &model.to_variant());
    world.add_child(&model);
    world.set("_model_rest", &model.get_transform().to_variant());
    world.set("_base_muzzle", &muzzle.to_variant());
    if let Ok(mut node) = world.get("_muzzle").try_to::<World>() {
        node.set_position(muzzle);
    }
    let mut nodes = vec![model.upcast::<Node>()];
    while let Some(mut node) = nodes.pop() {
        nodes.extend(node.get_children().iter_shared());
        if node.is_class("GeometryInstance3D") {
            node.set("cast_shadow", &1i64.to_variant());
        }
    }
}

#[godot_api(secondary)]
impl GSSimModernWorld {
    #[func]
    fn equip(mut world: World, id: StringName) {
        set_weapon(&mut world, &id);
    }

    #[func]
    fn snapshot(mut world: World, source: Option<Obj>, id: StringName) {
        let Some(source) = source else { return };
        if world.get("weapon_id").to::<StringName>() != id || world.get("_model").is_nil() {
            set_weapon(&mut world, &id);
        }
        crate::zz_modern::network::apply(world, source);
    }

    #[func]
    fn carry_kind(id: StringName) -> Variant {
        let Some(source) = art::source() else {
            return Variant::nil();
        };
        class(&art::row(&source, &id), &id).map_or_else(Variant::nil, |value| value.to_variant())
    }

    #[func]
    fn carry_style(id: StringName) -> Option<Obj> {
        carry_style(Self::carry_kind(id).try_to::<StringName>().ok().as_ref())
    }

    #[func]
    fn bind_carry(mut world: World, mut carry: Option<Obj>) {
        world.set("carry", &carry.to_variant());
        world.set("_figure", &Variant::nil());
        if let Ok(mut pose) = world.get("pose").try_to::<Obj>() {
            pose.set("body_keys", &carry.is_some().to_variant());
        }
        if let Some(carry) = &mut carry {
            tell(carry, Self::carry_style(world.get("weapon_id").to()));
        }
    }
}
