//! Zee's first-person aim input, view zoom and scope preferences.
use super::{GSSimRigHooks, Obj};
use crate::stock::Stock;
use godot::prelude::*;

static SIGHTS: Stock = Stock::new(
    "zee_view_model_aim.gd",
    &[
        "aim_input",
        "is_aim_held",
        "_toggles",
        "aim_fov_scale",
        "view_fov_scale",
        "scope_is_lens",
        "resolve_scope_mode",
        "has_scope",
        "is_scoped",
        "scope_clear",
        "scope_fraction",
        "scope_lens_scale",
        "scope_picture_up",
        "scope_style",
        "_ease",
    ],
);
static RULES: Stock = Stock::new(
    "zee_ads_rules.gd",
    &[
        "toggle_for",
        "scope_mode_for",
        "resolve_scope_mode",
        "scope_fade_start_for",
        "scope_lens_min_for",
    ],
);
static ARMS: Stock = Stock::new(
    "zee_view_model.gd",
    &["scope_arms_hide_at", "arms_hidden_by_scope"],
);
const PREFS: &str = "res://addons/gs_weapon/view/gs_weapon_scope_prefs.gd";

fn custom(view: &Obj, bit: u32) -> bool {
    !SIGHTS.extends(view) || SIGHTS.own(view) & bit != 0
}
fn art(view: &Obj) -> Option<Obj> {
    view.get("_art").try_to().ok()
}
fn rules(view: &Obj) -> Option<(Obj, StringName)> {
    Some((
        view.get("ads_rules").try_to().ok()?,
        art(view)?.get("id").to(),
    ))
}

fn toggle(view: &Obj) -> bool {
    if custom(view, 4) {
        return view.clone().call("_toggles", &[]).booleanize();
    }
    let Some((mut rules, id)) = rules(view) else {
        return false;
    };
    if !RULES.extends(&rules) || RULES.own(&rules) & 1 != 0 {
        return rules.call("toggle_for", &vslice![id]).booleanize();
    }
    super::super::ads::rule(&rules, &id, "toggle").booleanize()
}

pub(crate) fn aim_input(view: &mut Obj, pressed: bool) {
    if custom(view, 1) {
        // An fc-weapons view keeps its own rules file; only a class that overrides the button is asked.
        #[cfg(feature = "world_hold")]
        if crate::port_arena_weapons::aim_input(view, pressed) {
            return;
        }
        view.call("aim_input", &vslice![pressed]);
        return;
    }
    stock_input(view, pressed)
}

fn stock_input(view: &mut Obj, pressed: bool) {
    if !toggle(view) {
        view.set("_aim_held", &pressed.to_variant())
    } else if pressed && !view.get("_aim_button_was").booleanize() {
        let held = !view.get("_aim_held").booleanize();
        view.set("_aim_held", &held.to_variant());
    }
    view.set("_aim_button_was", &pressed.to_variant());
}

pub(crate) fn is_aim_held(view: &Obj) -> bool {
    if custom(view, 2) {
        view.clone().call("is_aim_held", &[]).booleanize()
    } else {
        view.get("_aim_held").booleanize()
    }
}

fn eased(view: &Obj) -> f64 {
    let aim = view.get("_aim_fraction").to::<f64>();
    if custom(view, 16384) {
        return view.clone().call("_ease", &vslice![aim]).to();
    }
    aim * aim * (3.0 - 2.0 * aim)
}

pub(crate) fn aim_fov_scale(view: &Obj) -> f64 {
    if custom(view, 8) {
        return view.clone().call("aim_fov_scale", &[]).to();
    }
    stock_zoom(view)
}

fn stock_zoom(view: &Obj) -> f64 {
    let Some(art) = art(view) else { return 1.0 };
    let zoom = view
        .get("_dressed")
        .to::<VarDictionary>()
        .get("zoom")
        .map_or(0.0, |v| v.to::<f64>());
    let base = if zoom > 0.0 {
        zoom
    } else {
        art.get("aim_zoom").to()
    };
    let zoom = rules(view).map_or(base, |(rules, id)| {
        super::super::ads::zoom(&rules, &id, base)
    });
    1.0 + (zoom - 1.0) * eased(view)
}

fn has_scope(view: &Obj) -> bool {
    if custom(view, 128) {
        return view.clone().call("has_scope", &[]).booleanize();
    }
    art(view).is_some_and(|art| {
        art.get("aim_scoped").booleanize()
            || view
                .get("_dressed")
                .to::<VarDictionary>()
                .get("scoped")
                .is_some_and(|v| v.booleanize())
    })
}

pub(crate) fn scope_is_lens(view: &Obj) -> bool {
    if custom(view, 32) {
        return view.clone().call("scope_is_lens", &[]).booleanize();
    }
    stock_scope_is_lens(view)
}

fn stock_scope_is_lens(view: &Obj) -> bool {
    view.get("scope_mode").to::<i64>() == 1 && has_scope(view)
}

pub(crate) fn view_fov_scale(view: &Obj) -> f64 {
    if custom(view, 16) {
        if view.has_method("view_fov_scale") {
            return view.clone().call("view_fov_scale", &[]).to();
        }
        return aim_fov_scale(view);
    }
    stock_view_fov_scale(view)
}

fn stock_view_fov_scale(view: &Obj) -> f64 {
    if scope_is_lens(view) {
        1.0
    } else {
        aim_fov_scale(view)
    }
}

pub(crate) fn is_scoped(view: &Obj) -> bool {
    if custom(view, 256) {
        return view.has_method("is_scoped") && view.clone().call("is_scoped", &[]).booleanize();
    }
    has_scope(view) && view.get("_aim_fraction").to::<f64>() >= 0.95
}

fn mode(view: &Obj, wanted: i64) -> i64 {
    if custom(view, 64) {
        return view
            .clone()
            .call("resolve_scope_mode", &vslice![wanted])
            .to();
    }
    stock_mode(view, wanted)
}

fn stock_mode(view: &Obj, wanted: i64) -> i64 {
    let Some((mut rules, id)) = rules(view) else {
        return wanted.clamp(1, 2);
    };
    if !RULES.extends(&rules) || RULES.own(&rules) & 4 != 0 {
        return rules.call("resolve_scope_mode", &vslice![id, wanted]).to();
    }
    let forced = if RULES.own(&rules) & 2 != 0 {
        rules.call("scope_mode_for", &vslice![id]).to()
    } else {
        super::super::ads::rule(&rules, &id, "scope_mode").to::<f64>() as i64
    };
    if forced > 0 {
        forced
    } else {
        wanted.clamp(1, 2)
    }
}

pub(crate) fn apply_prefs(view: &mut Obj, prefs: &Obj) {
    if !view.has_method("resolve_scope_mode") {
        return;
    }
    if !prefs
        .clone()
        .try_cast::<godot::classes::Script>()
        .is_ok_and(|script| script.get_path().to_string() == PREFS)
    {
        prefs.clone().call("apply", &vslice![view]);
        return;
    }
    let wanted = prefs.get("mode").to::<i64>();
    view.set("scope_walk_clear", &prefs.get("walk_clear"));
    let resolved = mode(view, wanted);
    view.set("scope_mode", &resolved.to_variant());
}

fn number(view: &Obj, key: &str, method: &str, bit: u32, fallback: f64) -> f64 {
    let Some((mut rules, id)) = rules(view) else {
        return fallback;
    };
    if !RULES.extends(&rules) || RULES.own(&rules) & bit != 0 {
        return rules.call(method, &vslice![id]).to();
    }
    super::super::ads::rule(&rules, &id, key).to()
}

fn smooth(from: f64, to: f64, x: f64) -> f64 {
    if from == to {
        return if x <= from { 0.0 } else { 1.0 };
    }
    let f = ((x - from) / (to - from)).clamp(0.0, 1.0);
    f * f * (3.0 - 2.0 * f)
}

fn clear(view: &Obj) -> f64 {
    if custom(view, 512) {
        return view.clone().call("scope_clear", &[]).to();
    }
    stock_clear(view)
}

fn stock_clear(view: &Obj) -> f64 {
    let speed = view.get("scope_walk_speed").to::<f64>();
    if speed <= 0.0 || !has_scope(view) {
        return 0.0;
    }
    view.get("scope_walk_clear").to::<f64>() * smooth(0.3, speed, view.get("_speed").to())
}

pub(crate) fn fraction(view: &Obj) -> f64 {
    if custom(view, 1024) {
        return view.clone().call("scope_fraction", &[]).to();
    }
    stock_fraction(view)
}

fn stock_fraction(view: &Obj) -> f64 {
    if !has_scope(view) {
        return 0.0;
    }
    let start = number(view, "scope_fade_start", "scope_fade_start_for", 8, 0.6);
    smooth(start, 1.0, view.get("_aim_fraction").to())
}

fn lens_scale(view: &Obj) -> f64 {
    if custom(view, 2048) {
        return view.clone().call("scope_lens_scale", &[]).to();
    }
    stock_lens_scale(view)
}

fn stock_lens_scale(view: &Obj) -> f64 {
    if !has_scope(view) {
        return 1.0;
    }
    let least = number(view, "scope_lens_min", "scope_lens_min_for", 16, 0.3);
    least + (1.0 - least) * eased(view)
}

pub(crate) fn scope_picture_up(view: &Obj) -> bool {
    if custom(view, 4096) {
        return view.has_method("scope_picture_up")
            && view.clone().call("scope_picture_up", &[]).booleanize();
    }
    has_scope(view) && fraction(view) >= 0.5
}

fn hide_at(view: &Obj) -> f64 {
    if !ARMS.extends(view) || ARMS.own(view) & 1 != 0 {
        return view.clone().call("scope_arms_hide_at", &[]).to();
    }
    let forced = view.get("scope_arms_hide_override").to::<f64>();
    if forced >= 0.0 {
        return forced;
    }
    art(view)
        .map(|art| art.get("scope_arms_hide").to::<f64>())
        .filter(|value| *value >= 0.0)
        .unwrap_or_else(|| view.get("scope_arms_hide").to())
}

pub(crate) fn arms_hidden_by_scope(view: &Obj) -> bool {
    if !ARMS.extends(view) || ARMS.own(view) & 2 != 0 {
        return view.has_method("arms_hidden_by_scope")
            && view.clone().call("arms_hidden_by_scope", &[]).booleanize();
    }
    stock_arms_hidden_by_scope(view)
}

fn stock_arms_hidden_by_scope(view: &Obj) -> bool {
    has_scope(view) && view.get("_aim_fraction").to::<f64>() >= hide_at(view)
}

pub(crate) fn scope(view: &Obj) -> Option<(Variant, f64, f64, f64, f64)> {
    if !SIGHTS.extends(view) {
        return None;
    }
    let style = if custom(view, 8192) {
        view.clone().call("scope_style", &[])
    } else {
        art(view).map_or_else(
            || VarDictionary::new().to_variant(),
            |art| art.get("scope_style"),
        )
    };
    Some((
        style,
        fraction(view),
        clear(view),
        lens_scale(view),
        aim_fov_scale(view),
    ))
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn zee_aim_input(mut view: Obj, pressed: bool) {
        stock_input(&mut view, pressed)
    }
    #[func]
    fn zee_aim_zoom(view: Obj) -> f64 {
        stock_zoom(&view)
    }
    #[func]
    fn zee_scope_mode(view: Obj, wanted: i64) -> i64 {
        stock_mode(&view, wanted)
    }
    #[func]
    fn zee_scope_lens(view: Obj) -> bool {
        stock_scope_is_lens(&view)
    }
    #[func]
    fn zee_view_zoom(view: Obj) -> f64 {
        stock_view_fov_scale(&view)
    }
    #[func]
    fn zee_scope_clear(view: Obj) -> f64 {
        stock_clear(&view)
    }
    #[func]
    fn zee_scope_fraction(view: Obj) -> f64 {
        stock_fraction(&view)
    }
    #[func]
    fn zee_lens_scale(view: Obj) -> f64 {
        stock_lens_scale(&view)
    }
    #[func]
    fn zee_arms_hidden(view: Obj) -> bool {
        stock_arms_hidden_by_scope(&view)
    }
}
