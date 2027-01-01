//! The spectator and aim-assist queries share the same visible bodies.
//! A friend wins a tie and a wall in front of the nearest enemy stops fire.
use super::{Obj, flag, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{
    Camera3D, InputEvent, Node, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
};
use godot::prelude::*;

static TOUCH: Stock = Stock::new("zz_touch.gd", &["is_held", "takes"]);
static WORLD: Stock = Stock::new("zz_world_view.gd", &["live_bodies"]);
type Space = Gd<PhysicsDirectSpaceState3D>;

fn camera(touch: &Obj) -> Option<Gd<Camera3D>> {
    let client = obj(touch, "_client")?.try_cast::<Node>().ok()?;
    client.get_viewport()?.get_camera_3d()
}

fn zombies(client: &Obj) -> AnyArray {
    let Some(mut world) = obj(client, "world_view") else {
        return crate::any_dict::no_array();
    };
    if !WORLD.extends(&world) || WORLD.own(&world) != 0 {
        return world.call("live_bodies", &[]).to();
    }
    let mut out = VarArray::new();
    for (_, row) in crate::zz_asks::dict(&world, "_zombies").iter_shared() {
        if let Some(body) = crate::any_dict::element(&row).get("body") {
            out.push(&body);
        }
    }
    out.upcast_any_array()
}

fn shown(bodies: &AnyArray) -> impl Iterator<Item = Gd<Node3D>> {
    bodies
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Node3D>>().ok())
        .filter(|node| {
            node.is_instance_valid() && node.is_inside_tree() && node.is_visible_in_tree()
        })
}

fn hit(eye: Vector3, dir: Vector3, feet: Vector3, height: f32, radius: f32) -> Option<f32> {
    let w = eye - feet;
    let denom = height * (dir.y * dir.y - 1.);
    let s = if denom.abs() < 0.0001 {
        0.5
    } else {
        (dir.y * dir.dot(w) - w.y) / denom
    };
    let line = feet + Vector3::UP * (height * s.clamp(0., 1.));
    let t = dir.dot(line - eye);
    (t > 0. && t <= 120. && (eye + dir * t).distance_to(line) <= radius).then_some(t)
}

fn blocked(space: &mut Option<Space>, mask: u32, eye: Vector3, at: Vector3) -> bool {
    if mask == 0 {
        return false;
    }
    let Some(space) = space else { return false };
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_from(eye);
    ray.set_to(at);
    ray.set_collision_mask(mask);
    !space.intersect_ray(&ray).is_empty()
}

fn crosshair(
    eye: Vector3,
    dir: Vector3,
    me: Option<Gd<Node3D>>,
    others: &AnyArray,
    enemies: &AnyArray,
    mut space: Option<Space>,
    mask: u32,
) -> i64 {
    let mut distance = f32::INFINITY;
    let mut target = None;
    for body in shown(others) {
        if me.as_ref() == Some(&body) {
            continue;
        }
        if let Some(t) = hit(eye, dir, body.get_global_position(), 1.8, 0.4) {
            distance = distance.min(t);
        }
    }
    for body in shown(enemies) {
        let feet = body.get_global_position();
        let height = body.get("height").to::<f64>() as f32;
        let radius = body.get("radius").to::<f64>() as f32;
        if let Some(t) = hit(eye, dir, feet, height, radius)
            && t < distance
        {
            distance = t;
            target = Some(feet + Vector3::UP * height * 0.6);
        }
    }
    if !distance.is_finite() {
        return 0;
    }
    let Some(target) = target else { return 2 };
    if blocked(&mut space, mask, eye, target) {
        0
    } else {
        1
    }
}

fn targets(
    eye: Vector3,
    dir: Vector3,
    enemies: &AnyArray,
    mut space: Option<Space>,
    mask: u32,
) -> PackedVector3Array {
    let mut out = PackedVector3Array::new();
    let cos = 10f32.to_radians().cos();
    for body in shown(enemies) {
        let at = body.get_global_position()
            + Vector3::UP * (body.get("height").to::<f64>() as f32 * 0.6);
        let to = at - eye;
        let distance = to.length();
        if (0.01..=80.).contains(&distance)
            && dir.dot(to / distance) >= cos
            && !blocked(&mut space, mask, eye, at)
        {
            out.push(at);
        }
    }
    out
}

fn query(touch: &Obj) -> Option<(Obj, Obj, Vector3, Vector3, Option<Space>, u32)> {
    let client = obj(touch, "_client")?;
    let game = obj(&client, "game")?;
    let camera = camera(touch)?;
    let eye = camera.get_global_position();
    let forward = -camera.get_global_basis().col_c();
    let space = camera.get_world_3d()?.get_direct_space_state();
    let mask = crate::zz_asks::world_mask(&game) as u32;
    Some((client, game, eye, forward, space, mask))
}

pub(super) fn held(touch: &mut Obj, id: &StringName) -> bool {
    if !TOUCH.extends(touch) || TOUCH.own(touch) & 1 != 0 {
        return touch.call("is_held", vslice![*id]).booleanize();
    }
    obj(touch, "controls")
        .is_some_and(|mut controls| crate::gs_mobile::controls::held(&mut controls, id))
}

pub(super) fn takes(touch: &mut Obj, event: &Gd<InputEvent>) -> bool {
    if !TOUCH.extends(touch) || TOUCH.own(touch) & 2 != 0 {
        return touch.call("takes", vslice![*event]).booleanize();
    }
    let Some(mut controls) = obj(touch, "controls").filter(|c| flag(c, "touch")) else {
        return false;
    };
    crate::gs_mobile::controls::takes(&mut controls, event)
        || (event.is_class("InputEventMouse") && event.get_device() == -1)
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimZzTouch {}

#[godot_api]
impl GSSimZzTouch {
    #[func]
    fn eye(touch: Obj) -> Vector3 {
        camera(&touch).map_or(Vector3::ZERO, |camera| camera.get_global_position())
    }

    #[func]
    fn crosshair(touch: Obj) -> i64 {
        let Some((client, game, eye, dir, space, mask)) = query(&touch) else {
            return 0;
        };
        let others = crate::zz_asks::dict(&game, "players").values_array();
        let me = obj(&client, "player").and_then(|p| p.try_cast::<Node3D>().ok());
        crosshair(eye, dir, me, &others, &zombies(&client), space, mask)
    }

    #[func]
    fn targets(touch: Obj) -> PackedVector3Array {
        let Some((client, _, eye, dir, space, mask)) = query(&touch) else {
            return PackedVector3Array::new();
        };
        targets(eye, dir, &zombies(&client), space, mask)
    }

    #[func]
    fn crosshair_kind(
        eye: Vector3,
        dir: Vector3,
        me: Option<Gd<Node3D>>,
        others: AnyArray,
        enemies: AnyArray,
        space: Option<Space>,
        mask: i64,
    ) -> i64 {
        crosshair(eye, dir, me, &others, &enemies, space, mask as u32)
    }

    #[func]
    fn assist_targets(
        eye: Vector3,
        dir: Vector3,
        enemies: AnyArray,
        space: Option<Space>,
        mask: i64,
    ) -> PackedVector3Array {
        targets(eye, dir, &enemies, space, mask as u32)
    }

    #[func]
    fn held(mut touch: Obj, id: StringName) -> bool {
        let _entered = crate::stock::entered(&touch, "is_held");
        held(&mut touch, &id)
    }
    #[func]
    fn takes(mut touch: Obj, event: Gd<InputEvent>) -> bool {
        let _entered = crate::stock::entered(&touch, "takes");
        takes(&mut touch, &event)
    }
    #[func]
    fn button(id: StringName, mut client: Obj, down: bool) {
        match id.to_string().as_str() {
            "reload" => client.set("_reloading", &down.to_variant()),
            "use" => client.set("_using", &down.to_variant()),
            "heal" => client.set("_healing", &down.to_variant()),
            "next" if down => {
                #[cfg(all(
                    feature = "zombie",
                    feature = "killview",
                    feature = "players",
                    feature = "events",
                    feature = "weapon",
                    feature = "motor",
                    feature = "present",
                    feature = "survivors"
                ))]
                super::input::step_slot(&mut client, 1, true);
            }
            _ => {}
        }
    }
}
