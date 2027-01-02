//! Replay clock and killcam input.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::play::GSSimReplayPlay;
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{
    classes::{InputEvent, InputMap, Time, Tween},
    prelude::*,
};
type Obj = Gd<Object>;
static PLAYER: Stock = Stock::new("gs_replay_player.gd", &["poll", "_now", "_play_to"]);
fn poll(player: &mut Obj) -> i64 {
    let hooks = PLAYER.own(player);
    let clock = player.get("now_fn").to::<Callable>();
    let now = if hooks & 2 != 0 {
        player.call("_now", &[]).to()
    } else if clock.is_valid() {
        crate::game_frame::float(&clock.callv(&varray![]))
    } else {
        Time::singleton().get_ticks_usec() as f64 / 1e6
    };
    let delta = now - num(player, "_last_now");
    player.set("_last_now", &now.to_variant());
    if !player.get("_playing").booleanize()
        || player.get("_paused").booleanize()
        || player.get("_done").booleanize()
    {
        return 0;
    }
    let Some(header) = obj(player, "file").and_then(|f| obj(&f, "header")) else {
        return 0;
    };
    let pos =
        num(player, "_pos") + delta.max(0.) * num(&header, "tick_rate") * num(player, "_speed");
    player.set("_pos", &pos.to_variant());
    let target = pos.floor() as i64;
    if hooks & 4 != 0 {
        return player.call("_play_to", vslice![target]).to();
    }
    player
        .get("_native")
        .try_to::<Gd<GSSimReplayPlay>>()
        .map_or(0, |native| {
            GSSimReplayPlay::emit_through(native, player.clone(), target)
        })
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimReplayPlayerNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimReplayPlayerNode {
    fn process(&mut self, _delta: f64) {
        let mut player = self.to_gd().upcast::<Object>();
        if !player.get("auto_process").booleanize() {
            return;
        }
        let _free = self.base_mut();
        if PLAYER.own(&player) & 1 != 0 {
            player.call("poll", &[]);
        } else {
            poll(&mut player);
        }
    }
}
#[godot_api]
impl GSSimReplayPlayerNode {
    #[func(gd_self)]
    fn poll(this: Gd<Self>) -> i64 {
        poll(&mut this.upcast())
    }
}
static CAM: Stock = Stock::new("gs_killcam.gd", &["request_skip", "skip", "_finish"]);
static BANNER: Stock = Stock::new("gs_killcam_banner.gd", &["dismiss", "set_progress"]);
pub(crate) fn finish(cam: &mut Gd<Node>, skipped: bool) {
    if CAM.own(cam) & 4 != 0 {
        cam.call("_finish", vslice![skipped]);
        return;
    }
    cam.set("state", &0i64.to_variant());
    if let Some(mut banner) = obj(&cam.clone().upcast(), "banner") {
        let skip = Callable::from_object_method(cam, "request_skip");
        if banner.is_connected("skip_pressed", &skip) {
            banner.disconnect("skip_pressed", &skip);
        }
        if !BANNER.extends(&banner) || BANNER.own(&banner) & 1 != 0 {
            banner.call("dismiss", &[]);
        } else {
            if let Ok(mut tween) = banner.get("_tween").try_to::<Gd<Tween>>() {
                tween.kill();
            }
            banner.set("visible", &false.to_variant());
        }
    }
    cam.emit_signal("finished", vslice![skipped]);
}
fn request(cam: &mut Gd<Node>) {
    let hooks = CAM.own(cam);
    if hooks & 1 != 0 {
        cam.call("request_skip", &[]);
        return;
    }
    if !cam.get("skip_allowed").booleanize() {
        return;
    }
    if hooks & 2 != 0 {
        cam.call("skip", &[]);
    } else if cam.get("state").to::<i64>() != 0 {
        finish(cam, true);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimKillcamNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimKillcamNode {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let mut cam = self.to_gd().upcast::<Node>();
        if cam.get("state").to::<i64>() == 0
            || event.is_echo()
            || num(&cam.clone().upcast(), "_shown") < num(&cam.clone().upcast(), "skip_grace")
        {
            return;
        }
        let _free = self.base_mut();
        for action in cam.get("skip_actions").to::<PackedStringArray>().as_slice() {
            let key = StringName::from(action);
            if InputMap::singleton().has_action(&key) && event.is_action_pressed(&key) {
                if let Some(mut vp) = cam.get_viewport() {
                    vp.set_input_as_handled();
                }
                request(&mut cam);
                return;
            }
        }
    }
}
#[godot_api]
impl GSSimKillcamNode {
    #[func(gd_self)]
    fn request_skip(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "request_skip");
        request(&mut this.upcast());
    }
    #[func(gd_self)]
    fn skip(this: Gd<Self>) {
        let mut cam = this.upcast::<Node>();
        if cam.get("state").to::<i64>() != 0 {
            finish(&mut cam, true);
        }
    }
    #[func(gd_self)]
    fn _finish(this: Gd<Self>, skipped: bool) {
        let _entered = crate::stock::entered(&this, "_finish");
        finish(&mut this.upcast(), skipped);
    }
}
