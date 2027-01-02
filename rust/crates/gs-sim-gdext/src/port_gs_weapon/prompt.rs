//! `GSSimWeaponPrompt`: the panel over a dropped weapon (gs-weapon's `GSWeaponPickupView`), a frame at a time: where it
//! floats, its size on screen, its words and its hold circle.

use godot::classes::{Camera3D, Label3D, Node3D, ShaderMaterial, Viewport};
use godot::global::is_equal_approx;
use godot::prelude::*;

use crate::game_frame::{num, obj};

type Obj = Gd<Object>;

/// The panel's size at `text_scale` 1 through a camera of 75 degrees, and half that view's tangent.
const PIXEL: f64 = 0.0011;
const REFERENCE_HALF_TAN: f64 = 0.7673;

fn node<T: GodotClass + Inherits<Object>>(view: &Obj, name: &str) -> Option<Gd<T>> {
    obj(view, name)?.try_cast::<T>().ok()
}

fn camera(view: &Gd<Node3D>) -> Option<(Gd<Camera3D>, Gd<Viewport>)> {
    if !view.is_inside_tree() {
        return None;
    }
    let port = view.get_viewport()?;
    Some((port.get_camera_3d()?, port))
}

/// The text keeps one size on screen whatever the camera's field of view is.
fn size(view: &Obj, cam: Option<&Gd<Camera3D>>) {
    let Some(mut label) = node::<Label3D>(view, "_label") else {
        return;
    };
    let zoom = cam.map_or(1.0, |cam| {
        1.0 / (f64::from(cam.get_camera_projection().cols[1].y.abs()) * REFERENCE_HALF_TAN)
    });
    label.set_pixel_size((PIXEL * num(view, "text_scale") * zoom) as f32);
}

/// `world` moved on the screen, at its own depth, into the band `screen_floor_y`..`screen_limit_y`.
fn clear_of_hud(view: &Obj, eye: Option<&(Gd<Camera3D>, Gd<Viewport>)>, world: Vector3) -> Vector3 {
    let Some((cam, port)) = eye else {
        return world;
    };
    if cam.is_position_behind(world) {
        return world;
    }
    let height = f64::from(port.get_visible_rect().size.y);
    let at = cam.unproject_position(world);
    let y = f64::from(at.y);
    let (floor, limit) = (num(view, "screen_floor_y"), num(view, "screen_limit_y"));
    let top = height * floor;
    let to = if limit >= 1.0 {
        y.max(top)
    } else {
        y.max(top).min((height * limit).max(top))
    };
    if is_equal_approx(to, y) {
        return world;
    }
    let depth = -(cam.get_global_transform().affine_inverse() * world).z;
    cam.project_position(Vector2::new(at.x, to as f32), depth)
}

/// One word of the panel, through the game's `translate` when it has one.
fn word(translate: &Callable, key: &str, fallback: &str) -> String {
    if translate.is_valid() {
        translate
            .call(&[key.to_variant(), fallback.to_variant()])
            .stringify()
            .to_string()
    } else {
        fallback.to_owned()
    }
}

/// Struck through when the key does nothing here.
fn crossed(text: String, on: bool) -> String {
    if !on {
        return text;
    }
    text.chars().flat_map(|c| [c, '\u{336}']).collect()
}

fn callable(view: &Obj, name: &str) -> Callable {
    view.get(name)
        .try_to()
        .unwrap_or_else(|_| Callable::invalid())
}

fn whole(info: &VarDictionary, key: &str) -> i64 {
    info.get(key)
        .map_or(0, |v| crate::game_frame::float(&v) as i64)
}

/// The value of a yes or no, `or` where the info does not say.
fn yes(info: &VarDictionary, key: &str, or: bool) -> bool {
    info.get(key).map_or(or, |v| v.booleanize())
}

fn words(view: &Obj, info: &VarDictionary) -> String {
    let id = StringName::from(
        &info
            .get("weapon")
            .map(|v| v.stringify())
            .unwrap_or_default(),
    );
    let name_of = callable(view, "name_of");
    let shown = if name_of.is_valid() {
        name_of.call(&[id.to_variant()]).stringify()
    } else {
        GString::from(&id).capitalize()
    };
    let translate = callable(view, "translate");
    let t = |key: &str, fallback: &str| word(&translate, key, fallback);
    let mode = info
        .get("mode")
        .map_or_else(|| "take".to_owned(), |v| v.stringify().to_string());
    let action = if !yes(info, "can_take", true) {
        t("weapon.pickup.cannot", "Cannot carry")
    } else if mode == "ammo" || (mode == "swap" && yes(info, "hold", false)) {
        let take = crossed(
            t("weapon.pickup.ammo", "Take ammo"),
            !yes(info, "ammo_ok", true),
        );
        format!(
            "{take}  ({})",
            t("weapon.pickup.hold_replace", "hold: replace")
        )
    } else {
        let fallback = if mode == "swap" { "Replace" } else { "Take" };
        t(&format!("weapon.pickup.{mode}"), fallback)
    };
    let mag = whole(info, "magazine");
    format!(
        "{shown}\n{} {mag} / {}\n[{}] {action}",
        t("weapon.pickup.magazine", "Ammo"),
        mag + whole(info, "reserve"),
        view.get("key_text").stringify(),
    )
}

/// One frame of `view` over what `info` says lies there; empty hides it. `fill` is the hold circle, 0 to 1.
pub(crate) fn show(view: &mut Gd<Node3D>, info: &VarDictionary, fill: f64) {
    let mut me: Obj = view.clone().upcast();
    if info.is_empty() {
        view.set_visible(false);
        me.set("_info", &VarDictionary::new().to_variant());
        return;
    }
    view.set_visible(true);
    let eye = camera(view);
    let lift = num(&me, "lift") as f32;
    let at: Vector3 = info
        .get("at")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default();
    let to = clear_of_hud(&me, eye.as_ref(), at + Vector3::UP * lift);
    if view.is_inside_tree() {
        view.set_global_position(to);
    } else {
        view.set_position(to);
    }
    let Some(mut label) = node::<Label3D>(&me, "_label") else {
        return;
    };
    size(&me, eye.as_ref().map(|(cam, _)| cam));
    let now = info.to_variant();
    if me.get("_info") != now {
        me.set("_info", &now);
        label.set_text(&words(&me, info));
    }
    let Some(mut circle) = node::<Node3D>(&me, "_circle") else {
        return;
    };
    circle.set_visible(fill > 0.0);
    if fill <= 0.0 {
        return;
    }
    if let Some(mut material) = node::<ShaderMaterial>(&me, "_material") {
        material.set_shader_parameter("progress", &fill.to_variant());
    }
    if let Some((cam, _)) = eye {
        circle.set_global_transform(Transform3D::new(
            cam.get_global_transform().basis,
            view.get_global_position() + Vector3::DOWN * lift,
        ));
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponPrompt {}

#[godot_api]
impl GSSimWeaponPrompt {
    /// One frame of the panel.
    #[func]
    fn show(mut view: Gd<Node3D>, info: VarDictionary, fill: f64) {
        crate::calls::hit("GSSimWeaponPrompt.show");
        show(&mut view, &info, fill);
    }

    /// A client's whole frame over the dropped weapons: what the eye at [param at] looks along [param aim] at, the use
    /// key's ring over it and the panel, whose own circle stays off. Returns how full the ring is, 0 to 1. [param key]
    /// is the client's `GSWeaponUseKey`, [param rules] the `GSWeaponDropRules` whose `hold_time` it fills over.
    #[cfg(feature = "weapon")]
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frame(
        mut view: Gd<Node3D>,
        key: Obj,
        mut drops: Obj,
        rules: Obj,
        arsenal: Option<Obj>,
        at: Vector3,
        aim: Vector3,
        pressed: bool,
        delta: f64,
    ) -> f64 {
        crate::calls::hit("GSSimWeaponPrompt.frame");
        let info =
            crate::weapon_ticks::pickup::prompt(&mut drops, arsenal, at, aim, &Variant::nil(), 0);
        let full = obj(&key, "hold").map_or(0.0, |mut hold| {
            let time = num(&rules, "hold_time");
            crate::gs_weapon::keys::fill(&mut hold, &info, pressed, delta, time)
        });
        show(&mut view, &info, 0.0);
        full
    }

    /// The panel's text at a new `text_scale`, before a camera has sized it.
    #[func]
    fn resize(view: Gd<Node3D>) {
        crate::calls::hit("GSSimWeaponPrompt.resize");
        size(&view.upcast(), None);
    }

    /// The panel's words for `info`.
    #[func]
    fn text(view: Gd<Node3D>, info: VarDictionary) -> GString {
        crate::calls::hit("GSSimWeaponPrompt.text");
        GString::from(&words(&view.upcast(), &info))
    }
}
