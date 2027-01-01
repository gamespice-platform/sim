//! An unchanged revision keeps every field. Failed queries preserve the
//! previous counts, while a successful one replaces only sections it carried.
use super::{Obj, Stock, fail, obj, success, whole};
use godot::{builtin::AnyArray, classes::Time, prelude::*};
static ENTRY: Stock = Stock::new(
    "gs_browser_entry.gd",
    &[
        "is_online",
        "apply_dqp",
        "apply_a2s",
        "apply_a2s_players",
        "mark_offline",
        "_apply_info",
        "_apply_players",
        "key",
        "join_address",
        "slots_free",
        "is_full",
        "is_empty",
        "needs_password",
    ],
);
fn clip(value: &Variant) -> GString {
    let text = value.stringify();
    if text.len() <= 128 {
        text
    } else {
        GString::from(
            text.to_string()
                .chars()
                .take(128)
                .collect::<String>()
                .as_str(),
        )
    }
}
fn integer(row: &VarDictionary, key: &str) -> i64 {
    row.get(key)
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or_default()
}
fn field(row: &VarDictionary, key: &str) -> Option<VarDictionary> {
    row.get(key)?.try_to().ok()
}
fn info(entry: &mut Obj, info: &VarDictionary) {
    if ENTRY.own(entry) & 32 != 0 {
        entry.call("_apply_info", vslice![*info]);
        return;
    }
    for key in [
        "name",
        "map",
        "game",
        "game_id",
        "version",
        "folder",
        "visibility",
        "server_type",
        "os",
        "transport",
    ] {
        if let Some(value) = info.get(key) {
            entry.set(key, &clip(&value).to_variant());
        }
    }
    for key in [
        "players",
        "bots",
        "connecting",
        "max_players",
        "reserved_slots",
    ] {
        if info.contains_key(key) {
            entry.set(key, &integer(info, key).max(0).to_variant());
        }
    }
    if info.contains_key("tickrate") {
        entry.set("tickrate", &integer(info, "tickrate").to_variant());
    }
    if let Some(value) = info.get("secure") {
        entry.set("secure", &value.booleanize().to_variant());
    }
    if let Some(raw) = info.get("tags") {
        let mut tags = PackedStringArray::new();
        if let Ok(values) = raw.try_to::<AnyArray>() {
            for tag in values.iter_shared() {
                tags.push(&clip(&tag));
            }
            entry.set("tags", &tags.to_variant());
        } else if let Ok(values) = raw.try_to::<PackedStringArray>() {
            for tag in values.as_slice() {
                tags.push(&clip(&tag.to_variant()));
            }
            entry.set("tags", &tags.to_variant());
        }
    }
    if let Some(query) = field(info, "query")
        && let Some(mut target) = obj(entry, "target")
    {
        let port = integer(&query, "port");
        if port > 0 {
            target.set("query_port", &port.to_variant());
        }
    }
}
fn roster(entry: &mut Obj, rows: AnyArray) {
    if ENTRY.own(entry) & 64 != 0 {
        entry.call("_apply_players", vslice![rows]);
        return;
    }
    let mut out = Array::<VarDictionary>::new();
    for row in rows.iter_shared() {
        if out.len() == 128 {
            break;
        }
        let Ok(row) = row.try_to::<VarDictionary>() else {
            continue;
        };
        let name = row.get("name").map_or_else(GString::new, |v| clip(&v));
        let duration = row
            .get("duration")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or_default();
        let bot = row.get("bot").is_some_and(|v| v.booleanize());
        out.push(&vdict!{"name"=>&name,"score"=>integer(&row,"score"),"duration"=>duration,"bot"=>bot,"ping"=>integer(&row,"ping")});
    }
    entry.set("player_list", &out.to_variant());
}
fn mark(entry: &mut Obj, protocol: &str, clear: bool) {
    entry.set("status", &1i64.to_variant());
    if clear {
        entry.set("error", &Variant::nil());
    }
    entry.set("answered_with", &protocol.to_variant());
    entry.set(
        "last_seen",
        &(Time::singleton().get_unix_time_from_system() as i64).to_variant(),
    );
}
pub(super) fn online(entry: &Obj) -> bool {
    if ENTRY.own(entry) & 1 != 0 {
        return entry.clone().call("is_online", &[]).booleanize();
    }
    whole(entry, "status") == 1
}
pub(super) fn dqp(entry: &mut Obj, body: VarDictionary) -> Option<Obj> {
    if ENTRY.own(entry) & 2 != 0 {
        return entry.call("apply_dqp", vslice![body]).try_to().ok();
    }
    if body.get("unchanged").is_some_and(|v| v.booleanize()) {
        mark(entry, "dqp", false);
        return success(entry.to_variant());
    }
    let Some(sections) = field(&body, "sections") else {
        return fail("parse", "The query response carried no sections.", "");
    };
    if let Some(data) = field(&sections, "info") {
        info(entry, &data);
    }
    if let Some(rows) = sections
        .get("players")
        .and_then(|v| v.try_to::<AnyArray>().ok())
    {
        roster(entry, rows);
    }
    if let Some(rules) = field(&sections, "rules") {
        entry.set("rules", &rules.duplicate_deep().to_variant());
    }
    if let Some(game) = field(&sections, "game") {
        entry
            .get("rules")
            .to::<VarDictionary>()
            .set("game", &game.duplicate_deep());
    }
    entry.set("rev", &integer(&body, "rev").to_variant());
    entry.set(
        "etag",
        &body
            .get("etag")
            .map_or_else(GString::new, |v| clip(&v))
            .to_variant(),
    );
    mark(entry, "dqp", true);
    success(entry.to_variant())
}
pub(super) fn a2s(entry: &mut Obj, data: VarDictionary) -> Option<Obj> {
    if ENTRY.own(entry) & 4 != 0 {
        return entry.call("apply_a2s", vslice![data]).try_to().ok();
    }
    info(entry, &data);
    if let Some(mut target) = obj(entry, "target") {
        let port = integer(&data, "port");
        if port > 0 {
            target.set("port", &port.to_variant());
        }
        if data.contains_key("dqp_port") {
            target.set("query_port", &integer(&data, "dqp_port").to_variant());
        }
    }
    mark(entry, "a2s", true);
    success(entry.to_variant())
}
pub(super) fn players(entry: &mut Obj, rows: AnyArray) {
    if ENTRY.own(entry) & 8 != 0 {
        entry.call("apply_a2s_players", vslice![rows]);
    } else {
        roster(entry, rows);
    }
}
pub(super) fn offline(entry: &mut Obj, error: Obj) {
    if ENTRY.own(entry) & 16 != 0 {
        entry.call("mark_offline", vslice![error]);
        return;
    }
    let status = match error.get("code").stringify().to_string().as_str() {
        "timeout" => 2i64,
        "unsupported" => 4,
        _ => 3,
    };
    entry.set("status", &status.to_variant());
    entry.set("error", &error.to_variant());
    entry.set("ping_ms", &(-1i64).to_variant());
}
pub(super) fn key(entry: &Obj) -> GString {
    if ENTRY.own(entry) & 128 != 0 {
        return entry.clone().call("key", &[]).to();
    }
    obj(entry, "target").map_or_else(GString::new, |t| super::target::key(&t))
}
fn address(entry: &Obj) -> GString {
    if ENTRY.own(entry) & 256 != 0 {
        return entry.clone().call("join_address", &[]).to();
    }
    obj(entry, "target").map_or_else(GString::new, |t| super::target::address(&t))
}
pub(super) fn seats(entry: &Obj) -> i64 {
    if ENTRY.own(entry) & 512 != 0 {
        return entry.clone().call("slots_free", &[]).to();
    }
    (whole(entry, "max_players")
        - whole(entry, "players")
        - whole(entry, "bots")
        - whole(entry, "connecting"))
    .max(0)
}
pub(super) fn full(entry: &Obj) -> bool {
    if ENTRY.own(entry) & 1024 != 0 {
        return entry.clone().call("is_full", &[]).booleanize();
    }
    whole(entry, "max_players") > 0 && seats(entry) == 0
}
pub(super) fn password(entry: &Obj) -> bool {
    if ENTRY.own(entry) & 4096 != 0 {
        return entry.clone().call("needs_password", &[]).booleanize();
    }
    entry.get("visibility").stringify() == "password"
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBrowserEntry {}
#[godot_api]
impl GSSimBrowserEntry {
    #[func(gd_self)]
    fn key(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "key");
        key(&this.upcast())
    }
    #[func(gd_self)]
    fn join_address(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "join_address");
        address(&this.upcast())
    }
    #[func(gd_self)]
    fn slots_free(this: Gd<Self>) -> i64 {
        let _entered = crate::stock::entered(&this, "slots_free");
        seats(&this.upcast())
    }
    #[func(gd_self)]
    fn is_full(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "is_full");
        full(&this.upcast())
    }
    #[func(gd_self)]
    fn is_empty(this: Gd<Self>) -> bool {
        whole(&this.upcast(), "players") == 0
    }
    #[func(gd_self)]
    fn needs_password(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "needs_password");
        password(&this.upcast())
    }
    #[func(gd_self)]
    fn is_online(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "is_online");
        online(&this.upcast())
    }
    #[func(gd_self)]
    fn _apply_info(this: Gd<Self>, data: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_apply_info");
        info(&mut this.upcast(), &data)
    }
    #[func(gd_self)]
    fn _apply_players(this: Gd<Self>, rows: AnyArray) {
        let _entered = crate::stock::entered(&this, "_apply_players");
        roster(&mut this.upcast(), rows)
    }
    #[func(gd_self)]
    fn apply_dqp(this: Gd<Self>, body: VarDictionary) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "apply_dqp");
        dqp(&mut this.upcast(), body)
    }
    #[func(gd_self)]
    fn apply_a2s(this: Gd<Self>, data: VarDictionary) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "apply_a2s");
        a2s(&mut this.upcast(), data)
    }
    #[func(gd_self)]
    fn apply_a2s_players(this: Gd<Self>, rows: AnyArray) {
        let _entered = crate::stock::entered(&this, "apply_a2s_players");
        players(&mut this.upcast(), rows)
    }
    #[func(gd_self)]
    fn mark_offline(this: Gd<Self>, error: Obj) {
        let _entered = crate::stock::entered(&this, "mark_offline");
        offline(&mut this.upcast(), error)
    }
}
