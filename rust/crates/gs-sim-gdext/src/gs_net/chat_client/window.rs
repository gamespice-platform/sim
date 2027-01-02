//! Chat window callbacks shared by the arena clients.
use super::{MUTE, Obj, chat_runtime, obj};
use crate::game_frame::GSSimGameFrameNode;
use godot::prelude::*;

fn field(wire: &VarDictionary, key: &str) -> GString {
    wire.get(key).map_or_else(GString::new, |v| v.stringify())
}
fn colour(client: &Obj, channel: &StringName, default: &str) -> Color {
    client
        .get("line_colours")
        .to::<VarDictionary>()
        .get(channel)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_else(|| client.get(default).to())
}
fn draw(mut box_node: Obj, wire: &VarDictionary, system: Color, admin: Color) -> bool {
    let kind = field(wire, "kind");
    if kind != "system" && kind != "admin" {
        return false;
    }
    let text = field(wire, "text").strip_edges();
    if text.is_empty() {
        return false;
    }
    let speaker = field(wire, "name");
    if kind == "system" {
        let text = if speaker.is_empty() {
            text
        } else {
            GString::from(&format!("{speaker} {text}"))
        };
        box_node.call("add_text", vslice![text, system]);
    } else {
        box_node.call("add_said", vslice![speaker, text, admin]);
    }
    true
}
fn submit(mut bridge: Obj, channel: StringName, text: GString) {
    #[cfg(all(feature = "net_bits", feature = "net_core"))]
    if super::super::chat::ask_say(&mut bridge, &channel, &text) {
        return;
    }
    if bridge.has_method("ask_say") {
        bridge.call("ask_say", vslice![channel, text]);
    }
}
#[godot_api(secondary)]
impl GSSimGameFrameNode {
    #[func]
    fn draw_server_line(
        box_node: Option<Obj>,
        payload: VarDictionary,
        #[opt(default=Color::from_rgb(0.98,0.84,0.4))] system_colour: Color,
        #[opt(default=Color::from_rgb(0.98,0.72,0.35))] admin_colour: Color,
    ) -> bool {
        box_node.is_some_and(|node| draw(node, &payload, system_colour, admin_colour))
    }
    #[func(gd_self)]
    fn _on_server_line(this: Gd<Self>, payload: VarDictionary) {
        let client = this.upcast::<Object>();
        if let Some(node) = obj(&client, "window") {
            draw(
                node,
                &payload,
                client.get("server_colour").to(),
                colour(&client, &StringName::from("admin"), "server_colour"),
            );
        }
    }
    #[func(gd_self)]
    fn _on_submitted(this: Gd<Self>, text: GString, channel_id: StringName) {
        let mut client = this.upcast::<Object>();
        client.emit_signal("typing_changed", vslice![false]);
        if text.strip_edges().is_empty() {
            return;
        }
        if let Some(bridge) = obj(&client, "bridge") {
            submit(bridge, channel_id, text);
        } else if let Some(mut window) = obj(&client, "window") {
            window.call("add_said", vslice!["you", text, client.get("local_colour")]);
        }
    }
    #[func(gd_self)]
    fn _on_line(this: Gd<Self>, wire: VarDictionary) {
        let client = this.upcast::<Object>();
        let Some(mut window) = obj(&client, "window") else {
            return;
        };
        if wire.contains_key("p") && !wire.contains_key("m") {
            if window.has_method("set_policy") {
                // What a server leaves out: emoji on, links off.
                let told = |name: &str, or: bool| wire.get(name).map_or(or, |v| v.booleanize());
                window.call(
                    "set_policy",
                    vslice![told("emoji", true), told("links", false)],
                );
            }
            return;
        }
        let speaker = field(&wire, "d");
        let text = field(&wire, "m");
        if text.is_empty() {
            return;
        }
        let channel = wire.get("c").map_or_else(
            || StringName::from("all"),
            |v| StringName::from(&v.stringify()),
        );
        let paint = colour(&client, &channel, "default_colour");
        if speaker.is_empty() {
            window.call("add_text", vslice![text, paint]);
            return;
        }
        if let Some(mut mute) = obj(&client, "self_mute") {
            let hidden = if MUTE.extends(&mute) && MUTE.own(&mute) == 0 {
                chat_runtime::is_muted(&mute, &speaker, &field(&wire, "s"))
            } else {
                mute.has_method("is_muted_line")
                    && mute.call("is_muted_line", vslice![wire]).booleanize()
            };
            if hidden {
                return;
            }
        }
        window.call("add_said", vslice![speaker, text, paint]);
    }
    #[func(gd_self)]
    fn notice(this: Gd<Self>, text: GString) {
        let client = this.upcast::<Object>();
        if let Some(mut window) = obj(&client, "window") {
            window.call("add_text", vslice![text, client.get("notice_colour")]);
        }
    }
    #[func(gd_self)]
    fn say_locally(
        this: Gd<Self>,
        text: GString,
        #[opt(default=crate::any_dict::Opt(Variant::nil()))] colour: crate::any_dict::Opt<Variant>,
    ) {
        let client = this.upcast::<Object>();
        if let Some(mut window) = obj(&client, "window") {
            let paint = if colour.0.is_nil() {
                client.get("local_colour")
            } else {
                colour.0
            };
            window.call("add_text", vslice![text, paint]);
        }
    }
}
