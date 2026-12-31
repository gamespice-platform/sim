//! Delivery client feedback. Signals run on the client node, with no borrow of the bridge.
use super::super::{controls, nodes::GSSimDeliveryClientNode};
use super::{Obj, Stock, float, obj};
use godot::classes::{Control, Label};
use godot::prelude::*;
static CLIENT: Stock = Stock::new(
    "dd_client.gd",
    &["_frame_garage_camera", "_show_garage", "_place_walker"],
);
static HUD: Stock = Stock::new("dd_hud.gd", &["show_money", "show_solo", "say"]);
fn view(client: &mut Obj) {
    if CLIENT.own(client) & 1 != 0 {
        client.call("_frame_garage_camera", &[]);
    } else {
        controls::view(client);
    }
}
fn visible(client: &Obj) -> Option<Obj> {
    obj(client, "garage").filter(|g| g.get("visible").booleanize())
}
fn say(hud: &mut Obj, text: &GString, colour: Color) {
    if HUD.own(hud) & 4 != 0 {
        hud.call("say", vslice![*text, 3., colour]);
        return;
    }
    if let Some(mut label) = obj(hud, "_message").and_then(|n| n.try_cast::<Label>().ok()) {
        label.set_text(text);
        label.add_theme_color_override("font_color", colour);
        hud.set("_message_left", &3f64.to_variant());
    }
}
#[godot_api(secondary)]
impl GSSimDeliveryClientNode {
    #[func(gd_self)]
    fn frame_garage_camera(this: Gd<Self>) {
        view(&mut this.upcast());
    }
    #[func(gd_self)]
    fn wire_client(this: Gd<Self>) {
        let client = this.upcast::<Object>();
        let Some(mut bridge) = obj(&client, "bridge") else {
            return;
        };
        for (signal, method) in [
            ("hello_received", "wire_hello"),
            ("placed", "wire_place"),
            ("mountain_received", "wire_mountain"),
            ("garage_received", "wire_garage"),
            ("trip_received", "wire_trip"),
            ("notice_received", "wire_notice"),
            ("said", "wire_said"),
        ] {
            let call = Callable::from_object_method(&client, method);
            if !bridge.is_connected(signal, &call) {
                bridge.connect(signal, &call);
            }
        }
    }
    #[func(gd_self)]
    fn wire_hello(this: Gd<Self>, key: StringName) {
        let mut client = this.upcast::<Object>();
        client.set("local_key", &key.to_variant());
        view(&mut client);
    }
    #[func(gd_self)]
    fn wire_place(this: Gd<Self>, at: Transform3D) {
        this.upcast::<Object>().call("_place_walker", vslice![at]);
    }
    #[func(gd_self)]
    fn wire_mountain(this: Gd<Self>, _id: StringName, name: GString) {
        let mut client = this.upcast::<Object>();
        view(&mut client);
        if let Some(mut garage) = visible(&client) {
            controls::notice(
                &mut garage,
                &GString::from(&format!("The mountain is {name} now.")),
            );
        }
    }
    #[func(gd_self)]
    fn wire_garage(this: Gd<Self>, data: VarDictionary) {
        let client = this.upcast::<Object>();
        if let Some(mut hud) = obj(&client, "hud") {
            let amount = data.get("money").map_or(0, |v| float(&v) as i64);
            if HUD.own(&hud) & 1 != 0 {
                hud.call("show_money", vslice![amount]);
            } else if let Some(mut label) =
                obj(&hud, "_money").and_then(|n| n.try_cast::<Label>().ok())
            {
                label.set_text(&GString::from(&format!("${amount}")));
            }
        }
        if let Some(mut garage) = obj(&client, "garage") {
            garage.call("refresh", vslice![data]);
        }
    }
    #[func(gd_self)]
    fn wire_trip(this: Gd<Self>, data: VarDictionary) {
        let mut client = this.upcast::<Object>();
        if data.get("on_road").is_some_and(|v| v.booleanize()) && visible(&client).is_some() {
            if CLIENT.own(&client) & 2 != 0 {
                client.call("_show_garage", vslice![false]);
            } else {
                controls::show(&mut client, false);
            }
        }
        if let Some(mut hud) = obj(&client, "hud") {
            let solo = data.get("solo").is_some_and(|v| v.booleanize());
            if HUD.own(&hud) & 2 != 0 {
                hud.call("show_solo", vslice![solo]);
            } else if let Some(mut label) =
                obj(&hud, "_solo").and_then(|n| n.try_cast::<Control>().ok())
            {
                label.set_visible(solo);
            }
        }
    }
    #[func(gd_self)]
    fn wire_notice(this: Gd<Self>, text: GString) {
        if let Some(mut chat) = obj(&this.upcast(), "chat") {
            chat.call("notice", vslice![text]);
        }
    }
    #[func(gd_self)]
    fn wire_said(this: Gd<Self>, text: GString, tone: GString) {
        let client = this.upcast::<Object>();
        if tone == "money"
            && let Some(mut audio) = obj(&client, "audio")
        {
            audio.call("delivered", &[]);
        }
        if let Some(mut garage) = visible(&client) {
            controls::notice(&mut garage, &text);
            return;
        }
        let colour = match tone.to_string().as_str() {
            "good" => Color::from_rgb(1., 0.85, 0.3),
            "bad" => Color::from_rgb(1., 0.4, 0.35),
            "money" => Color::from_rgb(0.55, 0.95, 0.5),
            _ => Color::from_rgb(1., 0.7, 0.4),
        };
        if let Some(mut hud) = obj(&client, "hud") {
            say(&mut hud, &text, colour);
        }
    }
}
