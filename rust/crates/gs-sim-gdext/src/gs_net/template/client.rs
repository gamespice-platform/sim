// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, bridge, game};
use crate::{
    coin_grab_port::client::GSSimCoinClient, game_frame::obj, net_clock_frame as clock,
    stock::Stock,
};
use godot::builtin::AnyDictionary;
use godot::classes::{INode, INode2D, Label, Node, Node2D};
use godot::prelude::*;
static CLIENT: Stock = Stock::new("tpl_client.gd", &["_intent"]);
fn physics(mut host: Obj, delta: f64, frame: &GSSimCoinClient) {
    let intent = if CLIENT.own(&host) != 0 {
        host.call("_intent", &[]).to()
    } else {
        frame.intent(host.clone(), 22.)
    };
    let local = host.get("local_id").to::<i64>();
    let Some(net) = obj(&host, "net") else {
        if let Some(game) = obj(&host, "game") {
            if let Some(mut player) = game
                .get("players")
                .to::<AnyDictionary>()
                .get(local)
                .and_then(|v| v.try_to::<Obj>().ok())
            {
                player.set("intent", &intent.to_variant());
            }
            game::tick(game, delta);
        }
        return;
    };
    let (Some(clock), Some(mut bridge)) = (obj(&net, "clock"), obj(&host, "bridge")) else {
        return;
    };
    let ticks = clock::advance(&clock, delta);
    for pass in 0..ticks {
        if local == 0 || !clock::synced(&clock) {
            continue;
        }
        let tick = clock::input_tick(&clock) - (ticks - 1 - pass);
        if bridge::BRIDGE.own(&bridge) & 128 != 0 {
            bridge.call("client_tick", &[tick.to_variant(), intent.to_variant()]);
        } else {
            bridge::client(bridge.clone(), tick, intent);
        }
    }
}
fn present(host: Obj) {
    let net = obj(&host, "net");
    if let Some(mut net) = net.clone() {
        crate::net_frame::interpolate_frame(&mut net);
    }
    if let Some(mut view) = obj(&host, "view") {
        view.set(
            "render_clock",
            &net.as_ref().and_then(|n| obj(n, "clock")).to_variant(),
        );
    }
    let Some(game) = obj(&host, "game") else {
        return;
    };
    let Ok(mut label) = host.get("_hud").try_to::<Gd<Label>>() else {
        return;
    };
    let local = host.get("local_id").to::<i64>();
    let mut lines = Vec::new();
    for (_, v) in game.get("players").to::<AnyDictionary>().iter_shared() {
        let Ok(player) = v.try_to::<Obj>() else {
            continue;
        };
        let prefix = if player.get("id").to::<i64>() == local {
            "> "
        } else {
            "  "
        };
        lines.push(format!(
            "{prefix}{}  {}",
            player.get("name").to::<GString>(),
            player.get("score").to::<i64>()
        ));
    }
    if net.is_none() {
        lines.push(
            "\nWASD, arrows or touch to move. Tab: scores. M: arenas. Y: chat. Esc: menu"
                .to_string(),
        );
    }
    let text = if lines.is_empty() {
        "Joining...".to_owned()
    } else {
        lines.join("\n")
    };
    if label.get_text().to_string() != text {
        label.set_text(&GString::from(text.as_str()));
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTplClient {
    #[init(val=GSSimCoinClient::new_gd())]
    frame: Gd<GSSimCoinClient>,
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimTplClient {
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        use godot::classes::{
            InputEventMouseButton, InputEventMouseMotion, InputEventScreenDrag,
            InputEventScreenTouch,
        };
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let (position, pressed) =
            if let Ok(touch) = event.clone().try_cast::<InputEventScreenTouch>() {
                (touch.get_position(), Some(touch.is_pressed()))
            } else if let Ok(drag) = event.clone().try_cast::<InputEventScreenDrag>() {
                (drag.get_position(), None)
            } else if let Ok(button) = event.clone().try_cast::<InputEventMouseButton>()
                && button.get_button_index() == godot::global::MouseButton::LEFT
            {
                (button.get_position(), Some(button.is_pressed()))
            } else if host.get("_touching").booleanize()
                && let Ok(motion) = event.try_cast::<InputEventMouseMotion>()
            {
                (motion.get_position(), None)
            } else {
                return;
            };
        if let Some(pressed) = pressed {
            host.set("_touching", &pressed.to_variant());
        }
        host.set("_touch_at", &position.to_variant());
    }

    fn physics_process(&mut self, delta: f64) {
        let (host, frame) = (self.to_gd().upcast(), self.frame.clone());
        // An overridden `_intent` may call the stock one, which binds this object again.
        let _free = self.base_mut();
        physics(host, delta, &frame.bind());
    }
    fn process(&mut self, _delta: f64) {
        let host = self.to_gd().upcast();
        let _free = self.base_mut();
        present(host);
    }
}
#[godot_api]
impl GSSimTplClient {
    #[func(gd_self)]
    fn _intent(this: Gd<Self>) -> Vector2 {
        this.bind().frame.bind().intent(this.clone().upcast(), 22.)
    }
}
#[derive(GodotClass)]
#[class(base=Node2D,init)]
pub struct GSSimTplView {
    #[init(val=GSSimCoinClient::new_gd())]
    frame: Gd<GSSimCoinClient>,
    base: Base<Node2D>,
}
#[godot_api]
impl INode2D for GSSimTplView {
    fn process(&mut self, _delta: f64) {
        self.frame
            .bind()
            .frame_view(self.to_gd().upcast(), Vector2::new(1280., 720.));
    }
    fn draw(&mut self) {
        self.frame.bind().draw_view(self.to_gd().upcast(), 22., 11.);
    }
}
#[godot_api]
impl GSSimTplView {
    #[func(gd_self)]
    fn frame_alpha(this: Gd<Self>) -> f64 {
        this.bind()
            .frame
            .bind()
            .frame_alpha(this.get("render_clock"))
    }
}
