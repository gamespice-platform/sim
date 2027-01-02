//! The nearest survivor's weapon pickup label and use-key fill.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::object;
use crate::{zz_asks, zz_survivor as survivor};
use godot::classes::{Camera3D, DisplayServer, INode, Input, InputMap, Label3D, Node, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;

fn nearest(game: &Obj, at: Vector3) -> Option<Obj> {
    let mut gap = 16.0;
    let mut best = None;
    for value in zz_asks::dict(game, "players").values_array().iter_shared() {
        let Some(player) = object(value) else {
            continue;
        };
        let Some((_, eye)) = survivor::stand(&player) else {
            continue;
        };
        let d = eye.distance_squared_to(at);
        if d < gap {
            gap = d;
            best = Some(player)
        }
    }
    best
}

fn clear_of_hud(view: &Gd<Node3D>, camera: &Gd<Camera3D>, world: Vector3) -> Vector3 {
    if camera.is_position_behind(world) {
        return world;
    }
    let Some(vp) = camera.get_viewport() else {
        return world;
    };
    let height = vp.get_visible_rect().size.y;
    let at = camera.unproject_position(world);
    let bottom = height * view.get("screen_floor_y").to::<f64>() as f32;
    let ceiling = view.get("screen_limit_y").to::<f64>() as f32;
    let y = if ceiling >= 1.0 {
        at.y.max(bottom)
    } else {
        at.y.clamp(bottom, (height * ceiling).max(bottom))
    };
    if (at.y - y).abs() < 0.001 {
        return world;
    }
    let depth = -(camera.get_global_transform().affine_inverse() * world).z;
    camera.project_position(Vector2::new(at.x, y), depth)
}

fn show(mut view: Gd<Node3D>, camera: &Gd<Camera3D>, info: VarDictionary, arsenal: Option<&Obj>) {
    if info.is_empty() {
        if view.is_visible() {
            view.set_visible(false);
            view.set("_info", &info.to_variant());
        }
        return;
    }
    let Some(at) = info.get("at").and_then(|v| v.try_to::<Vector3>().ok()) else {
        return;
    };
    view.set_visible(true);
    let lift = view.get("lift").to::<f64>() as f32;
    let world = clear_of_hud(&view, camera, at + Vector3::UP * lift);
    view.set_global_position(world);
    let Ok(mut label) = view.get("_label").try_to::<Gd<Label3D>>() else {
        return;
    };
    let zoom = 1.0 / (camera.get_camera_projection().cols[1].y.abs() * 0.7673);
    label.set_pixel_size(0.0011 * view.get("text_scale").to::<f64>() as f32 * zoom);
    if view.get("_info") != info.to_variant() {
        view.set("_info", &info.to_variant());
        let id = info.get("weapon").unwrap_or_default();
        let title = arsenal
            .and_then(|a| object(a.get("catalogue")))
            .and_then(|cat| zz_asks::dict(&cat, "_by_id").get(&id))
            .and_then(object)
            .map(|def| def.get("display_name").stringify())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| id.stringify());
        label.set_text(&title);
    }
    if let Ok(mut circle) = view.get("_circle").try_to::<Gd<Node3D>>() {
        circle.set_visible(false)
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimZzPickupNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimZzPickupNode {
    fn process(&mut self, delta: f64) {
        let mut panel = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        let game = object(panel.get("game"));
        let camera = panel.get_viewport().and_then(|vp| vp.get_camera_3d());
        let drops = game
            .as_ref()
            .and_then(|g| object(g.get("weapon_layer")))
            .and_then(|layer| object(layer.get("drops")))
            .filter(|d| !zz_asks::dict(d, "_entries").is_empty());
        let (Some(game), Some(camera), Some(mut drops)) = (game, camera, drops) else {
            if let Ok(mut view) = panel.get("view").try_to::<Gd<Node3D>>()
                && view.is_visible()
            {
                view.set_visible(false);
                view.set("_info", &VarDictionary::new().to_variant());
            }
            return;
        };
        if DisplayServer::singleton().get_name() == "headless" {
            return;
        }
        let at = camera.get_global_position();
        let me = nearest(&game, at).filter(|p| survivor::is_alive(p) && !survivor::is_down(p));
        let arsenal = me
            .as_ref()
            .and_then(|p| object(p.get("weapons")))
            .and_then(|rig| object(rig.get("arsenal")));
        let info = match (&me, &arsenal) {
            (Some(p), Some(a)) => crate::weapon_ticks::pickup::prompt(
                &mut drops,
                Some(a.clone()),
                at,
                -camera.get_global_basis().col_c(),
                &p.get("class_def"),
                0,
            ),
            _ => VarDictionary::new(),
        };
        if panel.get("view").is_nil() && !info.is_empty() {
            panel.call("_make_view", &[]);
        }
        if let Some(mut hold) = object(panel.get("hold")) {
            if let Some(rules) = object(drops.get("rules")) {
                hold.set("hold_time", &rules.get("hold_time"))
            }
            let pressed = InputMap::singleton().has_action("zz_use")
                && Input::singleton().is_action_pressed("zz_use");
            let active = info.get("mode").is_some_and(|v| v.stringify() == "ammo");
            if let Ok(keys) = hold
                .get("_native")
                .try_to::<Gd<crate::gs_weapon::keys::GSSimWeaponKeys>>()
            {
                keys.bind().hold(hold.clone(), pressed, delta, active);
            }
            if game.has_meta("hud")
                && let Some(hud) = object(game.get_meta("hud"))
                && let Some(mut cross) = object(hud.get("_crosshair"))
            {
                cross.set("hold_progress", &hold.get("progress"));
            }
        }
        if let Ok(view) = panel.get("view").try_to::<Gd<Node3D>>() {
            show(view, &camera, info, arsenal.as_ref());
        }
    }
}
