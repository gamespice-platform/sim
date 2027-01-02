//! Network and offline signals share local perspective, feed formatting and the same effects.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{
    Obj,
    client::{GSSimHungryClientNode, centre, local},
    flag, monster, obj, whole,
};
use crate::stock::Stock;
use godot::{classes::Time, prelude::*};
static AUDIO: Stock = Stock::new(
    "hungry_presentation.gd",
    &[
        "on_died",
        "on_devour",
        "on_burst",
        "on_throw",
        "on_vote_cue",
        "on_beacon",
        "on_split",
        "on_pickup",
        "on_eject",
    ],
);
static HUD: Stock = Stock::new("hungry_hud.gd", &["note", "vote_countdown", "say", "chat"]);
static CHAT: Stock = Stock::new("gs_chat_client.gd", &["receive", "channel"]);
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimHungryPresentation {
    base: Base<Node>,
}
fn play(p: &Obj, id: StringName) -> i64 {
    if id.is_empty() {
        return 0;
    }
    obj(p, "audio").map_or(0, |mut audio| audio.call("play", vslice![id]).to::<i64>())
}
pub(super) fn sound(p: &mut Obj, name: &str, id: &str) {
    let hook = match name {
        "on_devour" => 2,
        "on_throw" => 8,
        "on_split" => 64,
        "on_pickup" => 128,
        _ => 256,
    };
    if AUDIO.own(p) & hook != 0 {
        p.call(name, &[]);
    } else {
        play(p, StringName::from(id));
    }
}
fn died(p: &mut Obj) {
    if AUDIO.own(p) & 1 != 0 {
        p.call("on_died", &[]);
        return;
    }
    play(p, StringName::from("die"));
    if let Some(mut fx) = obj(p, "fx") {
        fx.call("flash", vslice![StringName::from("threat")]);
    }
}
fn burst(p: &mut Obj, at: Vector2, mine: bool) {
    if AUDIO.own(p) & 4 != 0 {
        p.call("on_burst", vslice![at, mine]);
        return;
    }
    if let Some(mut audio) = obj(p, "audio") {
        audio.call("play_at_2d", vslice![StringName::from("burst"), at]);
    }
    if let Some(mut fx) = obj(p, "fx") {
        fx.call("spawn_2d", vslice![StringName::from("burst"), at]);
        if mine {
            fx.call(
                "spawn",
                vslice![StringName::from("burst_shake"), Transform3D::IDENTITY],
            );
            fx.call("flash", vslice![StringName::from("threat")]);
        }
    }
}
fn beacon(p: &mut Obj, at: Vector2) -> i64 {
    if AUDIO.own(p) & 32 != 0 {
        return p.call("on_beacon", vslice![at]).to();
    }
    obj(p, "audio").map_or(0, |mut audio| {
        audio
            .call("play_at_2d", vslice![StringName::from("beacon"), at])
            .to()
    })
}
fn name(client: &Obj, id: i64) -> GString {
    if let Some(monster) = obj(client, "world").and_then(|world| monster(&world, id)) {
        return monster.get("display_name").stringify();
    }
    if id == 0 {
        GString::from("somebody")
    } else {
        GString::from(format!("Player {id}").as_str())
    }
}
fn value(data: &VarDictionary, key: &str) -> i64 {
    data.get(key).map_or(0, |v| v.to::<i64>())
}
fn note(client: &Obj, kind: i64, data: &VarDictionary) {
    let Some(mut hud) = obj(client, "hud") else {
        return;
    };
    if HUD.own(&hud) & 1 != 0 {
        hud.call("note", vslice![kind, *data]);
        return;
    }
    if !matches!(kind, 9 | 10) {
        return;
    }
    let Some(mut feed) = obj(&hud, "feed") else {
        return;
    };
    let middle = Color::from_rgb(0.7, 0.72, 0.76);
    let mut rows = varray![
        &vdict! {"text"=>&name(client,value(data,"second")),"colour"=>Color::from_rgb(1.,0.85,0.4)},
        &vdict! {"text"=>if kind==10{" devoured "}else{" burst "},"colour"=>middle},
        &vdict! {"text"=>&name(client,value(data,"first")),"colour"=>Color::from_rgb(0.95,0.55,0.5)}
    ];
    if kind == 9 {
        rows.push(
            &vdict! {"text"=>format!(" into {}",value(data,"extra")),"colour"=>middle}.to_variant(),
        );
    }
    feed.call("add_line", vslice![rows]);
}
fn fall(client: &Obj, id: i64, death: Variant) {
    if let Some(mut falls) = obj(client, "renderer").and_then(|renderer| obj(&renderer, "falls")) {
        falls.call("fall", vslice![id, death]);
    }
}
fn killed(client: &mut Obj, id: i64, killer: i64) {
    if obj(client, "sound").is_none() {
        return;
    }
    let Some(mut p) = obj(client, "presentation") else {
        return;
    };
    let me = local(client);
    if id == me {
        died(&mut p);
        client.set("_watching", &killer.to_variant());
    } else if killer == me {
        sound(&mut p, "on_devour", "devour");
    }
}
fn burst_at(client: &Obj, id: i64, by: i64) {
    let Some(mut p) = obj(client, "presentation") else {
        return;
    };
    let me = local(client);
    if me == id || me == by {
        let at = obj(client, "world")
            .and_then(|world| monster(&world, id))
            .map_or(Vector2::ZERO, |m| centre(&m));
        burst(&mut p, at, me == id);
    }
}
fn thrown(client: &Obj, shot: &Obj) {
    if whole(shot, "thrower_id") == local(client)
        && let Some(mut p) = obj(client, "presentation")
    {
        sound(&mut p, "on_throw", "throw");
    }
}
fn cue(client: &mut Obj, kind: i64, data: VarDictionary) {
    note(client, kind, &data);
    let first = value(&data, "first");
    let second = value(&data, "second");
    if kind == 10 {
        fall(client, first, data.get("death").unwrap_or_default());
    }
    if obj(client, "sound").is_none() {
        return;
    }
    match kind {
        10 => killed(client, first, second),
        9 => burst_at(client, first, second),
        7 => {
            if let Some(shot) = data.get("shot").and_then(|v| v.try_to::<Obj>().ok()) {
                thrown(client, &shot);
            }
        }
        _ => {}
    }
}
fn say(hud: &mut Obj, text: GString, colour: Color) {
    if HUD.own(hud) & 4 != 0 {
        hud.call("say", vslice![text, colour]);
        return;
    }
    if let Some(mut feed) = obj(hud, "feed") {
        feed.call("add_text", vslice![text, colour]);
    }
}
fn vote(client: &Obj, info: VarDictionary) {
    let seconds = value(&info, "seconds_left");
    if seconds > 0
        && let Some(mut hud) = obj(client, "hud")
    {
        let runoff = info.get("runoff").is_some_and(|v| v.booleanize());
        if HUD.own(&hud) & 2 != 0 {
            hud.call("vote_countdown", vslice![seconds, runoff]);
        } else if let Some(mut label) = obj(&hud, "vote_label") {
            let title = if runoff { "Runoff" } else { "Mode vote" };
            label.set("text", &format!("{title} in {seconds}…").to_variant());
            let now = Time::singleton().get_ticks_msec() as i64;
            hud.set(
                "_vote_until_msec",
                &(now + if seconds <= 1 { 1000 } else { 1500 }).to_variant(),
            );
        }
    }
    if let Some(mut p) = obj(client, "presentation") {
        let id = StringName::from(&info.get("cue").map_or_else(GString::new, |v| v.stringify()));
        if AUDIO.own(&p) & 16 != 0 {
            p.call("on_vote_cue", vslice![id]);
        } else {
            play(&p, id);
        }
    }
}
fn message(client: &Obj, message: &Obj, channel: StringName) {
    let (Some(mut hud), Some(mut chat)) = (obj(client, "hud"), obj(client, "chat")) else {
        return;
    };
    let chan = if CHAT.own(&chat) & 2 != 0 {
        chat.call("channel", vslice![channel]).try_to::<Obj>().ok()
    } else {
        chat.get("_by_id")
            .to::<VarDictionary>()
            .get(&channel)
            .and_then(|v| v.try_to::<Obj>().ok())
    };
    let colour = chan
        .as_ref()
        .map_or(Color::from_rgb(0.62, 0.78, 1.), |chan| {
            chan.get("colour").to()
        });
    let prefix = chan.map_or_else(String::new, |chan| {
        chan.get("prefix").stringify().to_string()
    });
    let prefix = if prefix.is_empty() {
        prefix
    } else {
        format!("{prefix} ")
    };
    let name = message.get("sender_name").stringify();
    let kind = whole(message, "kind");
    let text = message.get("text").stringify();
    let line = match kind {
        4 => format!("{name} joined"),
        5 => format!("{name} left"),
        _ => text.to_string(),
    };
    let window = obj(client, "presentation").and_then(|p| obj(&p, "chat_window"));
    if matches!(kind, 3..=6) || name.is_empty() {
        let line = GString::from(format!("{prefix}{line}").as_str());
        if let Some(mut window) = window {
            window.call("add_text", vslice![line, Color::from_rgb(0.80, 0.82, 0.86)]);
        } else {
            say(&mut hud, line, colour);
        }
        return;
    }
    let sender = GString::from(format!("{prefix}{name}").as_str());
    if let Some(mut window) = window {
        window.call("add_said", vslice![sender, text, colour]);
    } else if HUD.own(&hud) & 8 != 0 {
        hud.call("chat", vslice![vdict! {"name"=>&sender,"text"=>&text}]);
    } else if !text.is_empty()
        && let Some(mut feed) = obj(&hud, "feed")
    {
        let rows = varray![
            &vdict! {"text"=>format!("{sender}: "),"colour"=>Color::from_rgb(0.72,0.84,1.)},
            &vdict! {"text"=>&text,"colour"=>Color::from_rgb(0.92,0.93,0.95)}
        ];
        feed.call("add_line", vslice![rows]);
    }
}
#[godot_api(secondary)]
impl GSSimHungryClientNode {
    #[func(gd_self)]
    fn _on_cue(this: Gd<Self>, kind: i64, data: VarDictionary) {
        cue(&mut this.upcast(), kind, data)
    }
    #[func(gd_self)]
    fn _on_projectile_thrown(this: Gd<Self>, shot: Obj) {
        thrown(&this.upcast(), &shot)
    }
    #[func(gd_self)]
    fn _on_player_died(this: Gd<Self>, player_id: i64, killer_id: i64) {
        let mut client = this.upcast();
        let death = obj(&client, "world")
            .and_then(|world| monster(&world, player_id))
            .map_or_else(Variant::nil, |monster| monster.get("death"));
        fall(&client, player_id, death);
        killed(&mut client, player_id, killer_id);
    }
    #[func(gd_self)]
    fn _on_monster_burst(this: Gd<Self>, player_id: i64, by_player: i64, _count: i64) {
        burst_at(&this.upcast(), player_id, by_player)
    }
    #[func(gd_self)]
    fn _on_beacon_pulsed(this: Gd<Self>, _player_id: i64, at: Vector2) {
        if let Some(mut p) = obj(&this.upcast(), "presentation") {
            beacon(&mut p, at);
        }
    }
    #[func(gd_self)]
    fn _on_roster_changed(this: Gd<Self>, player_id: i64) {
        let client = this.upcast();
        if obj(&client, "world").is_some_and(|world| monster(&world, player_id).is_none())
            && let Some(mut renderer) = obj(&client, "renderer")
        {
            renderer.call("forget", vslice![player_id]);
        }
    }
    #[func(gd_self)]
    fn _on_chat_wire(this: Gd<Self>, wire: VarDictionary) {
        let Some(mut chat) = obj(&this.upcast(), "chat") else {
            return;
        };
        if CHAT.own(&chat) & 1 != 0 {
            chat.call("receive", vslice![wire]);
            return;
        }
        if !flag(&chat, "_started") {
            chat.call("start", &[]);
        }
        crate::gs_net::chat_client::read(&mut chat, wire, false);
    }
    #[func(gd_self)]
    fn _on_chat_message(this: Gd<Self>, line: Obj, channel_id: StringName) {
        message(&this.upcast(), &line, channel_id)
    }
    #[func(gd_self)]
    fn _on_vote_cue(this: Gd<Self>, info: VarDictionary) {
        vote(&this.upcast(), info)
    }
    #[func(gd_self)]
    fn _on_progress(this: Gd<Self>, state: VarDictionary) {
        let client = this.upcast();
        let Some(mut hud) = obj(&client, "hud") else {
            return;
        };
        let mine = obj(&client, "bridge")
            .is_some_and(|b| whole(&b, "local_player_id") == value(&state, "player_id"));
        let lead = if mine {
            "You earned"
        } else {
            "Somebody earned"
        };
        let text = GString::from(
            format!(
                "{lead} {} ({})",
                state.at("title").stringify(),
                value(&state, "value")
            )
            .as_str(),
        );
        let colour = if mine {
            Color::from_rgb(1., 0.85, 0.40)
        } else {
            Color::from_rgb(0.78, 0.72, 0.58)
        };
        say(&mut hud, text, colour);
    }
}
/// A frame of sound and effects, heard and seen from `at`.
pub(super) fn present(p: &Obj, delta: f64, at: Vector2) {
    let at = Vector3::new(at.x, 0., at.y).to_variant();
    if let Some(mut audio) = obj(p, "audio") {
        audio.set("listener_position", &at);
    }
    if let Some(mut fx) = obj(p, "fx") {
        fx.set("viewer_position", &at);
        crate::gs_fx::manager_frame(&fx, delta);
    }
}
#[godot_api]
impl GSSimHungryPresentation {
    #[func(gd_self)]
    fn present(this: Gd<Self>, delta: f64, listener: Vector2) {
        present(&this.upcast(), delta, listener)
    }
    #[func(gd_self)]
    fn on_devour(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "on_devour");
        sound(&mut this.upcast(), "on_devour", "devour")
    }
    #[func(gd_self)]
    fn on_burst(this: Gd<Self>, at: Vector2, mine: bool) {
        let _entered = crate::stock::entered(&this, "on_burst");
        burst(&mut this.upcast(), at, mine)
    }
    #[func(gd_self)]
    fn on_split(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "on_split");
        sound(&mut this.upcast(), "on_split", "split")
    }
    #[func(gd_self)]
    fn on_eject(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "on_eject");
        sound(&mut this.upcast(), "on_eject", "eject")
    }
    #[func(gd_self)]
    fn on_pickup(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "on_pickup");
        sound(&mut this.upcast(), "on_pickup", "pickup")
    }
    #[func(gd_self)]
    fn on_throw(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "on_throw");
        sound(&mut this.upcast(), "on_throw", "throw")
    }
    #[func(gd_self)]
    fn on_died(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "on_died");
        died(&mut this.upcast())
    }
    #[func(gd_self)]
    fn on_vote_cue(this: Gd<Self>, id: StringName) -> i64 {
        play(&this.upcast(), id)
    }
    #[func(gd_self)]
    fn on_beacon(this: Gd<Self>, at: Vector2) -> i64 {
        let _entered = crate::stock::entered(&this, "on_beacon");
        beacon(&mut this.upcast(), at)
    }
}
