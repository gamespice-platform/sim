//! Use prompts and authority checks share a single ray and door table.
use crate::game_frame::{num, obj};
use crate::net_glue::flag;
use crate::stock::Stock;
use godot::classes::{Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
type Obj = Gd<Object>;
static TOYS: Stock = Stock::new(
    "gs_prop_toy_box.gd",
    &["aimed", "toy_of", "toy", "use", "_flip"],
);
static TOY: Stock = Stock::new(
    "gs_prop_toy.gd",
    &[
        "usable",
        "prompt",
        "use",
        "_wake",
        "_nudge",
        "_spin_by",
        "_flip_links",
        "_set_on",
        "_bump_count",
        "flip",
    ],
);
static FPS: Stock = Stock::new("gs_fps_controller.gd", &["has_modifier"]);
static MOTOR: Stock = Stock::new("gs_fps_motor_base.gd", &["has_modifier", "modifier_index"]);
pub(crate) fn has_modifier(controller: &mut Obj, id: &StringName) -> bool {
    if !FPS.extends(controller) || FPS.own(controller) != 0 {
        return controller.call("has_modifier", vslice![id]).booleanize();
    }
    let (Some(mut motor), Some(state)) = (obj(controller, "motor"), obj(controller, "state"))
    else {
        return false;
    };
    let modifiers = state.get("modifiers").to::<Array<Vector2i>>();
    if modifiers.is_empty() {
        return false;
    }
    let hooks = MOTOR.own(&motor);
    if hooks & 1 != 0 {
        return motor.call("has_modifier", vslice![state, id]).booleanize();
    }
    let index = if hooks & 2 != 0 {
        motor.call("modifier_index", vslice![id]).to::<i64>()
    } else {
        motor
            .get("_modifier_order")
            .to::<Array<StringName>>()
            .iter_shared()
            .position(|k| k == *id)
            .map_or(-1, |i| i as i64)
    };
    modifiers.iter_shared().any(|m| i64::from(m.x) == index)
}
fn usable(toy: &mut Obj) -> bool {
    if TOY.own(toy) & 1 != 0 {
        return toy.call("usable", &[]).booleanize();
    }
    toy.get("def")
        .to::<VarDictionary>()
        .get("use")
        .is_some_and(|v| !v.stringify().is_empty())
}
pub(crate) fn toy_aim(toys: &mut Obj, eye: Vector3, aim: Vector3, reach: f64) -> i64 {
    if !TOYS.extends(toys) || TOYS.own(toys) & 3 != 0 {
        return toys.call("aimed", vslice![eye, aim, reach]).to();
    }
    if !obj(toys, "rules").is_some_and(|r| flag(&r, "enabled"))
        || toys.get("toys").to::<godot::builtin::AnyArray>().is_empty()
    {
        return -1;
    }
    let Some(mut space) = toys
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .filter(|node| node.is_inside_tree())
        .and_then(|node| node.get_world_3d())
        .and_then(|w| w.get_direct_space_state())
    else {
        return -1;
    };
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_from(eye);
    ray.set_to(eye + aim.normalized_or_zero() * reach as f32);
    ray.set_collision_mask(toys.get("aim_mask").to::<i64>() as u32);
    ray.set_collide_with_areas(false);
    let Some(collider) = space
        .intersect_ray(&ray)
        .get("collider")
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(|c| c.has_meta("gs_prop_toy"))
    else {
        return -1;
    };
    let Ok(mut toy) = collider.get_meta("gs_prop_toy").try_to::<Obj>() else {
        return -1;
    };
    if usable(&mut toy) {
        toy.get("index").to()
    } else {
        -1
    }
}
fn lookup(toys: &mut Obj, index: i64) -> Option<Obj> {
    if !TOYS.extends(toys) || TOYS.own(toys) & 4 != 0 {
        return toys.call("toy", vslice![index]).try_to().ok();
    }
    toys.get("toys")
        .to::<godot::builtin::AnyArray>()
        .get(index as usize)?
        .try_to::<Obj>()
        .ok()
        .filter(Gd::is_instance_valid)
}
pub(crate) fn prompt(toys: &mut Obj, index: i64) -> String {
    let Some(mut toy) = lookup(toys, index) else {
        return String::new();
    };
    if !TOY.extends(&toy) || TOY.own(&toy) & 2 != 0 {
        return toy.call("prompt", &[]).to_string();
    }
    let def = toy.get("def").to::<VarDictionary>();
    let Some(verb) = def
        .get("use")
        .map(|v| v.stringify())
        .filter(|s| !s.is_empty())
    else {
        return String::new();
    };
    let name = def
        .get("name")
        .map_or_else(|| GString::from("toy"), |v| v.stringify());
    let kind = toy.get("kind").to::<StringName>();
    let state = if kind == "lamp" || kind == "fountain" {
        if flag(&toy, "on") { " off" } else { " on" }
    } else {
        ""
    };
    format!("{verb}{state} the {name}")
}
static HS: Stock = Stock::new(
    "hs_doors.gd",
    &[
        "door_for",
        "is_open",
        "pose_at",
        "apply",
        "_state_sync",
        "moving",
        "fraction",
        "flips_for",
        "is_flipped",
    ],
);
static MM: Stock = Stock::new(
    "mm_doors.gd",
    &[
        "door_for",
        "is_open",
        "pose_at",
        "apply",
        "_state_sync",
        "moving",
        "fraction",
        "flips_for",
        "is_flipped",
    ],
);
fn door_hooks(doors: &Obj) -> u32 {
    if HS.extends(doors) {
        HS.own(doors)
    } else if MM.extends(doors) {
        MM.own(doors)
    } else {
        u32::MAX
    }
}
pub(crate) fn door_index(doors: &mut Obj, eye: Vector3, aim: Vector3) -> i64 {
    if door_hooks(doors) & 1 != 0 {
        return doors.call("door_for", vslice![eye, aim]).to();
    }
    #[cfg(feature = "doors")]
    if let Ok(reach) = doors
        .get("_reach")
        .try_to::<Gd<crate::doors::GSSimDoorReach>>()
    {
        return reach.bind().door_for(eye, aim, 2.3);
    }
    -1
}
pub(crate) fn is_open(doors: &mut Obj, index: i64, row: &VarDictionary) -> bool {
    if door_hooks(doors) & 2 != 0 {
        return doors.call("is_open", vslice![index]).booleanize();
    }
    row.get_or_nil("open").booleanize()
}
#[cfg(feature = "doors")]
mod doors;
#[cfg(feature = "doors")]
pub(crate) use doors::{aimed, pose, use_door, use_toy, uses};

#[cfg(feature = "doors")]
mod play;
#[cfg(feature = "doors")]
use play::play;
