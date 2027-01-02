//! Local action dispatch and the shared client/server use path.
use super::{
    frame,
    game::{dict, int},
    input, nodes, trip,
};
use crate::{game_frame::obj, stock::Stock};
use godot::{
    classes::{Camera3D, Label, Script, Time},
    prelude::*,
};
use nodes::GSSimDeliveryClientNode;
type Obj = Gd<Object>;
static CLIENT: Stock = Stock::new(
    "dd_client.gd",
    &[
        "_act",
        "_show_garage",
        "_frame_garage_camera",
        "_refresh_garage",
        "_say_refusal",
        "_flash_own_eye",
        "_flash_pressed",
        "_on_flash_switch",
        "_global_points",
    ],
);
static GARAGE: Stock = Stock::new("dd_garage.gd", &["picked_route", "notice"]);
static ROAD: Stock = Stock::new("dd_route_base.gd", &["transform_at"]);
pub(super) fn view(client: &mut Obj) {
    let Some(game) = obj(client, "game") else {
        return;
    };
    let order = game.get("route_order").to::<godot::builtin::AnyArray>();
    if order.is_empty() {
        return;
    }
    let Some(mut road) = dict(&game, "routes")
        .get(&order.at(0))
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    let Some(mut camera) = obj(client, "camera").and_then(|v| v.try_cast::<Camera3D>().ok()) else {
        return;
    };
    let mut at = if !ROAD.extends(&road) || ROAD.own(&road) != 0 {
        road.call("transform_at", vslice![0., 0.])
            .to::<Transform3D>()
    } else {
        let index = trip::index(&mut road, 0.);
        let yaw = road.get("yaws").to::<PackedFloat32Array>().as_slice()[index];
        let point = road.get("points").to::<PackedVector3Array>().as_slice()[index];
        Transform3D::new(Basis::from_axis_angle(Vector3::UP, yaw), point)
    };
    at.origin += road.get("position").to::<Vector3>();
    camera.set_global_position(at.origin + at.basis * Vector3::new(16., 9., 18.));
    camera.look_at(at.origin + at.basis * Vector3::new(0., 1., -30.));
}
pub(super) fn show(client: &mut Obj, visible: bool) {
    let hooks = CLIENT.own(client);
    if hooks & 2 != 0 {
        client.call("_show_garage", vslice![visible]);
        return;
    }
    if let Some(mut garage) = obj(client, "garage") {
        garage.set("visible", &visible.to_variant());
    }
    if let Some(mut hud) = obj(client, "hud") {
        hud.set("visible", &(!visible).to_variant());
    }
    let me = input::driver(client);
    let walking = nodes::walking(client, &me);
    frame::pointer(client, &me, walking);
    if visible {
        if hooks & 4 != 0 {
            client.call("_frame_garage_camera", &[]);
        } else {
            view(client);
        }
    }
}
pub(super) fn notice(garage: &mut Obj, text: &GString) {
    if !GARAGE.extends(garage) || GARAGE.own(garage) & 2 != 0 {
        garage.call("notice", vslice![*text]);
    } else if let Some(mut label) = obj(garage, "_notice").and_then(|n| n.try_cast::<Label>().ok())
    {
        label.set_text(text);
    }
}
fn autopilot(game: &mut Obj, driver: &mut Obj, trip: &Obj) {
    let Ok(mut script) = try_load::<Script>("res://addons/gs_vehicle/runtime/gs_vehicle_driver.gd")
    else {
        return;
    };
    let Ok(mut pilot) = script.call("new", &[]).try_to::<Obj>() else {
        return;
    };
    driver.set("assisted", &true.to_variant());
    driver.set("autopilot", &pilot.to_variant());
    pilot.set("target_speed", &10.0.to_variant());
    let points = game.call("_global_points", vslice![trip.get("route_id"), 4.0]);
    pilot.call("set_route", vslice![points]);
}
pub(super) fn act(client: &mut Obj, action: &str, mut args: VarDictionary) {
    let hooks = CLIENT.own(client);
    if hooks & 1 != 0 {
        client.call("_act", vslice![action, args]);
        return;
    }
    let Some(mut garage) = obj(client, "garage") else {
        return;
    };
    let me = input::driver(client);
    let visible = garage.get("visible").booleanize();
    if action == "garage" && !nodes::on_road(client, &me) {
        show(client, !visible);
        return;
    }
    if action == "drive" || matches!(action, "restart" | "lot") && visible {
        show(client, false);
    }
    if action == "restart" && !args.contains_key("route") && !nodes::on_road(client, &me) {
        let selected = if !GARAGE.extends(&garage) || GARAGE.own(&garage) & 1 != 0 {
            garage.call("picked_route", &[])
        } else {
            garage.get("_picked_route")
        };
        args = vdict! {"route"=>&selected.stringify()};
    }
    if !client.get("_offline").booleanize() {
        if let Some(mut bridge) = obj(client, "bridge") {
            #[cfg(all(feature = "net_core", feature = "net_bits"))]
            super::net::ask_act(&mut bridge, &GString::from(action), args);
            #[cfg(not(all(feature = "net_core", feature = "net_bits")))]
            bridge.call("ask_act", vslice![action, args]);
        }
        return;
    }
    let Some(mut game) = obj(client, "game") else {
        return;
    };
    let key = client.get("local_key").to::<StringName>();
    let mut body = args.duplicate_shallow();
    body.set("action", action);
    let done = super::action::act(&mut game, &key, body);
    let Ok(result) = done.try_to::<Obj>() else {
        return;
    };
    if result.get("ok").booleanize() {
        let me = input::driver(client);
        if action == "start" {
            show(client, false);
        }
        if (action == "start"
            || action == "restart" && me.as_ref().is_some_and(|d| obj(d, "trip").is_none()))
            && let Some(mut walker) = obj(client, "walker")
        {
            walker.set("visible", &false.to_variant());
        }
        if action == "start"
            && client.get("autopilot").booleanize()
            && let Some(mut driver) = me
            && let Some(trip) = obj(&driver, "trip")
        {
            autopilot(&mut game, &mut driver, &trip);
        }
        notice(&mut garage, &GString::new());
    } else if let Some(error) = obj(&result, "error") {
        let text = error.get("message").stringify();
        if garage.get("visible").booleanize() {
            notice(&mut garage, &text);
        } else if hooks & 16 != 0 {
            client.call("_say_refusal", vslice![result]);
        } else if let Some(mut hud) = obj(client, "hud") {
            hud.call(
                "say",
                vslice![text, 2.0, Color::from_rgba(1., 0.7, 0.4, 1.)],
            );
        }
    }
    if hooks & 8 != 0 {
        client.call("_refresh_garage", &[]);
    } else {
        #[cfg(all(feature = "net_core", feature = "net_bits"))]
        let view = super::net::garage_view(&mut game, &key);
        #[cfg(not(all(feature = "net_core", feature = "net_bits")))]
        let view = game.call("garage_view", vslice![key]);
        garage.call("refresh", vslice![view]);
    }
}
fn switch(client: &mut Obj, want: bool) {
    if CLIENT.own(client) & 128 != 0 {
        client.call("_on_flash_switch", vslice![want]);
        return;
    }
    client.set(
        "_flash_msec",
        &(Time::singleton().get_ticks_msec() as i64).to_variant(),
    );
    act(client, "flashlight", VarDictionary::new());
}
pub(super) fn flash(client: &mut Obj, me: &Option<Obj>) {
    let hooks = CLIENT.own(client);
    if hooks & 64 != 0 {
        client.call("_flash_pressed", &[]);
        return;
    }
    let eye = if hooks & 32 != 0 {
        client.call("_flash_own_eye", &[]).booleanize()
    } else if nodes::walking(client, me) {
        int(client, "force_view") == 1
            || int(client, "force_view") == 0 && client.get("foot_first_person").booleanize()
    } else {
        me.as_ref()
            .is_some_and(|d| obj(d, "truck").is_some() && !d.get("on_foot").booleanize())
            && int(client, "camera_mode") == 1
    };
    if eye && let Some(mut light) = obj(client, "flash") {
        crate::flashlight::nodes::toggle(&mut light);
    } else {
        switch(client, true);
    }
}
#[godot_api(secondary)]
impl GSSimDeliveryClientNode {
    #[func(gd_self)]
    fn client_action(this: Gd<Self>, action: GString, args: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_act");
        act(&mut this.upcast(), &action.to_string(), args);
    }
    #[func(gd_self)]
    fn _show_garage(this: Gd<Self>, visible: bool) {
        let _entered = crate::stock::entered(&this, "_show_garage");
        show(&mut this.upcast(), visible);
    }
    #[func(gd_self)]
    fn _on_flash_switch(this: Gd<Self>, want: bool) {
        let _entered = crate::stock::entered(&this, "_on_flash_switch");
        switch(&mut this.upcast(), want);
    }
}
