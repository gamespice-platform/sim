//! Radio clock, drift correction and input.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod station;
use crate::{
    game_frame::{float, num, obj},
    stock::Stock,
};
use godot::{
    classes::{
        AudioServer, AudioStreamPlayer, IPanelContainer, InputEvent, InputMap, PanelContainer, Time,
    },
    prelude::*,
};
type Obj = Gd<Object>;
static CLIENT: Stock = Stock::new(
    "gs_radio_client.gd",
    &[
        "tick",
        "handle_input",
        "_clock",
        "expected_position",
        "_halt_sink",
        "_prefetch_next",
        "tune_in",
        "tune_out",
        "now_playing",
    ],
);
static SINK: Stock = Stock::new(
    "gs_radio_sink_godot.gd",
    &["play", "position", "is_playing", "stop"],
);
static HUD: Stock = Stock::new("gs_radio_hud.gd", &["_update_progress"]);
fn clock(client: &mut Obj) -> f64 {
    if CLIENT.own(client) & 4 != 0 {
        return client.call("_clock", &[]).to();
    }
    steady(client)
}
/// `clock` if the host set one, else seconds since the engine started.
fn steady(client: &Obj) -> f64 {
    let clock = client.get("clock").to::<Callable>();
    if clock.is_valid() {
        float(&clock.callv(&varray![]))
    } else {
        Time::singleton().get_ticks_msec() as f64 / 1000.
    }
}
fn position(client: &mut Obj) -> f64 {
    if CLIENT.own(client) & 8 != 0 {
        return client.call("expected_position", &[]).to();
    }
    num(client, "_anchor_pos") + clock(client) - num(client, "_anchor_t")
}
fn player(sink: &Obj, mask: u32) -> Option<Gd<AudioStreamPlayer>> {
    if !SINK.extends(sink) || SINK.own(sink) & mask != 0 {
        return None;
    }
    sink.get("player").try_to().ok()
}
fn halt(client: &mut Obj) {
    if CLIENT.own(client) & 16 != 0 {
        client.call("_halt_sink", &[]);
        return;
    }
    if let Some(mut sink) = obj(client, "sink") {
        if let Some(mut player) = player(&sink, 8) {
            player.stop();
        } else {
            sink.call("stop", &[]);
        }
    }
    client.set("_playing_id", &"".to_variant());
    client.emit_signal("track_stopped", &[]);
}
fn play(client: &Obj, sink: &mut Obj, at: f64) {
    let stream = client.get("_stream");
    if let Some(mut player) = player(sink, 1) {
        player.set("stream", &stream);
        player.play_ex().from_position(at.max(0.) as f32).done();
    } else {
        sink.call("play", vslice![stream, at]);
    }
}
fn online(client: &Obj) -> bool {
    client.get("poll_schedule").booleanize() && !client.get("base_url").stringify().is_empty()
}
/// Starts or stops listening; a repeat does nothing.
fn tune(client: &mut Obj, on: bool) {
    if client.get("tuned").booleanize() == on {
        return;
    }
    client.set("tuned", &on.to_variant());
    if on {
        client.call("_apply_volume", &[]);
    } else {
        halt(client);
        client.set("_ready_id", &"".to_variant());
        client.set("_stream", &Variant::nil());
    }
    client.emit_signal("tuned_changed", vslice![on]);
    if on && online(client) {
        // What was known before tuning out is stale; wait for the station's answer.
        client.set("_now", &VarDictionary::new().to_variant());
        client.call("_poll", &[]);
    }
}
fn input(client: &mut Obj, event: &Gd<InputEvent>) -> bool {
    let hooks = CLIENT.own(client);
    if hooks & 2 != 0 {
        return client.call("handle_input", vslice![*event]).booleanize();
    }
    for (field, echo) in [
        ("action_toggle", false),
        ("action_mute", false),
        ("action_volume_up", true),
        ("action_volume_down", true),
    ] {
        let key = StringName::from(&client.get(field).stringify());
        if !InputMap::singleton().has_action(&key)
            || !event.is_action_pressed_ex(&key).allow_echo(echo).done()
        {
            continue;
        }
        match field {
            "action_toggle" => {
                let tuned = !client.get("tuned").booleanize();
                if hooks & (if tuned { 64 } else { 128 }) != 0 {
                    client.call(if tuned { "tune_in" } else { "tune_out" }, &[]);
                    return true;
                }
                tune(client, tuned);
            }
            "action_mute" => {
                let muted = !client.get("muted").booleanize();
                client.set("muted", &muted.to_variant());
            }
            _ => {
                let change = if field == "action_volume_up" { 1. } else { -1. };
                let level = (num(client, "volume") + change * num(client, "step")).clamp(0., 1.);
                client.set("volume", &level.to_variant());
            }
        }
        return true;
    }
    false
}
fn tick(client: &mut Obj) {
    if !client.get("tuned").booleanize() {
        return;
    }
    let now = clock(client);
    let schedule = client.get("_now").to::<VarDictionary>();
    let id = schedule
        .get("id")
        .map_or_else(GString::new, |v| v.stringify());
    let duration = schedule.get("duration").map_or(0., |v| float(&v));
    let over = !id.is_empty() && position(client) >= duration;
    let due = if over {
        1.
    } else {
        num(client, "poll_interval_sec")
    };
    if online(client)
        && !client.get("_polling").booleanize()
        && now - num(client, "_last_poll") >= due
    {
        client.call("_poll", &[]);
    }
    if id.is_empty() {
        return;
    }
    let at = position(client);
    let playing = client.get("_playing_id").stringify();
    if over {
        if !playing.is_empty() {
            halt(client);
        }
        return;
    }
    if CLIENT.own(client) & 32 != 0 {
        client.call("_prefetch_next", vslice![at]);
    } else if let Some(next) = schedule
        .get("next")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .filter(|v| v.contains_key("id"))
        && client.get("_prefetching").stringify().is_empty()
        && duration - at <= num(client, "prefetch_sec")
        && now >= num(client, "_retry_at")
        && !client
            .get("_streams")
            .to::<VarDictionary>()
            .contains_key(&next.at("id").stringify())
    {
        client.call("_prefetch_next", vslice![at]);
    }
    let Some(mut sink) = obj(client, "sink") else {
        return;
    };
    if playing == id {
        if at < 0. {
            halt(client);
            return;
        }
        let (active, pos) = if let Some(player) = player(&sink, 6) {
            (
                player.is_playing(),
                f64::from(player.get_playback_position())
                    + AudioServer::singleton().get_time_since_last_mix(),
            )
        } else {
            (
                sink.call("is_playing", &[]).booleanize(),
                float(&sink.call("position", &[])),
            )
        };
        if !active || (pos - at).abs() > num(client, "drift_threshold_sec") {
            let count = client.get("resyncs").to::<i64>() + 1;
            client.set("resyncs", &count.to_variant());
            play(client, &mut sink, at);
        }
    } else {
        if client.get("_ready_id").stringify() != id
            && client.get("_loading").stringify().is_empty()
            && now >= num(client, "_retry_at")
        {
            client.call("_load_current", &[]);
        }
        if client.get("_ready_id").stringify() == id && at >= 0. {
            play(client, &mut sink, at);
            client.set("_playing_id", &id.to_variant());
            client.emit_signal("track_started", vslice![schedule]);
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimRadioNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimRadioNode {
    fn process(&mut self, _delta: f64) {
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if CLIENT.own(&client) & 1 != 0 {
            client.call("tick", &[]);
        } else {
            tick(&mut client);
        }
    }
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if client.get("bind_input").booleanize()
            && input(&mut client, &event)
            && let Some(mut viewport) = client.cast::<Node>().get_viewport()
        {
            viewport.set_input_as_handled();
        }
    }
}
#[godot_api]
impl GSSimRadioNode {
    #[func(gd_self)]
    fn handle_input(this: Gd<Self>, event: Gd<InputEvent>) -> bool {
        let _entered = crate::stock::entered(&this, "handle_input");
        input(&mut this.upcast(), &event)
    }
    #[func(gd_self)]
    fn _clock(this: Gd<Self>) -> f64 {
        steady(&this.upcast())
    }
    /// Starts listening. Call it from a user gesture.
    #[func(gd_self)]
    fn tune_in(this: Gd<Self>) {
        tune(&mut this.upcast(), true);
    }
    #[func(gd_self)]
    fn tune_out(this: Gd<Self>) {
        tune(&mut this.upcast(), false);
    }
    #[func(gd_self)]
    fn tick(this: Gd<Self>) {
        tick(&mut this.upcast());
    }
    #[func(gd_self)]
    fn expected_position(this: Gd<Self>) -> f64 {
        let _entered = crate::stock::entered(&this, "expected_position");
        position(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _halt_sink(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_halt_sink");
        halt(&mut this.upcast());
    }
}
fn time(seconds: i32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
fn progress(hud: &mut Obj, client: &mut Option<Obj>) {
    if HUD.own(hud) != 0 {
        hud.call("_update_progress", &[]);
        return;
    }
    let duration = client
        .as_mut()
        .and_then(|c| {
            let schedule = if CLIENT.own(c) & 256 != 0 {
                c.call("now_playing", &[])
            } else {
                c.get("_now")
            };
            schedule.to::<VarDictionary>().get("duration")
        })
        .map_or(0., |v| float(&v));
    let Some(mut bar) = obj(hud, "progress") else {
        return;
    };
    let pos = if duration > 0. {
        client
            .as_mut()
            .map_or(0., |c| position(c).clamp(0., duration))
    } else {
        0.
    };
    let max = duration.max(0.001);
    if num(&bar, "max_value") != max {
        bar.set("max_value", &max.to_variant());
    }
    if num(&bar, "value") != pos {
        bar.set("value", &pos.to_variant());
    }
    let secs = if duration > 0. {
        Vector2i::new(pos as i32, duration as i32)
    } else {
        Vector2i::new(-1, -1)
    };
    if hud.get("_tip_secs").to::<Vector2i>() != secs {
        hud.set("_tip_secs", &secs.to_variant());
        let text = if duration > 0. {
            format!("{} / {}", time(secs.x), time(secs.y))
        } else {
            String::new()
        };
        hud.set("tooltip_text", &text.to_variant());
    }
}

#[derive(GodotClass)]
#[class(base=PanelContainer,init)]
pub struct GSSimRadioHudNode {
    base: Base<PanelContainer>,
}
#[godot_api]
impl IPanelContainer for GSSimRadioHudNode {
    fn process(&mut self, _delta: f64) {
        let mut hud = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let mut client = obj(&hud, "client");
        progress(&mut hud, &mut client);
        let (Some(client), Some(mut volume), Some(mut mute)) =
            (client, obj(&hud, "volume_slider"), obj(&hud, "mute_button"))
        else {
            return;
        };
        let muted = client.get("muted");
        let level = num(&client, "volume");
        if !godot::global::is_equal_approx(num(&volume, "value"), level)
            || mute.get("button_pressed") != muted
        {
            hud.set("_syncing", &true.to_variant());
            volume.set("value", &level.to_variant());
            mute.set("button_pressed", &muted);
            hud.set("_syncing", &false.to_variant());
        }
    }
}
#[godot_api]
impl GSSimRadioHudNode {
    #[func(gd_self)]
    fn _update_progress(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_update_progress");
        let mut hud = this.upcast::<Object>();
        let mut client = obj(&hud, "client");
        progress(&mut hud, &mut client);
    }
}
