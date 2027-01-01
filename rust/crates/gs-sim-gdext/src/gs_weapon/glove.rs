//! Glove contrast against the surfaces of the equipped weapon.
use super::rig_hooks::GSSimRigHooks;
use crate::stock::Stock;
use godot::classes::{BaseMaterial3D, MeshInstance3D, Script, Texture2D, image::Interpolation};
use godot::global::Error;
use godot::prelude::*;
use std::{cell::RefCell, collections::HashMap};
type Obj = Gd<Object>;
static AW: Stock = Stock::new("aw_view_arms.gd", &["fit_glove_to"]);
static ZEE: Stock = Stock::new("zee_view_arms.gd", &["fit_glove_to"]);
static AW_ARM: Stock = Stock::new("aw_rigged_arm.gd", &["set_colors"]);
static ZEE_ARM: Stock = Stock::new("zee_rigged_arm.gd", &["set_colors"]);
thread_local! {
    static MEANS:RefCell<HashMap<InstanceId,Color>>=RefCell::new(HashMap::new());
}
fn sample(tex: &Gd<Texture2D>) -> Color {
    let Some(mut image) = tex.get_image() else {
        return Color::WHITE;
    };
    if image.is_empty() || image.is_compressed() && image.decompress() != Error::OK {
        return Color::WHITE;
    }
    image
        .resize_ex(4, 4)
        .interpolation(Interpolation::BILINEAR)
        .done();
    let mut sum = Color::from_rgba(0., 0., 0., 0.);
    for y in 0..4 {
        for x in 0..4 {
            sum += image.get_pixel(x, y);
        }
    }
    sum * (1. / 16.)
}
fn mean(tex: &Gd<Texture2D>, cache: bool) -> Color {
    if !cache {
        return sample(tex);
    }
    let id = tex.instance_id();
    if let Some(mean) = MEANS.with_borrow(|known| known.get(&id).copied()) {
        return mean;
    }
    let mean = sample(tex);
    MEANS.with_borrow_mut(|known| {
        known.insert(id, mean);
    });
    mean
}
fn caching() -> bool {
    godot::tools::try_load::<Script>("res://addons/fc_weapons/view/aw_view_arms_colour.gd")
        .is_ok_and(|script| script.get("albedo_cache").booleanize())
}
pub(super) fn surfaces(root: Gd<Node>, zee: bool) -> Array<Color> {
    let cache = !zee && caching();
    let mut out = Array::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        stack.extend(node.get_children().iter_shared());
        let Ok(mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        for i in 0..resource.get_surface_count() {
            let Some(mat) = mesh
                .get_active_material(i)
                .and_then(|m| m.try_cast::<BaseMaterial3D>().ok())
            else {
                continue;
            };
            let mut colour = mat.get("albedo_color").to::<Color>();
            if let Ok(tex) = mat.get("albedo_texture").try_to::<Gd<Texture2D>>() {
                colour = colour * mean(&tex, cache);
            }
            colour.a = 1.;
            out.push(colour);
        }
    }
    out
}
fn average(colours: &Array<Color>) -> Color {
    let mut total = Color::from_rgba(0., 0., 0., 0.);
    for colour in colours.iter_shared() {
        total += colour;
    }
    let n = colours.len().max(1) as f32;
    let mut mean = total / Color::from_rgba(n, n, n, n);
    mean.a = 1.;
    mean
}
fn glove(colours: &Array<Color>, base: Color, light: Color, gap: f64) -> Color {
    if colours.is_empty() {
        return base;
    }
    let mean = average(colours).luminance();
    let contrast = |l: f64| (base.luminance() - l).abs() < gap;
    if !contrast(mean)
        && colours
            .iter_shared()
            .filter(|c| contrast(c.luminance()))
            .count()
            * 3
            < colours.len()
    {
        return base;
    }
    if mean < light.luminance() {
        light
    } else {
        Color::from_rgba(base.r * 0.4, base.g * 0.4, base.b * 0.4, base.a)
    }
}
fn stock(arms: &Obj, weapon: Option<Gd<Node>>, zee: bool) -> Color {
    let mut colour = arms.get("glove_color").to::<Color>();
    if arms.get("glove_contrast").booleanize() && (zee || weapon.is_some()) {
        let light = arms.get("glove_light_color").to::<Color>();
        let colours = weapon.map_or_else(Array::new, |weapon| surfaces(weapon, zee));
        colour = if zee && colours.is_empty() {
            light
        } else {
            glove(&colours, colour, light, arms.get("glove_contrast_min").to())
        };
    }
    let hooks = if zee { &ZEE_ARM } else { &AW_ARM };
    let sleeve = arms.get("sleeve_color");
    for key in ["_left", "_right"] {
        let Ok(mut arm) = arms.get(key).try_to::<Obj>() else {
            continue;
        };
        if !hooks.extends(&arm) {
            continue;
        }
        if hooks.own(&arm) != 0 {
            arm.call("set_colors", vslice![colour, sleeve]);
            continue;
        }
        for (name, paint) in [
            ("_glove_mat", colour.to_variant()),
            ("_sleeve_mat", sleeve.clone()),
        ] {
            if let Ok(mut mat) = arm.get(name).try_to::<Gd<BaseMaterial3D>>() {
                mat.set("albedo_color", &paint);
            }
        }
    }
    colour
}
pub(super) fn fit(view: &Obj, zee: bool) {
    let weapon = view.get("_weapon").try_to::<Gd<Node>>().ok();
    if let Ok(mut arms) = view.get("_arms").try_to::<Obj>() {
        let hooks = if zee { &ZEE } else { &AW };
        if !hooks.extends(&arms) || hooks.own(&arms) != 0 {
            arms.call("fit_glove_to", vslice![weapon]);
        } else {
            stock(&arms, weapon, zee);
        }
    } else if !zee && let Some(weapon) = weapon {
        surfaces(weapon, false);
    }
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn glove_surfaces(root: Gd<Node>, zee: bool) -> Array<Color> {
        surfaces(root, zee)
    }
    #[func]
    fn glove_mean(tex: Gd<Texture2D>) -> Color {
        mean(&tex, caching())
    }
    #[func]
    fn glove_average(colours: Array<Color>) -> Color {
        average(&colours)
    }
    #[func]
    fn glove_choose(colours: Array<Color>, base: Color, light: Color, gap: f64) -> Color {
        glove(&colours, base, light, gap)
    }
    #[func]
    fn glove_fit(arms: Obj, weapon: Option<Gd<Node>>, zee: bool) -> Color {
        stock(&arms, weapon, zee)
    }
}
