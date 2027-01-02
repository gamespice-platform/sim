//! Hosted ownership is scoped to a live session. Permission checks, rate
//! limits and denied replies are shared by remote edits and map layers.
use super::{
    GSSimWorkbenchRemote, Json, Obj, REMOTE, Stock, callback, field, issue, message, number, table,
};
use crate::{
    gs_net::moderation::{fail, success},
    net_glue::flag,
};
use godot::{builtin::AnyArray, classes::ClassDb, prelude::*};
static HOOKS: Stock = Stock::new(
    "gs_game_workbench_remote.gd",
    &[
        "_session",
        "_claim",
        "_uid",
        "_on",
        "_held",
        "_has_owner",
        "_flag_for",
        "_flag_names",
        "flags_of",
        "_serve_request",
        "_reply",
        "_refuse",
        "_serve_action",
        "_serve_feed",
        "_serve_nav",
        "_peek",
        "permits_peer",
    ],
);
const OWNER: &str = "@host";
fn hook(host: &Obj, bit: u32) -> bool {
    HOOKS.own(host) & (1 << bit) != 0
}
fn session_node(host: &Obj, peer: i64) -> Option<Obj> {
    let mut server = field(host, "_bound_server")?;
    static SERVER: Stock = Stock::new("gs_server.gd", &["session_of"]);
    if !SERVER.extends(&server) || SERVER.own(&server) != 0 {
        return server.call("session_of", vslice![peer]).try_to().ok();
    }
    table(&server, "_sessions").get(peer)?.try_to().ok()
}
pub(super) fn connected(host: &Obj, peer: i64) -> bool {
    if let Some(check) = callback(host, "connected_fn") {
        return check.call(vslice![peer]).booleanize();
    }
    field(host, "_bound_server").is_none() || session_node(host, peer).is_some()
}
fn session(host: &mut Obj, peer: i64) -> i64 {
    if hook(host, 0) {
        return host.call("_session", vslice![peer]).to();
    }
    if !connected(host, peer) {
        return 0;
    }
    if let Some(check) = callback(host, "session_fn") {
        return check.call(vslice![peer]).to();
    }
    session_node(host, peer).map_or(peer, |session| session.instance_id().to_i64())
}
pub(super) fn owner(host: &mut Obj, peer: i64) -> bool {
    if REMOTE.own(host) & 32 != 0 {
        return host.call("is_owner", vslice![peer]).booleanize();
    }
    let mut owners = table(host, "_owners");
    let Some(id) = owners.get(peer) else {
        return false;
    };
    if session(host, peer) != id.to::<i64>() {
        owners.remove(peer);
        return false;
    }
    true
}
fn limited(host: &Obj, peer: i64) -> bool {
    field(host, "limiter")
        .is_some_and(|mut limiter| crate::gs_combat::resolve::allow_peer(&mut limiter, peer))
}
fn proof(host: &Obj, given: &GString) -> bool {
    let mut expected = host.get("owner_proof");
    if !expected.booleanize() {
        return false;
    }
    let Ok(mut crypto) = ClassDb::singleton().instantiate("Crypto").try_to::<Obj>() else {
        return false;
    };
    let left = expected.call("sha256_buffer", &[]);
    let right = given.to_variant().call("sha256_buffer", &[]);
    crypto
        .call("constant_time_compare", vslice![left, right])
        .booleanize()
}
fn log(host: &Obj, level: &str, message: &str, fields: VarDictionary) {
    if let Some(mut logger) = field(host, "_log_script") {
        logger.call(level, vslice!["game.workbench", message, fields]);
    }
}
pub(super) fn claim(host: &mut Obj, peer: i64, given: &GString) {
    if hook(host, 1) {
        host.call("_claim", vslice![peer, *given]);
        return;
    }
    if owner(host, peer) {
        return;
    }
    let session = session(host, peer);
    if session == 0 || !limited(host, peer) || !proof(host, given) {
        log(host, "warn", "host proof refused", vdict! {"peer"=>peer});
        return;
    }
    table(host, "_owners").set(peer, session);
    if let Some(mut exempt) =
        field(host, "api").and_then(|api| api.get("write_exempt").try_to::<VarDictionary>().ok())
    {
        exempt.set("remote:@host", true);
    }
    log(
        host,
        "info",
        "the player who started this server has the workbench",
        vdict! {"peer"=>peer},
    );
}
fn uid(host: &mut Obj, peer: i64) -> GString {
    if hook(host, 2) {
        return host.call("_uid", vslice![peer]).to();
    }
    if owner(host, peer) {
        return GString::from(OWNER);
    }
    let value = if let Some(read) = callback(host, "uid_fn") {
        read.call(vslice![peer]).stringify()
    } else {
        session_node(host, peer)
            .and_then(|session| field(&session, "identity"))
            .map_or_else(GString::new, |identity| identity.get("uid").stringify())
    };
    if value == OWNER {
        GString::new()
    } else {
        value
    }
}
fn enabled(host: &mut Obj) -> bool {
    if hook(host, 3) {
        return host.call("_on", &[]).booleanize();
    }
    if let Some(check) = callback(host, "enabled_fn") {
        return check.call(&[]).booleanize();
    }
    field(host, "_enabled_cv").is_some_and(|mut cv| cv.call("get_bool", &[]).booleanize())
}
fn has_owner(host: &mut Obj) -> bool {
    if hook(host, 5) {
        return host.call("_has_owner", &[]).booleanize();
    }
    table(host, "_owners")
        .keys_array()
        .iter_shared()
        .any(|peer| owner(host, peer.to()))
}
fn held(host: &mut Obj, uid: &GString, permission: &GString) -> bool {
    if hook(host, 4) {
        return host.call("_held", vslice![*uid, *permission]).booleanize();
    }
    if *uid == OWNER {
        return has_owner(host);
    }
    if !enabled(host) || uid.is_empty() {
        return false;
    }
    if let Some(check) = callback(host, "permit_uid_fn") {
        return check.call(vslice![*uid, *permission]).booleanize();
    }
    field(host, "_bound_server")
        .and_then(|server| field(&server, "admins"))
        .is_some_and(|mut admins| {
            admins
                .call("uid_has_permission", vslice![*uid, *permission])
                .booleanize()
        })
}
fn permission(host: &mut Obj, op: &str) -> GString {
    if hook(host, 6) {
        return host.call("_flag_for", vslice![op]).to();
    }
    let api = field(host, "api");
    if matches!(op, "list" | "get") {
        return api.map_or_else(
            || GString::from("cvar"),
            |api| api.get("read_flag").stringify(),
        );
    }
    let runtime = api.and_then(|api| field(&api, "runtime"));
    let save = op == "save";
    runtime.map_or_else(
        || GString::from(if save { "root" } else { "cvar" }),
        |r| {
            r.get(if save { "save_flag" } else { "edit_flag" })
                .stringify()
        },
    )
}
fn flag_names(host: &mut Obj) -> PackedStringArray {
    if hook(host, 7) {
        return host.call("_flag_names", &[]).to();
    }
    let mut flags = PackedStringArray::new();
    for op in ["get", "set", "save"] {
        flags.push(&permission(host, op));
    }
    flags
}
fn flags_of(host: &mut Obj, uid: &GString) -> GString {
    if hook(host, 8) {
        return host.call("flags_of", vslice![*uid]).to();
    }
    if uid.is_empty() || *uid != OWNER && !enabled(host) {
        return GString::new();
    }
    let mut got = Vec::new();
    for flag in flag_names(host).as_slice() {
        if held(host, uid, flag) && !got.contains(flag) {
            got.push(flag.clone());
        }
    }
    GString::from(
        got.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
            .as_str(),
    )
}
pub(super) fn flags(host: &mut Obj, peer: i64) -> GString {
    if REMOTE.own(host) & 16 != 0 {
        return host.call("flags_text", vslice![peer]).to();
    }
    let uid = uid(host, peer);
    flags_of(host, &uid)
}
pub(crate) fn permits(host: &mut Obj, peer: i64, op: &str) -> bool {
    if !HOOKS.extends(host) || hook(host, 16) {
        return host.call("permits_peer", vslice![peer, op]).booleanize();
    }
    if peer <= 0 {
        return false;
    }
    let uid = uid(host, peer);
    let required = permission(host, op);
    held(host, &uid, &required)
}
fn refuse(
    host: &mut Obj,
    peer: i64,
    uid: &GString,
    why: &str,
    tag: &str,
    extra: VarDictionary,
) -> Option<Obj> {
    if hook(host, 11) {
        return host
            .call("_refuse", vslice![peer, *uid, why, tag, extra])
            .try_to()
            .ok();
    }
    let mut fields = vdict! {"uid"=>uid,"peer"=>peer,"why"=>tag};
    for (key, value) in extra.iter_shared() {
        if !fields.contains_key(&key) {
            fields.set(&key, &value);
        }
    }
    log(host, "warn", "workbench request refused", fields);
    fail("forbidden", why, "")
}
fn value(data: &VarDictionary, name: &str) -> GString {
    data.get(name).map_or_else(GString::new, |v| v.stringify())
}
fn checker(host: &Obj, uid: &GString) -> Callable {
    let id = host.instance_id();
    let uid = uid.clone();
    Callable::from_fn("workbench_flag", move |args: &[&Variant]| {
        let Some(flag) = args.first() else {
            return false;
        };
        Obj::try_from_instance_id(id)
            .ok()
            .is_some_and(|mut host| held(&mut host, &uid, &flag.stringify()))
    })
}
fn page(data: &VarDictionary, held: &Callable, from: i64) -> VarDictionary {
    let can = |permission: &str| held.call(vslice![permission]).booleanize();
    let moderates = can("kick") || can("ban");
    let bots = can("cvar");
    let changes = can("changemap");
    let mut rows = Vec::new();
    if let Some(players) = data
        .get("players")
        .and_then(|v| v.try_to::<AnyArray>().ok())
    {
        for row in players.iter_shared() {
            if moderates
                || bots
                    && row
                        .try_to::<VarDictionary>()
                        .is_ok_and(|v| v.get("bot").is_some_and(|b| b.booleanize()))
            {
                rows.push(row);
            }
        }
    }
    let players = rows.len();
    if changes && let Some(maps) = data.get("maps").and_then(|v| v.try_to::<AnyArray>().ok()) {
        rows.extend(maps.iter_shared());
    }
    let mut people = VarArray::new();
    let mut maps = VarArray::new();
    let mut at = from.max(0) as usize;
    let mut size = 0;
    while let Some(row) = rows.get(at) {
        let cost = Json::stringify(row).to_string().len() + 1;
        if size > 0 && size + cost > 7000 {
            break;
        }
        size += cost;
        if at < players {
            people.push(row);
        } else {
            maps.push(row);
        }
        at += 1;
    }
    let current = if changes {
        value(data, "current")
    } else {
        GString::new()
    };
    vdict! {"players"=>&people,"maps"=>&maps,"current"=>&current,"next"=>if at<rows.len(){at as i64}else{-1}}
}
fn action(host: &mut Obj, peer: i64, uid: &GString, req: &VarDictionary) -> Option<Obj> {
    if hook(host, 12) {
        return host
            .call("_serve_action", vslice![peer, *uid, *req])
            .try_to()
            .ok();
    }
    let Some(mut actions) = field(host, "actions") else {
        return fail("state", "no admin actions on this server", "");
    };
    let held = checker(host, uid);
    let id = value(req, "id");
    if id.is_empty() {
        return success(actions.call("list", vslice![held]));
    }
    let args = req
        .get("args")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let who = GString::from(format!("{uid}(peer {peer})").as_str());
    let result = actions
        .call("run", vslice![id, args, held, who])
        .try_to::<Obj>()
        .ok()?;
    if !flag(&result, "ok")
        && let Some(error) = field(&result, "error")
        && error.get("code").stringify() == "forbidden"
    {
        return refuse(
            host,
            peer,
            uid,
            &error.get("message").stringify().to_string(),
            "no flag",
            vdict! {"op"=>"action","action"=>&id},
        );
    }
    Some(result)
}
fn feed(host: &mut Obj, peer: i64, uid: &GString, req: &VarDictionary) -> Option<Obj> {
    if hook(host, 13) {
        return host
            .call("_serve_feed", vslice![peer, *uid, *req])
            .try_to()
            .ok();
    }
    let Some(fetch) = callback(host, "feed_fn") else {
        return fail("state", "no match feed on this server", "");
    };
    let held = checker(host, uid);
    if flags_of(host, uid).is_empty()
        && !["kick", "ban", "changemap"]
            .into_iter()
            .any(|flag| held.call(vslice![flag]).booleanize())
    {
        return refuse(
            host,
            peer,
            uid,
            "needs an admin flag",
            "no flag",
            vdict! {"op"=>"feed"},
        );
    }
    let data = fetch
        .call(&[])
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    let from = req
        .get("from")
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or_default();
    success(page(&data, &held, from).to_variant())
}
fn nav(host: &mut Obj, peer: i64, uid: &GString, req: &VarDictionary) -> Option<Obj> {
    if hook(host, 14) {
        return host
            .call("_serve_nav", vslice![peer, *uid, *req])
            .try_to()
            .ok();
    }
    let Some(run) = callback(host, "nav_fn") else {
        return fail("state", "no navigation tools on this server", "");
    };
    let verb = value(req, "verb");
    let permission = host.get("nav_flag").stringify();
    if !held(host, uid, &permission) {
        return refuse(
            host,
            peer,
            uid,
            &format!("needs '{permission}'"),
            "no flag",
            vdict! {"op"=>"nav","verb"=>&verb},
        );
    }
    let mut args = PackedStringArray::new();
    if let Some(values) = req.get("args").and_then(|v| v.try_to::<AnyArray>().ok()) {
        for val in values.iter_shared() {
            args.push(&val.stringify());
        }
    }
    let mut got = run
        .call(vslice![peer, verb, args])
        .try_to::<VarDictionary>()
        .ok()?;
    if let Some(lines) = got
        .get("lines")
        .and_then(|v| v.try_to::<PackedStringArray>().ok())
        .filter(|v| v.len() > 40)
    {
        let mut short = PackedStringArray::from(&lines.as_slice()[..40]);
        short.push(&format!("... {} more line(s)", lines.len() - 40));
        got.set("lines", &short);
    }
    if verb != "window" && verb != "info" {
        let args = args
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        log(
            host,
            "info",
            "navigation command",
            vdict! {"uid"=>uid,"peer"=>peer,"verb"=>&verb,"args"=>args,"ok"=>got.get("ok").is_some_and(|v|v.booleanize())},
        );
    }
    success(got.to_variant())
}
fn peek(host: &mut Obj, uid: &GString, req: &VarDictionary) -> Variant {
    if hook(host, 15) {
        return host.call("_peek", vslice![*uid, *req]);
    }
    if value(req, "op") != "set" {
        return Variant::nil();
    }
    let Some(mut api) = field(host, "api") else {
        return Variant::nil();
    };
    let actor = GString::from(format!("remote:{uid}").as_str());
    let data = vdict! {"op"=>"get","kind"=>&value(req,"kind"),"id"=>&value(req,"id")};
    let Some(result) = api
        .call("handle", vslice![actor, data])
        .try_to::<Obj>()
        .ok()
        .filter(|r| flag(r, "ok"))
    else {
        return Variant::nil();
    };
    let Ok(row) = result.get("_value").try_to::<VarDictionary>() else {
        return Variant::nil();
    };
    let mut values = row
        .get("values")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default()
        .duplicate_shallow();
    values.set(
        "extra",
        &row.get("extra")
            .unwrap_or_else(|| VarDictionary::new().to_variant()),
    );
    let mut cursor = values.to_variant();
    for part in value(req, "key").to_string().split('.') {
        let Some(next) = cursor
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|d| d.get(part))
        else {
            return Variant::nil();
        };
        cursor = next;
    }
    cursor
}
pub(super) fn serve(host: &mut Obj, peer: i64, text: &GString) -> Option<Obj> {
    if hook(host, 9) {
        return host
            .call("_serve_request", vslice![peer, *text])
            .try_to()
            .ok();
    }
    let uid = uid(host, peer);
    let owner = uid == OWNER;
    let empty = VarDictionary::new;
    if !owner && !enabled(host) {
        return refuse(host, peer, &uid, "remote editing is off", "off", empty());
    }
    if uid.is_empty() || !connected(host, peer) {
        return refuse(
            host,
            peer,
            &uid,
            "not an identified player",
            "no identity",
            empty(),
        );
    }
    if !owner && text.to_string().len() as i64 > number(host, "max_bytes") {
        return refuse(host, peer, &uid, "request too large", "too large", empty());
    }
    if !owner && !limited(host, peer) {
        return refuse(
            host,
            peer,
            &uid,
            "too many requests",
            "rate limited",
            empty(),
        );
    }
    let Ok(req) = crate::gs_net::query::dqp::json(text).try_to::<VarDictionary>() else {
        return fail("invalid", "request must be a JSON object", "");
    };
    let op = value(&req, "op");
    match op.to_string().as_str() {
        "action" => return action(host, peer, &uid, &req),
        "feed" => return feed(host, peer, &uid, &req),
        "nav" => return nav(host, peer, &uid, &req),
        _ => {}
    }
    let kind = value(&req, "kind");
    let kind_flag = table(host, "kind_flags")
        .get(&kind)
        .map_or_else(GString::new, |v| v.stringify());
    let needed = permission(host, &op.to_string());
    if !kind_flag.is_empty() && op != "list" && !held(host, &uid, &kind_flag) {
        return refuse(
            host,
            peer,
            &uid,
            &format!("needs '{kind_flag}'"),
            "no kind flag",
            vdict! {"op"=>&op,"flag"=>&kind_flag,"kind"=>&kind},
        );
    }
    let id = value(&req, "id");
    if !held(host, &uid, &needed) {
        return refuse(
            host,
            peer,
            &uid,
            &format!("needs '{needed}'"),
            "no flag",
            vdict! {"op"=>&op,"flag"=>&needed,"kind"=>&kind,"id"=>&id},
        );
    }
    let Some(mut api) = field(host, "api") else {
        return fail("state", "no workbench api", "");
    };
    let before = peek(host, &uid, &req);
    let actor = GString::from(format!("remote:{uid}").as_str());
    let result = api
        .call("handle", vslice![actor, req])
        .try_to::<Obj>()
        .ok()?;
    if op != "get" && op != "list" {
        let why =
            field(&result, "error").map_or_else(GString::new, |err| err.get("message").stringify());
        log(
            host,
            "info",
            "workbench edit",
            vdict! {"uid"=>&uid,"peer"=>peer,"op"=>&op,"kind"=>&kind,"id"=>&id,"key"=>&value(&req,"key"),"old"=>&before.stringify(),"new"=>&req.get("value").unwrap_or_default().stringify(),"ok"=>flag(&result,"ok"),"error"=>&why},
        );
    }
    Some(result)
}
fn wire(result: &Obj) -> VarDictionary {
    if flag(result, "ok") {
        return vdict! {"ok"=>true,"value"=>&result.get("_value")};
    }
    let err = field(result, "error").map_or_else(
        VarDictionary::new,
        |e| vdict! {"code"=>&e.get("code"),"message"=>&e.get("message")},
    );
    vdict! {"ok"=>false,"error"=>&err}
}
pub(super) fn reply(host: &mut Obj, peer: i64, seq: i64, res: Obj) {
    if hook(host, 10) {
        host.call("_reply", vslice![peer, seq, res]);
        return;
    }
    let Some(mut out) = message(host, 2) else {
        return;
    };
    out.set("seq", &seq.to_variant());
    out.set(
        "text",
        &Json::stringify(&wire(&res).to_variant()).to_variant(),
    );
    if REMOTE.own(host) & 4 != 0 {
        host.call("_send", vslice![out, peer]);
    } else {
        issue(host, out, peer);
    }
}
#[godot_api(secondary)]
impl GSSimWorkbenchRemote {
    #[func(gd_self)]
    fn is_owner(this: Gd<Self>, peer: i64) -> bool {
        let _entered = crate::stock::entered(&this, "is_owner");
        owner(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _session(this: Gd<Self>, peer: i64) -> i64 {
        let _entered = crate::stock::entered(&this, "_session");
        session(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _claim(this: Gd<Self>, peer: i64, given: GString) {
        let _entered = crate::stock::entered(&this, "_claim");
        claim(&mut this.upcast(), peer, &given)
    }
    #[func(gd_self)]
    fn _on(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "_on");
        enabled(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _uid(this: Gd<Self>, peer: i64) -> GString {
        let _entered = crate::stock::entered(&this, "_uid");
        uid(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _has_owner(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "_has_owner");
        has_owner(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _held(this: Gd<Self>, uid: GString, flag: GString) -> bool {
        let _entered = crate::stock::entered(&this, "_held");
        held(&mut this.upcast(), &uid, &flag)
    }
    #[func(gd_self)]
    fn _flag_for(this: Gd<Self>, op: GString) -> GString {
        let _entered = crate::stock::entered(&this, "_flag_for");
        permission(&mut this.upcast(), &op.to_string())
    }
    #[func(gd_self)]
    fn _flag_names(this: Gd<Self>) -> PackedStringArray {
        let _entered = crate::stock::entered(&this, "_flag_names");
        flag_names(&mut this.upcast())
    }
    #[func(gd_self)]
    fn flags_of(this: Gd<Self>, uid: GString) -> GString {
        let _entered = crate::stock::entered(&this, "flags_of");
        flags_of(&mut this.upcast(), &uid)
    }
    #[func(gd_self)]
    fn flags_text(this: Gd<Self>, peer: i64) -> GString {
        let _entered = crate::stock::entered(&this, "flags_text");
        flags(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn permits_peer(this: Gd<Self>, peer: i64, op: GString) -> bool {
        let _entered = crate::stock::entered(&this, "permits_peer");
        permits(&mut this.upcast(), peer, &op.to_string())
    }
    #[func(gd_self)]
    fn permit_actor(this: Gd<Self>, actor: Variant, flag: GString) -> bool {
        let Ok(actor) = actor.try_to::<GString>() else {
            return false;
        };
        let value = actor.to_string();
        value
            .strip_prefix("remote:")
            .is_some_and(|uid| held(&mut this.upcast(), &GString::from(uid), &flag))
    }
    #[func(gd_self)]
    fn forget(this: Gd<Self>, peer_id: i64) {
        let host = this.upcast();
        table(&host, "_known").remove(peer_id);
        table(&host, "_owners").remove(peer_id);
    }
    #[func(gd_self)]
    fn peer_ready(this: Gd<Self>, peer: i64) {
        let mut host = this.upcast();
        if !table(&host, "_known").contains_key(peer) {
            return;
        }
        if REMOTE.own(&host) & 2 != 0 {
            host.call("_tell_access", vslice![peer]);
        } else {
            let flags = flags(&mut host, peer);
            super::access(&mut host, peer, flags);
        }
    }
    #[func(gd_self)]
    fn _serve_request(this: Gd<Self>, peer: i64, text: GString) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_serve_request");
        serve(&mut this.upcast(), peer, &text)
    }
    #[func(gd_self)]
    fn _serve_action(this: Gd<Self>, peer: i64, uid: GString, req: VarDictionary) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_serve_action");
        action(&mut this.upcast(), peer, &uid, &req)
    }
    #[func(gd_self)]
    fn _serve_feed(this: Gd<Self>, peer: i64, uid: GString, req: VarDictionary) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_serve_feed");
        feed(&mut this.upcast(), peer, &uid, &req)
    }
    #[func(gd_self)]
    fn _serve_nav(this: Gd<Self>, peer: i64, uid: GString, req: VarDictionary) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_serve_nav");
        nav(&mut this.upcast(), peer, &uid, &req)
    }
    #[func(gd_self)]
    fn _refuse(
        this: Gd<Self>,
        peer: i64,
        uid: GString,
        why: GString,
        tag: GString,
        #[opt(default=crate::any_dict::Opt(VarDictionary::new()))] extra: crate::any_dict::Opt<
            VarDictionary,
        >,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_refuse");
        refuse(
            &mut this.upcast(),
            peer,
            &uid,
            &why.to_string(),
            &tag.to_string(),
            extra.0,
        )
    }
    #[func(gd_self)]
    fn _peek(this: Gd<Self>, uid: GString, req: VarDictionary) -> Variant {
        let _entered = crate::stock::entered(&this, "_peek");
        peek(&mut this.upcast(), &uid, &req)
    }
    #[func(gd_self)]
    fn _reply(this: Gd<Self>, peer: i64, seq: i64, res: Obj) {
        let _entered = crate::stock::entered(&this, "_reply");
        reply(&mut this.upcast(), peer, seq, res)
    }
    #[func]
    fn _wire(res: Obj) -> VarDictionary {
        wire(&res)
    }
}
