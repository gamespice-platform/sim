//! Switch state and crowd ranking run on the two native node bases.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::{INode, INode3D, InputEvent, InputMap, Node, Node3D, Os, SpotLight3D};
use godot::prelude::*;

type Obj = Gd<Object>;

fn field(o: &Obj, k: &str) -> bool {
    o.get(k).booleanize()
}
fn num(o: &Obj, k: &str) -> f64 {
    o.get(k).try_to().unwrap_or_default()
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFlashlightNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimFlashlightNode {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let mut lamp = self.to_gd().upcast::<Object>();
        if !field(&lamp, "handle_input") {
            return;
        }
        let action = lamp.get("action").to::<StringName>();
        if InputMap::singleton().has_action(&action) && event.is_action_pressed(&action) {
            let _free = self.base_mut();
            toggle(&mut lamp);
        }
    }
}

pub(crate) fn apply(lamp: &mut Obj, next: bool, click: bool) {
    if field(lamp, "on") == next {
        return;
    }
    lamp.set("on", &next.to_variant());
    if let Ok(mut beam) = lamp.get("beam").try_to::<Gd<SpotLight3D>>() {
        beam.set_visible(next)
    }
    if click {
        static LAMP: crate::stock::Stock =
            crate::stock::Stock::new("gs_flashlight.gd", &["_click"]);
        if !LAMP.extends(lamp) || LAMP.own(lamp) != 0 {
            lamp.call("_click", vslice![next]);
        } else {
            lamp.emit_signal("clicked", vslice![next]);
            #[cfg(feature = "present")]
            {
                let at = lamp
                    .get("beam")
                    .try_to::<Gd<SpotLight3D>>()
                    .ok()
                    .filter(|b| b.is_inside_tree())
                    .map_or(Vector3::ZERO, |b| b.get_global_position());
                super::crowd::click(lamp, next, at);
            }
        }
    }
    lamp.emit_signal("toggled", vslice![next]);
}

pub(crate) fn toggle(lamp: &mut Obj) -> bool {
    static LAMP: crate::stock::Stock =
        crate::stock::Stock::new("gs_flashlight.gd", &["toggle", "request"]);
    if !LAMP.extends(lamp) || LAMP.own(lamp) != 0 {
        return lamp.call("toggle", &[]).booleanize();
    }
    request(lamp, !field(lamp, "on"))
}

fn request(lamp: &mut Obj, want: bool) -> bool {
    let Ok(config) = lamp.get("config").try_to::<Obj>() else {
        return false;
    };
    if !field(lamp, "allowed") || !field(&config, "enabled") || want == field(lamp, "on") {
        return false;
    }
    if want
        && field(&config, "battery")
        && num(lamp, "charge") < num(&config, "restart_charge").max(0.0001)
    {
        return false;
    }
    if !field(lamp, "authoritative") {
        lamp.emit_signal("switch_requested", vslice![want]);
    }
    apply(lamp, want, true);
    true
}

#[godot_api]
impl GSSimFlashlightNode {
    #[func(gd_self)]
    fn toggle(this: Gd<Self>) -> bool {
        // The stock body: a lamp may override only `request`, which [`toggle`] answers by calling this.
        static LAMP: crate::stock::Stock =
            crate::stock::Stock::new("gs_flashlight.gd", &["request"]);
        let mut lamp = this.upcast::<Object>();
        let want = !field(&lamp, "on");
        if LAMP.own(&lamp) != 0 {
            return lamp.call("request", vslice![want]).booleanize();
        }
        request(&mut lamp, want)
    }

    #[func(gd_self)]
    fn request(this: Gd<Self>, want: bool) -> bool {
        request(&mut this.upcast(), want)
    }

    #[func(gd_self)]
    fn apply_state(this: Gd<Self>, state: AnyDictionary) {
        let mut lamp = this.upcast::<Object>();
        if let Some(charge) = state.get("charge") {
            lamp.set("charge", &charge)
        }
        if let Some(on) = state.get("on") {
            apply(&mut lamp, on.booleanize(), false)
        }
    }

    #[func(gd_self)]
    fn _apply(this: Gd<Self>, next: bool, click: bool) {
        apply(&mut this.upcast(), next, click)
    }
}

#[cfg(feature = "present")]
#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimFlashCrowdNode {
    base: Base<Node3D>,
}

#[cfg(feature = "present")]
#[godot_api]
impl INode3D for GSSimFlashCrowdNode {
    fn process(&mut self, delta: f64) {
        let mut crowd = self.to_gd().upcast::<Object>();
        let left = num(&crowd, "_left") - delta;
        if left > 0.0 {
            crowd.set("_left", &left.to_variant());
            return;
        }
        let interval = crowd.get("rank_interval");
        crowd.set("_left", &interval);
        let _free = self.base_mut();
        rank(&mut crowd);
    }
}

#[cfg(feature = "present")]
fn rank(crowd: &mut Obj) {
    static CROWD: crate::stock::Stock =
        crate::stock::Stock::new("gs_flashlight_crowd.gd", &["rank"]);
    if CROWD.own(crowd) != 0 {
        crowd.call("rank", &[]);
        return;
    }
    let Ok(mut native) = crowd
        .get("_native")
        .try_to::<Gd<crate::flash_crowd::GSSimFlashCrowd>>()
    else {
        return;
    };
    let Ok(config) = crowd.get("config").try_to::<Obj>() else {
        return;
    };
    let os = Os::singleton();
    let shadows = field(&config, "shadows")
        && (field(&config, "shadows_on_web")
            || !(os.has_feature("web") || os.has_feature("android") || os.has_feature("ios")));
    let counts = native.bind_mut().rank(
        crowd.get("_viewer").to(),
        num(&config, "remote_range"),
        config.get("remote_beams").to(),
        if shadows {
            config.get("shadow_beams").to()
        } else {
            0
        },
    );
    crowd.set("_drawn_count", &counts.x.to_variant());
    crowd.set("_shadow_count", &counts.y.to_variant());
}

#[cfg(feature = "present")]
#[godot_api]
impl GSSimFlashCrowdNode {
    #[func(gd_self)]
    fn rank(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "rank");
        rank(&mut this.upcast())
    }
    #[func(gd_self)]
    fn set_viewer(this: Gd<Self>, at: Vector3) {
        this.upcast::<Object>().set("_viewer", &at.to_variant());
    }
}
