//! Workbench input, paced requests and the local or remote feed.
use crate::stock::Stock;
use godot::classes::{
    Control, Engine, INode, InputEvent, InputEventKey, InputMap, Json, LineEdit, Node, SceneTree,
    TextEdit, Time,
};
use godot::global::Key;
use godot::prelude::*;
type Obj = Gd<Object>;
static HOST: Stock = Stock::new(
    "gs_game_workbench.gd",
    &["is_open", "handle_key", "toggle", "denied_reason"],
);
static FEED: Stock = Stock::new(
    "gs_game_workbench_feed.gd",
    &["tick", "refresh", "_ask", "_show"],
);
static CLIENT: Stock = Stock::new(
    "gs_game_workbench_remote_client.gd",
    &["request", "_pump", "_send"],
);
static REMOTE: Stock = Stock::new(
    "gs_game_workbench_remote.gd",
    &[
        "poll",
        "_tell_access",
        "_send",
        "forget",
        "flags_text",
        "is_owner",
    ],
);
fn field(host: &Obj, key: &str) -> Option<Obj> {
    host.get(key).try_to().ok()
}
fn number(host: &Obj, key: &str) -> i64 {
    host.get(key).try_to().unwrap_or_default()
}
fn table(host: &Obj, key: &str) -> VarDictionary {
    host.get(key).try_to().unwrap_or_default()
}
fn stock(hooks: &Stock, actor: &Obj, mask: u32) -> bool {
    hooks.extends(actor) && hooks.own(actor) & mask == 0
}
fn callback(host: &Obj, key: &str) -> Option<Callable> {
    host.get(key)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}
fn opened(host: &Obj) -> bool {
    field(host, "overlay").is_some_and(|panel| panel.get("visible").booleanize())
}
pub(super) fn typing(host: &Obj, focus: Option<Gd<Control>>) -> bool {
    if let Some(focus) = focus {
        if let Ok(line) = focus.clone().try_cast::<LineEdit>() {
            return line.is_editable();
        }
        if let Ok(text) = focus.try_cast::<TextEdit>() {
            return text.is_editable();
        }
    }
    callback(host, "typing_fn").is_some_and(|typing| typing.call(&[]).booleanize())
}
fn toggle_key(event: &Gd<InputEvent>, action: &StringName) -> bool {
    let Ok(key) = event.clone().try_cast::<InputEventKey>() else {
        return false;
    };
    if key.is_action_pressed_ex(action).exact_match(true).done() {
        return true;
    }
    if !key.is_pressed()
        || key.is_echo()
        || (key.get_physical_keycode() != Key::F8 && key.get_keycode() != Key::F8)
        || key.is_shift_pressed()
        || key.is_ctrl_pressed()
        || key.is_alt_pressed()
        || key.is_meta_pressed()
    {
        return false;
    }
    let map = InputMap::singleton();
    !map.get_actions().iter_shared().any(|name| {
        name != *action
            && !name.to_string().starts_with("ui_")
            && map.event_is_action_ex(&key, &name).exact_match(true).done()
    })
}
fn handle(host: &mut Obj, event: Gd<InputEvent>, focus: Option<Gd<Control>>) -> bool {
    if !toggle_key(&event, &host.get("toggle_action").to()) || typing(host, focus) {
        return false;
    }
    host.call("toggle", &[]);
    true
}
fn issue(host: &mut Obj, message: Obj, peer: i64) {
    let Some(mut net) = field(host, "_net") else {
        return;
    };
    let response = super::layers::send(&mut net, message, peer);
    if let Some(status) = object(&response)
        && !status.get("ok").booleanize()
        && let Some(mut log) = field(host, "_log_script")
    {
        let why = field(&status, "error").map_or(Variant::nil(), |error| error.get("message"));
        let mut data = vdict! {"why"=>why};
        if peer != 0 {
            data.set("peer", peer);
        }
        log.call(
            if peer == 0 { "debug" } else { "warn" },
            vslice!["game.workbench", "workbench frame not sent", data],
        );
    }
}
fn object(value: &Variant) -> Option<Obj> {
    value.try_to().ok()
}
fn message(host: &Obj, kind: i64) -> Option<Obj> {
    let mut out = object(&field(host, "_factory")?.call("new", &[]))?;
    out.set("kind", &kind.to_variant());
    Some(out)
}
fn pump(host: &mut Obj) {
    let now = Time::singleton().get_ticks_msec() as i64;
    let last = number(host, "_tokens_ms");
    let rate = crate::game_frame::num(host, "pace_per_sec");
    let burst = crate::game_frame::num(host, "pace_burst");
    let mut tokens = if last == 0 {
        burst
    } else {
        burst.min(crate::game_frame::num(host, "_tokens") + (now - last) as f64 * 0.001 * rate)
    };
    host.set("_tokens_ms", &now.to_variant());
    let free = host.get("owner").booleanize() || rate <= 0.;
    let mut queue = host.get("_queue");
    while !queue.call("is_empty", &[]).booleanize() && (free || tokens >= 1.) {
        if !free {
            tokens -= 1.;
        }
        host.set("_tokens", &tokens.to_variant());
        let Some(out) = object(&queue.call("pop_front", &[])) else {
            break;
        };
        if CLIENT.own(host) & 4 != 0 {
            host.call("_send", vslice![out]);
        } else {
            issue(host, out, 0);
        }
    }
    host.set("_tokens", &tokens.to_variant());
    if queue.call("is_empty", &[]).booleanize() || host.get("_pumping").booleanize() {
        return;
    }
    let Some(mut tree) = Engine::singleton()
        .get_main_loop()
        .and_then(|loop_| loop_.try_cast::<SceneTree>().ok())
    else {
        return;
    };
    if let Some(mut timer) = tree.create_timer_ex(0.1).ignore_time_scale(true).done() {
        host.set("_pumping", &true.to_variant());
        timer.connect("timeout", &host.callable("_pump_again"));
    }
}
fn request(host: &mut Obj, req: VarDictionary) -> i64 {
    let seq = number(host, "_seq") + 1;
    host.set("_seq", &seq.to_variant());
    if let Some(mut out) = message(host, 1) {
        out.set("seq", &seq.to_variant());
        out.set("text", &Json::stringify(&req.to_variant()).to_variant());
        host.get("_queue").call("append", vslice![out]);
        if CLIENT.own(host) & 2 != 0 {
            host.call("_pump", &[]);
        } else {
            pump(host);
        }
    }
    number(host, "_seq")
}
fn ask(feed: &mut Obj, from: i64) {
    let Some(mut client) = field(feed, "_client") else {
        return;
    };
    let req = vdict! {"op"=>"feed","from"=>from};
    let seq = if stock(&CLIENT, &client, 1) {
        request(&mut client, req)
    } else {
        client.call("request", vslice![req]).to()
    };
    table(feed, "_quiet").set(seq, true);
    feed.set("_seq", &seq.to_variant());
}
fn show(feed: &mut Obj, players: VarArray, maps: VarArray, current: GString) {
    let Some(mut panel) = field(feed, "_panel") else {
        return;
    };
    if panel.has_method("set_players") && feed.get("_shown_players") != players.to_variant() {
        feed.set(
            "_shown_players",
            &players.to_variant().call("duplicate", vslice![true]),
        );
        panel.call("set_players", vslice![players]);
    }
    let both = varray![maps, current].to_variant();
    if panel.has_method("set_maps") && feed.get("_shown_maps") != both {
        feed.set("_shown_maps", &both.call("duplicate", vslice![true]));
        panel.call("set_maps", vslice![maps, current]);
    }
}
fn refresh(feed: &mut Obj) {
    let client = field(feed, "_client");
    feed.set(
        "_wait",
        &(if client.is_some() { 5.0 } else { 2.0 }).to_variant(),
    );
    if field(feed, "_panel").is_none() {
        return;
    }
    if let Some(client) = client {
        if number(feed, "_seq") == 0 && client.get("allowed").booleanize() {
            feed.set("_players", &VarArray::new().to_variant());
            feed.set("_maps", &VarArray::new().to_variant());
            if FEED.own(feed) & 4 != 0 {
                feed.call("_ask", vslice![0]);
            } else {
                ask(feed, 0);
            }
        }
    } else if let Some(local) = callback(feed, "_local")
        && let Ok(data) = local.call(&[]).try_to::<VarDictionary>()
    {
        let players = data
            .get("players")
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        let maps = data
            .get("maps")
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        let current = data
            .get("current")
            .map_or_else(GString::new, |v| v.stringify());
        if FEED.own(feed) & 8 != 0 {
            feed.call("_show", vslice![players, maps, current]);
        } else {
            show(feed, players, maps, current);
        }
    }
}
fn tick(feed: &mut Obj, delta: f64) {
    let wait = crate::game_frame::num(feed, "_wait") - delta;
    feed.set("_wait", &wait.to_variant());
    if wait <= 0. {
        if FEED.own(feed) & 2 != 0 {
            feed.call("refresh", &[]);
        } else {
            refresh(feed);
        }
    }
}

fn access(remote: &mut Obj, peer: i64, flags: GString) {
    table(remote, "_known").set(peer, &flags);
    let Some(mut out) = message(remote, 3) else {
        return;
    };
    let owns = remote.call("is_owner", vslice![peer]).booleanize();
    out.set("allowed", &(!flags.is_empty()).to_variant());
    out.set("flags", &flags.to_variant());
    out.set("text", &(if owns { "owner" } else { "" }).to_variant());
    if REMOTE.own(remote) & 4 != 0 {
        remote.call("_send", vslice![out, peer]);
    } else {
        issue(remote, out, peer);
    }
}
fn sweep(remote: &mut Obj) {
    let now = callback(remote, "now_fn")
        .map_or(0, |now| now.call(&[]).try_to::<i64>().unwrap_or_default());
    if now - number(remote, "_last_sweep") < 1000 {
        return;
    }
    remote.set("_last_sweep", &now.to_variant());
    let mut known = table(remote, "_known");
    let mut owners = table(remote, "_owners");
    let linked = callback(remote, "connected_fn");
    for id in known.keys_array().iter_shared() {
        let peer = id.to::<i64>();
        if linked
            .as_ref()
            .is_some_and(|f| !f.call(vslice![peer]).booleanize())
        {
            if REMOTE.own(remote) & 8 != 0 {
                remote.call("forget", vslice![peer]);
            } else {
                known.remove(peer);
                owners.remove(peer);
            }
        } else {
            let flags = remote.call("flags_text", vslice![peer]).to::<GString>();
            if flags.to_variant() != known.at(peer) {
                if REMOTE.own(remote) & 2 != 0 {
                    remote.call("_tell_access", vslice![peer]);
                } else {
                    access(remote, peer, flags);
                }
            }
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimGameWorkbench {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimGameWorkbench {
    fn process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        if let Some(mut remote) = field(&host, "remote_server") {
            if stock(&REMOTE, &remote, 1) {
                sweep(&mut remote);
            } else {
                remote.call("poll", &[]);
            }
        }
        if let Some(mut feed) = field(&host, "_feed") {
            let open = if HOST.own(&host) & 1 != 0 {
                host.call("is_open", &[]).booleanize()
            } else {
                opened(&host)
            };
            if open {
                if stock(&FEED, &feed, 1) {
                    tick(&mut feed, delta);
                } else {
                    feed.call("tick", vslice![delta]);
                }
            }
        }
        if host.get("running_http").booleanize()
            && let Some(mut http) = field(&host, "http")
        {
            super::http::workbench(&mut http);
        }
    }
    fn input(&mut self, event: Gd<InputEvent>) {
        let node = self.to_gd().upcast::<Node>();
        let mut host = node.clone().upcast::<Object>();
        if !toggle_key(&event, &host.get("toggle_action").to()) {
            return;
        }
        let Some(mut viewport) = node.get_viewport() else {
            return;
        };
        let focus = viewport.gui_get_focus_owner();
        if field(&host, "overlay").is_none() && !host.get("_panel_pending").booleanize() {
            if typing(&host, focus) {
                return;
            }
            let why = host.call("denied_reason", &[]);
            if let Some(mut log) = field(&host, "_log_script") {
                log.call(
                    "warn",
                    vslice![
                        "game.workbench",
                        "workbench key pressed but no panel",
                        vdict! {"reason"=>why}
                    ],
                );
            }
            host.emit_signal("denied", &[why]);
        } else {
            let did = if HOST.own(&host) & 2 != 0 {
                host.call("handle_key", vslice![event, focus]).booleanize()
            } else {
                handle(&mut host, event, focus)
            };
            if !did {
                return;
            }
        }
        viewport.set_input_as_handled();
    }
}
#[godot_api]
impl GSSimGameWorkbench {
    #[func(gd_self)]
    fn is_open(this: Gd<Self>) -> bool {
        opened(&this.upcast())
    }
    #[func(gd_self)]
    fn handle_key(
        this: Gd<Self>,
        event: Gd<InputEvent>,
        #[opt(default=None)] focus_owner: Option<Gd<Control>>,
    ) -> bool {
        handle(&mut this.upcast(), event, focus_owner)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimWorkbenchFeed {}
#[godot_api]
impl GSSimWorkbenchFeed {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, delta: f64) {
        tick(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn refresh(this: Gd<Self>) {
        refresh(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _ask(this: Gd<Self>, from: i64) {
        ask(&mut this.upcast(), from);
    }
    #[func(gd_self)]
    fn _show(this: Gd<Self>, players: VarArray, maps: VarArray, current: GString) {
        show(&mut this.upcast(), players, maps, current);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimWorkbenchClient {}
#[godot_api]
impl GSSimWorkbenchClient {
    #[func(gd_self)]
    fn _on_message(this: Gd<Self>, message: Obj) {
        client_message(&mut this.upcast(), &message);
    }
    #[func(gd_self)]
    fn handle_message(this: Gd<Self>, m: Obj) {
        client_message(&mut this.upcast(), &m);
    }
    #[func(gd_self)]
    fn request(this: Gd<Self>, req: VarDictionary) -> i64 {
        request(&mut this.upcast(), req)
    }
    #[func(gd_self)]
    fn _pump(this: Gd<Self>) {
        pump(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _pump_again(this: Gd<Self>) {
        let mut host = this.upcast::<Object>();
        host.set("_pumping", &false.to_variant());
        pump(&mut host);
    }
    #[func(gd_self)]
    fn _send(this: Gd<Self>, m: Obj) {
        issue(&mut this.upcast(), m, 0);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimWorkbenchRemote {}
#[godot_api]
impl GSSimWorkbenchRemote {
    #[func(gd_self)]
    fn _on_message(this: Gd<Self>, message: Obj) {
        server_message(&mut this.upcast(), &message);
    }
    #[func(gd_self)]
    fn handle_message(this: Gd<Self>, m: Obj) {
        server_message(&mut this.upcast(), &m);
    }
    #[func(gd_self)]
    fn poll(this: Gd<Self>) {
        sweep(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _tell_access(this: Gd<Self>, peer: i64) {
        let mut remote = this.upcast::<Object>();
        let flags = remote.call("flags_text", vslice![peer]).to();
        access(&mut remote, peer, flags);
    }
    #[func(gd_self)]
    fn _send(this: Gd<Self>, out: Obj, peer: i64) {
        issue(&mut this.upcast(), out, peer);
    }
}

fn client_message(host: &mut Obj, m: &Obj) {
    let text = m.get("text").to::<GString>();
    match number(m, "kind") {
        3 => {
            let was = host.get("allowed").booleanize();
            let allowed = m.get("allowed").booleanize();
            host.set("allowed", &allowed.to_variant());
            host.set(
                "owner",
                &(allowed && text.to_string() == "owner").to_variant(),
            );
            if !allowed {
                host.get("_queue").call("clear", &[]);
            }
            let flags = if allowed {
                m.get("flags").call("split", vslice![",", false])
            } else {
                PackedStringArray::new().to_variant()
            };
            host.set("flags", &flags);
            if was != allowed {
                host.emit_signal("access_changed", &[allowed.to_variant()]);
            }
        }
        2 => {
            let parsed = godot::classes::Json::parse_string(&text);
            let Ok(row) = parsed.try_to::<VarDictionary>() else {
                return;
            };
            let seq = m.get("seq");
            host.emit_signal("replied", &[seq.clone(), parsed]);
            if !row.get("ok").is_some_and(|v| v.booleanize()) {
                let why = row
                    .get("error")
                    .and_then(|v| v.try_to::<VarDictionary>().ok())
                    .and_then(|d| d.get("message"))
                    .unwrap_or_else(|| "refused".to_variant());
                host.emit_signal("refused", &[seq, why.stringify().to_variant()]);
            }
        }
        _ => {}
    }
}
fn server_message(host: &mut Obj, m: &Obj) {
    let peer = number(m, "sender_peer_id");
    if peer <= 0 {
        return;
    }
    let text = m.get("text");
    match number(m, "kind") {
        0 => {
            if host.get("owner_proof").booleanize() && text.booleanize() {
                host.call("_claim", vslice![peer, text]);
            }
            if REMOTE.own(host) & 2 != 0 {
                host.call("_tell_access", vslice![peer]);
            } else {
                let flags = host.call("flags_text", vslice![peer]).to::<GString>();
                access(host, peer, flags);
            }
        }
        1 => {
            let result = host.call("_serve_request", vslice![peer, text]);
            host.call("_reply", vslice![peer, m.get("seq"), result]);
        }
        _ => {}
    }
}
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    static HOST: Stock = Stock::new(
        "gs_game_workbench_remote.gd",
        &["_on_message", "handle_message"],
    );
    static VIEW: Stock = Stock::new(
        "gs_game_workbench_remote_client.gd",
        &["_on_message", "handle_message"],
    );
    let (Some(mut host), Some(method), Ok(message)) = (
        handler.object(),
        handler.method_name(),
        message.try_to::<Obj>(),
    ) else {
        return false;
    };
    if method != "_on_message" {
        return false;
    }
    if stock(&HOST, &host, 3) {
        server_message(&mut host, &message);
    } else if stock(&VIEW, &host, 3) {
        client_message(&mut host, &message);
    } else {
        return false;
    }
    true
}
