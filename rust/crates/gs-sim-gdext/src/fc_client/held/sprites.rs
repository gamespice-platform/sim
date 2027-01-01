//! First-person and held sprites share the same weapon sheet and visibility rules.
use super::*;
use godot::classes::{Sprite3D, Texture2D};
static SPRITE: Stock = Stock::new("fc_sprite_weapon.gd", &["show_weapon", "set_alive", "make"]);
pub(crate) fn create(script: &Script, mode: i64) -> Option<Gd<Node3D>> {
    if let Ok(resource) = script.clone().try_cast::<godot::classes::Script>()
        && SPRITE.own_script(resource) != 0
    {
        return script.clone().call("make", vslice![mode]).try_to().ok();
    }
    let mut node = script
        .clone()
        .call("new", &[])
        .try_to::<Gd<Sprite3D>>()
        .ok()?;
    node.set("mode", &mode.to_variant());
    node.set_name("SpriteWeapon");
    node.set("texture_filter", &0i64.to_variant());
    node.set("shaded", &false.to_variant());
    node.set("double_sided", &true.to_variant());
    node.set("alpha_cut", &1i64.to_variant());
    node.set("no_depth_test", &(mode == 0).to_variant());
    node.set(
        "render_priority",
        &(if mode == 0 { 10i64 } else { 0i64 }).to_variant(),
    );
    if mode == 0 {
        node.set_position(Vector3::new(0.24, -0.2, -0.55));
        node.set_rotation_degrees(Vector3::new(0., -8., 0.));
    } else {
        node.set("billboard", &1i64.to_variant());
    }
    Some(node.upcast())
}

pub(crate) fn choose(sprite: &mut Script, style: Option<&Script>, id: &StringName) {
    if SPRITE.own(sprite) & 1 != 0 {
        sprite.call("show_weapon", vslice![*id]);
        return;
    }
    let Some(style) = style else {
        return;
    };
    let look = style.get("style");
    if sprite.get("_shown_id") == id.to_variant() && sprite.get("_shown_style") == look {
        return;
    }
    sprite.set("_shown_id", &id.to_variant());
    sprite.set("_shown_style", &look);
    let texture = crate::icon_sheet::weapon(&mut style.clone(), id);
    sprite.set("texture", &texture.to_variant());
    sprite.set("visible", &texture.is_some().to_variant());
    if let Some(tex) = texture {
        let width = tex.get_size().x.max(1.);
        let size = if sprite.get("mode").to::<i64>() == 0 {
            0.5
        } else {
            0.8
        };
        sprite.set("pixel_size", &(size / width).to_variant());
    }
}

pub(crate) fn living(sprite: &mut Script, alive: bool) {
    if SPRITE.own(sprite) & 2 != 0 {
        sprite.call("set_alive", vslice![alive]);
    } else {
        let visible = (alive && !sprite.get("texture").is_nil()).to_variant();
        sprite.set(
            "visible",
            &visible,
        );
    }
}
