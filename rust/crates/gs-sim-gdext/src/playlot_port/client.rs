//! Playlot's local player. Both engine callbacks enter here, including offline held tools.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{child, flag, hands, object};
use crate::stock::Stock;
use godot::classes::input::MouseMode;
use godot::classes::{Input, Node, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotClientNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimPlaylotClientNode {
    fn process(&mut self, delta: f64) {
        let client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::frame::GSSimPlaylotFrame {}.run(client, delta);
    }
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::input::unhandled(&mut client, event);
    }
    fn physics_process(&mut self, delta: f64) {
        let client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::drive::GSSimPlaylotDrive {}.tick(client.clone(), delta);
        repeat(client, delta);
    }
}

pub(super) fn driving(client: &Obj) -> bool {
    let override_mode = client.get("mouse_capture_override");
    if !override_mode.is_nil() {
        return override_mode.booleanize();
    }
    Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
}

pub(super) fn menu(client: &Obj) -> bool {
    if ["screens", "game_menu"]
        .iter()
        .any(|field| child(client, field).is_some_and(crate::input_gates::screens))
    {
        return true;
    }
    let Some(mut view) = child(client, "map_edit_view") else {
        return false;
    };
    static EDIT: crate::stock::Stock =
        crate::stock::Stock::new("playlot_map_edit_view.gd", &["panel_open"]);
    if !EDIT.extends(&view) || EDIT.own(&view) != 0 {
        return view.call("panel_open", &[]).booleanize();
    }
    child(&view, "overlay")
        .and_then(|o| child(&o, "panel"))
        .is_some_and(|panel| panel.get("visible").booleanize())
}

pub(super) fn mode(player: &Obj) -> StringName {
    child(player, "controller_switch").map_or_else(
        || StringName::from("fp"),
        |switch| switch.get("_active").to(),
    )
}

pub(super) fn first(client: &Obj) -> bool {
    child(client, "player")
        .is_none_or(|player| !flag(&player, "detached_view") && mode(&player) == "fp")
}

pub(super) fn aim(client: &Obj) -> bool {
    static VIEW: Stock = Stock::new("zee_view_model.gd", &[]);
    let Some(player) = child(client, "player") else {
        return false;
    };
    if child(&player, "zee_rig").is_none()
        || flag(&player, "downed")
        || !driving(client)
        || menu(client)
        || !first(client)
    {
        return false;
    }
    match child(client, "zee_view").filter(|view| VIEW.extends(view)) {
        Some(view) => crate::gs_weapon::zee::aim::is_aim_held(&view),
        None => flag(client, "_aiming"),
    }
}

#[godot_api]
impl GSSimPlaylotClientNode {
    #[func(gd_self)]
    fn _multi_tick(this: Gd<Self>, delta: f64) {
        let client = this.upcast::<Object>();
        if let Some(view) = child(&client, "_drawn_view")
            .and_then(|v| v.try_cast::<super::view::GSSimPlaylotView>().ok())
        {
            view.bind().multi_tick(client, delta);
        }
    }
    #[func(gd_self)]
    fn _present_view_arms(this: Gd<Self>, delta: f64) {
        let client = this.upcast::<Object>();
        if let Some(view) = child(&client, "_drawn_view")
            .and_then(|v| v.try_cast::<super::view::GSSimPlaylotView>().ok())
        {
            view.bind().view_arms(client, delta);
        }
    }
    #[func(gd_self)]
    fn _fit_selection_box(this: Gd<Self>) {
        let client = this.upcast::<Object>();
        if let Some(view) = child(&client, "_drawn_view")
            .and_then(|v| v.try_cast::<super::view::GSSimPlaylotView>().ok())
        {
            view.bind().selection_box(client);
        }
    }
    #[func(gd_self)]
    fn _multi_input(this: Gd<Self>, event: Gd<godot::classes::InputEvent>) -> bool {
        super::input::multi(&mut this.upcast(), &event)
    }
    #[func(gd_self)]
    fn _aim_sent(this: Gd<Self>) -> bool {
        aim(&this.upcast())
    }
    /// Whether a menu is up, in which case the mouse belongs to it.
    #[func(gd_self)]
    fn _menu_is_open(this: Gd<Self>) -> bool {
        menu(&this.upcast())
    }
    /// What the platform polls each frame: whether the chat box, the console or gs-menu's menu has the keyboard.
    #[func(gd_self)]
    fn input_busy(this: Gd<Self>) -> Callable {
        polled("playlot_input_busy", &this, |client| {
            let busy = super::input::busy(client)
                || child(client, "game_menu").is_some_and(crate::input_gates::screens);
            busy.to_variant()
        })
    }
    /// What the platform polls each frame: whether the pointer is the game's, no menu being up.
    #[func(gd_self)]
    fn menu_pointer(this: Gd<Self>) -> Callable {
        polled("playlot_menu_pointer", &this, |client| {
            (!child(client, "screens").is_some_and(crate::input_gates::screens)).to_variant()
        })
    }
    /// What the hit flinch polls each frame: the sampler the next tick reads.
    #[func(gd_self)]
    fn flinch_sampler(this: Gd<Self>) -> Callable {
        polled("playlot_flinch_sampler", &this, |client| {
            super::input::sampler(client).map_or_else(Variant::nil, |sampler| sampler.to_variant())
        })
    }
    /// The camera the hit flinch shakes: only the first-person one.
    #[func(gd_self)]
    fn flinch_camera(this: Gd<Self>) -> Callable {
        polled("playlot_flinch_camera", &this, |client| {
            child(client, "camera")
                .filter(|_| first(client))
                .map_or_else(Variant::nil, |camera| camera.to_variant())
        })
    }
    /// Whether the sights are held up: the Aim key counts unless a hit has just knocked them down.
    #[func(gd_self)]
    fn flinch_aim(this: Gd<Self>) -> Callable {
        polled("playlot_flinch_aim", &this, |client| {
            let aims = flag(client, "_aiming")
                && !child(client, "_hit_flinch")
                    .is_some_and(|mut flinch| crate::hit_flinch::blocked(&mut flinch))
                && driving(client)
                && !menu(client)
                && first(client);
            aims.to_variant()
        })
    }
    #[func(gd_self)]
    fn _present_beacons(this: Gd<Self>, delta: f64) {
        super::frame::beacons(&this.upcast(), delta);
    }
}

/// A callable others poll about `client`: null once it is freed.
fn polled(
    name: &'static str,
    client: &Gd<GSSimPlaylotClientNode>,
    ask: impl Fn(&Obj) -> Variant + 'static,
) -> Callable {
    let id = client.instance_id();
    Callable::from_fn(name, move |_| {
        Obj::try_from_instance_id(id).map_or_else(|_| Variant::nil(), |client| ask(&client))
    })
}

/// `_report`, asked only when `result` has something to show: a selection, or why it was refused.
pub(super) fn report(client: &mut Obj, result: &Obj) {
    static UI: Stock = Stock::new("playlot_client_ui.gd", &["_report"]);
    if UI.extends(client) && UI.own(client) == 0 {
        let told = if flag(result, "ok") {
            result
                .get("value")
                .try_to::<godot::builtin::AnyDictionary>()
                .is_ok_and(|value| value.contains_key("settings"))
        } else {
            !client.get("hud").is_nil()
                && child(result, "error")
                    .is_none_or(|error| !error.get("message").stringify().is_empty())
        };
        if !told {
            return;
        }
    }
    client.call("_report", &[result.to_variant()]);
}

fn repeat(mut client: Obj, delta: f64) {
    if !client.get("link").is_nil()
        || !client.get("bridge").is_nil()
        || !flag(&client, "_spawn_firing")
        || super::drive::is_covered(&client)
    {
        return;
    }
    let (Some(mut weapon), Some(mut player)) = (child(&client, "weapon"), child(&client, "player"))
    else {
        return;
    };
    let Some((origin, aim)) = hands::sight_line(&player) else {
        return;
    };
    let space = player
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|body| body.get_world_3d())
        .and_then(|world| world.get_direct_space_state());
    let placed = hands::hold_toy(&mut weapon, &space.to_variant(), origin, aim, delta);
    let Some(result) = object(&placed) else {
        return;
    };
    report(&mut client, &result);
    if let Some(mut toy) = child(&client, "toy_view") {
        toy.call("kick", &[]);
    }
    let fire = player.get("multi_fire").to::<i64>();
    player.set("multi_fire", &((fire + 1) & 15).to_variant());
}
