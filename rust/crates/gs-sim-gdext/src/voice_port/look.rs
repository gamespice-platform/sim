//! Immediate gag and double-tap mute share the voice manager's speaker state.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{manager, object};
use crate::stock::Stock;
use godot::classes::{Engine, INode, InputEvent, Node, Time};
use godot::prelude::*;
type Obj = Gd<Object>;
static LOOK: Stock = Stock::new(
    "gs_voice_look_mute.gd",
    &["tap", "set_gag", "set_muted", "is_gagged"],
);
static VOICE: Stock = Stock::new(
    "gs_voice_manager.gd",
    &["set_gag", "set_local_mute", "is_gagged"],
);
fn field(node: &Obj, key: &str) -> i64 {
    node.get(key).try_to().unwrap_or_default()
}
fn enabled(node: &Obj, key: &str) -> bool {
    node.get(key).booleanize()
}
fn is_gagged(node: &Obj, peer: i64) -> bool {
    let Some(mut voice) = object(&node.get("manager")) else {
        return false;
    };
    if VOICE.extends(&voice) && VOICE.own(&voice) & 4 == 0 {
        manager::gagged(&voice, peer)
    } else {
        voice.call("is_gagged", &[peer.to_variant()]).booleanize()
    }
}
fn change(node: &mut Obj, peer: i64, on: bool, mute: bool) {
    if mute {
        manager::mark(node, "muted", peer, on);
    }
    if let Some(mut voice) = object(&node.get("manager")) {
        let method = if mute { "set_local_mute" } else { "set_gag" };
        if !VOICE.extends(&voice) || VOICE.own(&voice) & (if mute { 2 } else { 1 }) != 0 {
            voice.call(method, &[peer.to_variant(), on.to_variant()]);
        } else if mute {
            manager::mute(&voice, peer, on);
        } else {
            manager::gag(&voice, peer, on);
        }
    }
    let args = [peer.to_variant(), on.to_variant()];
    if mute
        && let Ok(chat) = node.get("chat_mute_fn").try_to::<Callable>()
        && chat.is_valid()
    {
        chat.call(&args);
    }
    node.emit_signal(if mute { "mute_changed" } else { "gag_changed" }, &args);
}
fn toggle(node: &mut Obj, peer: i64, mute: bool) {
    let hooks = LOOK.own(node);
    let on = if mute {
        !manager::has(node, "muted", peer)
    } else if hooks & 8 != 0 {
        !node.call("is_gagged", &[peer.to_variant()]).booleanize()
    } else {
        !is_gagged(node, peer)
    };
    if hooks & (if mute { 4 } else { 2 }) != 0 {
        node.call(
            if mute { "set_muted" } else { "set_gag" },
            &[peer.to_variant(), on.to_variant()],
        );
    } else {
        change(node, peer, on, mute);
    }
}
fn tap(node: &mut Obj, now: i64, mute_key: bool) {
    let Ok(target) = node.get("target_fn").try_to::<Callable>() else {
        return;
    };
    if !target.is_valid() {
        return;
    }
    let peer = target.call(&[]).try_to_relaxed::<i64>().unwrap_or_default();
    if peer <= 0 {
        node.set("_last_target", &0.to_variant());
        return;
    }
    let mute = enabled(node, "mute_allowed");
    if mute_key {
        if mute {
            toggle(node, peer, true);
        }
        return;
    }
    let second = !enabled(node, "separate_keys")
        && peer == field(node, "_last_target")
        && now - field(node, "_last_tap_ms") <= field(node, "double_tap_ms")
        && enabled(node, "_armed");
    node.set("_last_target", &peer.to_variant());
    node.set("_last_tap_ms", &now.to_variant());
    if second && mute {
        if enabled(node, "_last_tap_gagged_it") {
            toggle(node, peer, false);
        }
        toggle(node, peer, true);
        node.set("_armed", &false.to_variant());
        node.set("_last_tap_gagged_it", &false.to_variant());
        return;
    }
    let gag = enabled(node, "gag_allowed");
    node.set("_armed", &true.to_variant());
    node.set("_last_tap_gagged_it", &gag.to_variant());
    if gag {
        toggle(node, peer, false);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimVoiceLookMute {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimVoiceLookMute {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let mut node = self.to_gd().upcast::<Object>();
        let action = |key: &str| {
            event
                .is_action_pressed_ex(&node.get(key).to::<StringName>())
                .exact_match(true)
                .done()
        };
        let mute = !action("gag_action");
        if mute && (!enabled(&node, "separate_keys") || !action("mute_action")) {
            return;
        }
        let now = Time::singleton().get_ticks_msec() as i64;
        if LOOK.own(&node) & 1 != 0 {
            node.call("tap", &[now.to_variant(), mute.to_variant()]);
        } else {
            tap(&mut node, now, mute);
        }
    }
}
#[godot_api]
impl GSSimVoiceLookMute {
    #[func(gd_self)]
    fn tap(this: Gd<Self>, now_ms: i64, #[opt(default = false)] is_mute_key: bool) {
        tap(&mut this.upcast(), now_ms, is_mute_key);
    }
    #[func(gd_self)]
    fn is_gagged(this: Gd<Self>, speaker: i64) -> bool {
        is_gagged(&this.upcast(), speaker)
    }
    #[func(gd_self)]
    fn is_muted(this: Gd<Self>, speaker: i64) -> bool {
        manager::has(&this.upcast(), "muted", speaker)
    }
    #[func(gd_self)]
    fn set_gag(this: Gd<Self>, speaker: i64, on: bool) {
        change(&mut this.upcast(), speaker, on, false);
    }
    #[func(gd_self)]
    fn set_muted(this: Gd<Self>, speaker: i64, on: bool) {
        change(&mut this.upcast(), speaker, on, true);
    }
}
