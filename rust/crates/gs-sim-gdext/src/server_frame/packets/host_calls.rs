//! Hosted solo requests share the regular game envelope. The process proof
//! is checked before any command or game-specific callback is invoked.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Stock, obj, reply, send, whole};
use crate::{
    game_frame::GSSimGameFrameNode,
    gs_net::moderation::{fail, success},
    net_glue::flag,
    server_frame::console,
};
use godot::{
    builtin::AnyArray,
    classes::{Node, Time},
    prelude::*,
};
static HOST: Stock = Stock::new("gs_game_sim_host.gd", &["_on_reply", "call_server"]);
static SERVER: Stock = Stock::new(
    "gs_game_sim_server.gd",
    &["_on_call", "_run_call", "_map_rows", "_change_map"],
);
static CONSOLE: Stock = Stock::new("gs_console_registry.gd", &["cvar_names", "command_names"]);
fn text(data: &VarDictionary, key: &str) -> GString {
    data.get(key).map_or_else(GString::new, |v| v.stringify())
}
fn number(data: &VarDictionary, key: &str) -> i64 {
    data.get(key)
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or_default()
}
fn answer(host: &mut Obj, payload: VarDictionary) {
    let id = number(&payload, "id");
    let mut pending = host.get("_answers").to::<VarDictionary>();
    if pending.contains_key(id) {
        pending.set(id, &payload);
    }
}
fn begin(host: &mut Obj, op: GString, args: VarDictionary) -> i64 {
    let Some(mut link) = obj(host, "link").filter(|_| flag(host, "up")) else {
        return 0;
    };
    let id = whole(host, "_last_call") + 1;
    host.set("_last_call", &id.to_variant());
    let mut pending = host.get("_answers").to::<VarDictionary>();
    pending.set(id, &Variant::nil());
    let payload = vdict! {"id"=>id,"proof"=>&host.get("proof"),"op"=>&op,"args"=>&args};
    if !reply(
        &mut link,
        &StringName::from("gs_game.host_call"),
        payload,
        0,
    ) {
        pending.remove(id);
        return 0;
    }
    id
}
fn finish(host: &Obj, id: i64, op: &GString) -> Option<Obj> {
    let Some(answer) = host
        .get("_answers")
        .to::<VarDictionary>()
        .remove(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return fail(
            "state",
            &format!("the server process did not answer {op}"),
            "",
        );
    };
    if !answer.get("ok").is_some_and(|v| v.booleanize()) {
        let why = answer
            .get("why")
            .map_or_else(|| "refused".to_string(), |v| v.stringify().to_string());
        return fail("invalid", &why, "");
    }
    success(answer.get("value").unwrap_or_default())
}
fn output(server: &mut Obj, peer: i64, id: i64, result: Option<Obj>) {
    let ok = result.as_ref().is_some_and(|r| flag(r, "ok"));
    let why = if ok {
        GString::new()
    } else {
        result
            .as_ref()
            .and_then(|r| obj(r, "error"))
            .map_or_else(GString::new, |err| err.get("message").stringify())
    };
    let value = if ok {
        result.map_or_else(Variant::nil, |r| r.get("_value"))
    } else {
        Variant::nil()
    };
    send(
        server,
        peer,
        &StringName::from("gs_game.host_reply"),
        vdict! {"id"=>id,"ok"=>ok,"why"=>&why,"value"=>&value},
        0,
    );
}
fn names(console: &mut Obj) -> VarArray {
    let mut out = VarArray::new();
    let hooks = CONSOLE.own(console);
    for (bit, method, field) in [
        (1, "cvar_names", "_cvars"),
        (2, "command_names", "_commands"),
    ] {
        let mut names = if hooks & bit != 0 {
            console
                .call(method, &[])
                .to::<PackedStringArray>()
                .as_slice()
                .to_vec()
        } else {
            console
                .get(field)
                .to::<VarDictionary>()
                .keys_array()
                .iter_shared()
                .map(|v| v.stringify())
                .collect()
        };
        names.sort_by_cached_key(ToString::to_string);
        for name in names {
            let text = name.to_string();
            if text.starts_with("bot_") || text.contains("_bot_") {
                out.push(&name.to_variant());
            }
        }
    }
    out
}
fn line(console: &mut Obj, line: &GString) -> Option<Obj> {
    let mut context = console::context(console, &GString::new(), &PackedStringArray::new(), None)?;
    let rows = VarArray::new();
    let mut answers = rows.clone();
    let capture = Callable::from_fn("gs_game.host_reply", move |args: &[&Variant]| {
        if let Some(value) = args.first() {
            answers.push(*value);
        }
        Variant::nil()
    });
    context.set("reply_sink", &capture.to_variant());
    console::execute(console, line, Some(&context));
    success(rows.to_variant())
}
fn maps(host: &mut Obj) -> AnyArray {
    if SERVER.own(host) & 4 != 0 {
        return host.call("_map_rows", &[]).to();
    }
    let Some(mut game) = obj(host, "_module").and_then(|module| obj(&module, "game")) else {
        return crate::any_dict::no_array();
    };
    for method in [
        "map_rows",
        "course_rows",
        "layout_rows",
        "bowl_rows",
        "house_rows",
        "mountain_rows",
    ] {
        if !game.has_method(method) {
            continue;
        }
        let rows = if method == "bowl_rows" {
            let workshop_index = game.get("workshop_index");
            game.call(method, vslice![workshop_index])
        } else {
            game.call(method, &[])
        };
        if let Ok(rows) = rows.try_to::<AnyArray>() {
            return rows;
        }
    }
    crate::any_dict::no_array()
}
fn action(host: &mut Obj, server: &Obj, op: &GString, args: &VarDictionary) -> Option<Obj> {
    match op.to_string().as_str() {
        "line" => line(&mut obj(server, "console")?, &text(args, "line")),
        "names" => success(names(&mut obj(server, "console")?).to_variant()),
        "rows" => success(maps(host).to_variant()),
        _ => fail("unsupported", &format!("no such call: {op}"), ""),
    }
}
fn receive(host: &mut Obj, peer: i64, payload: VarDictionary, server: &mut Obj) {
    let id = number(&payload, "id");
    let proof = host.get("_proof").stringify();
    if proof.is_empty() || text(&payload, "proof") != proof {
        output(
            server,
            peer,
            id,
            fail(
                "forbidden",
                "only the client that started this server may ask that",
                "",
            ),
        );
        return;
    }
    let op = text(&payload, "op");
    let args = payload
        .get("args")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    if op == "map" || SERVER.own(host) & 2 != 0 {
        host.call("_await_host_call", vslice![peer, id, *server, op, args]);
        return;
    }
    output(server, peer, id, action(host, server, &op, &args));
}
pub(super) fn dispatch(
    handler: &Callable,
    peer: i64,
    name: &StringName,
    payload: &Variant,
) -> bool {
    if *name != "gs_game.host_call" && *name != "gs_game.host_reply" {
        return false;
    }
    let (Some(mut owner), Some(method), Ok(payload)) = (
        handler.object(),
        handler.method_name(),
        payload.try_to::<VarDictionary>(),
    ) else {
        return false;
    };
    if *name == "gs_game.host_reply"
        && method == "_on_reply"
        && HOST.extends(&owner)
        && HOST.own(&owner) & 1 == 0
    {
        answer(&mut owner, payload);
        return true;
    }
    if *name == "gs_game.host_call"
        && method == "_on_call"
        && SERVER.extends(&owner)
        && SERVER.own(&owner) & 1 == 0
    {
        let Some(mut server) = handler
            .to_variant()
            .call("get_bound_arguments", &[])
            .to::<AnyArray>()
            .get(0)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            return false;
        };
        receive(&mut owner, peer, payload, &mut server);
        return true;
    }
    false
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimGameHost {
    base: Base<Node>,
}
#[godot_api]
impl GSSimGameHost {
    #[func(gd_self)]
    fn _on_reply(this: Gd<Self>, _peer_id: i64, payload: VarDictionary) {
        answer(&mut this.upcast(), payload)
    }
    #[func(gd_self)]
    fn _begin_call(this: Gd<Self>, op: GString, args: VarDictionary) -> i64 {
        begin(&mut this.upcast(), op, args)
    }
    #[func(gd_self)]
    fn _finish_call(this: Gd<Self>, id: i64, op: GString) -> Option<Obj> {
        finish(&this.upcast(), id, &op)
    }
    #[func(gd_self)]
    fn _waiting_call(this: Gd<Self>, id: i64, started: i64, limit: f64) -> bool {
        let host = this.upcast::<Object>();
        let waiting = host
            .get("_answers")
            .to::<VarDictionary>()
            .get(id)
            .is_some_and(|v| v.is_nil());
        waiting
            && flag(&host, "up")
            && host
                .clone()
                .try_cast::<Node>()
                .is_ok_and(|n| n.is_inside_tree())
            && (limit <= 0.
                || Time::singleton().get_ticks_msec() as i64 - started < (limit * 1000.) as i64)
    }
}
#[godot_api(secondary)]
impl GSSimGameFrameNode {
    #[func(gd_self)]
    fn _on_call(this: Gd<Self>, peer_id: i64, payload: VarDictionary, mut server: Obj) {
        receive(&mut this.upcast(), peer_id, payload, &mut server)
    }
    #[func(gd_self)]
    fn _reply_host_call(_this: Gd<Self>, peer_id: i64, id: i64, mut server: Obj, result: Obj) {
        output(&mut server, peer_id, id, Some(result))
    }
    #[func(gd_self)]
    fn _run_host_action(
        this: Gd<Self>,
        server: Obj,
        op: GString,
        args: VarDictionary,
    ) -> Option<Obj> {
        action(&mut this.upcast(), &server, &op, &args)
    }
    #[func(gd_self)]
    fn _map_rows(this: Gd<Self>) -> AnyArray {
        let _entered = crate::stock::entered(&this, "_map_rows");
        maps(&mut this.upcast())
    }
}
