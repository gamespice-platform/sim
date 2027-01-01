//! Election is independent of arrival order: compare stability, join time and the
//! lexical id in that order. StringName's interned handle is local to this process.
use super::*;
static LOBBY: Stock = Stock::new(
    "gs_p2p_lobby.gd",
    &[
        "add_member",
        "remove_member",
        "member_ids",
        "has",
        "set_ready",
        "elect_host",
        "migrate_from",
        "is_host",
    ],
);
fn members(lobby: &Obj) -> VarDictionary {
    lobby.get("members").to()
}
fn sorted(lobby: &Obj) -> PackedStringArray {
    let mut ids = PackedStringArray::new();
    for (key, _) in members(lobby).iter_shared() {
        ids.push(&key.stringify());
    }
    ids.sort();
    ids
}
pub(super) fn ids(lobby: &mut Obj) -> PackedStringArray {
    if LOBBY.own(lobby) & 4 != 0 {
        lobby.call("member_ids", &[]).to()
    } else {
        sorted(lobby)
    }
}
pub(super) fn has(lobby: &mut Obj, id: &StringName) -> bool {
    if LOBBY.own(lobby) & 8 != 0 {
        lobby.call("has", vslice![*id]).booleanize()
    } else {
        members(lobby).contains_key(id)
    }
}
pub(super) fn is_host(lobby: &mut Obj, id: &StringName) -> bool {
    if LOBBY.own(lobby) & 128 != 0 {
        lobby.call("is_host", vslice![*id]).booleanize()
    } else {
        lobby.get("host_id") == id.to_variant()
    }
}
fn update(lobby: &Obj, id: &StringName, field: &str, value: Variant) {
    if let Some(row) = members(lobby).get(id) {
        row.call("set", &[field.to_variant(), value]);
    }
}
pub(super) fn ready(lobby: &mut Obj, id: &StringName, ready: bool) {
    if LOBBY.own(lobby) & 16 != 0 {
        lobby.call("set_ready", vslice![*id, ready]);
    } else {
        update(lobby, id, "ready", ready.to_variant());
    }
}
fn announce(lobby: &mut Obj) {
    let list = ids(lobby);
    lobby.emit_signal("membership_changed", &[list.to_variant()]);
}
fn insert(
    lobby: &mut Obj,
    id: &StringName,
    name: GString,
    now: i64,
) -> Result<(), (&'static str, String)> {
    let mut table = members(lobby);
    if table.contains_key(id) {
        return Err(("state", format!("'{id}' is already in this session")));
    }
    if table.len() as i64 >= number(lobby, "max_peers") {
        return Err(("quota", "the session is full".into()));
    }
    table.set(
        id,
        &vdict! {"name"=>&name,"ready"=>false,"joined_at"=>now,"latency_ms"=>0,"stable"=>true},
    );
    announce(lobby);
    Ok(())
}
pub(super) fn add(lobby: &mut Obj, id: &StringName, name: GString, now: i64) -> bool {
    if LOBBY.own(lobby) & 1 != 0 {
        return lobby
            .call("add_member", vslice![*id, name, now])
            .call("get", vslice!["ok"])
            .booleanize();
    }
    insert(lobby, id, name, now).is_ok()
}
fn erase(lobby: &mut Obj, id: &StringName) {
    let mut table = members(lobby);
    if table.contains_key(id) {
        table.remove(id);
        announce(lobby);
    }
}
pub(super) fn remove(lobby: &mut Obj, id: &StringName) {
    if LOBBY.own(lobby) & 2 != 0 {
        lobby.call("remove_member", vslice![*id]);
    } else {
        erase(lobby, id);
    }
}
fn choose(lobby: &mut Obj, exclude: &StringName) -> StringName {
    let table = members(lobby);
    let mut best = None;
    for raw in ids(lobby).as_slice() {
        let id = StringName::from(raw);
        if &id == exclude {
            continue;
        }
        let Some(row) = table
            .get(&id)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        let stable = row.get("stable").is_none_or(|v| v.booleanize());
        let joined = row.get("joined_at").map_or(0, |v| v.to::<i64>());
        let rank = (!stable, joined);
        if best.as_ref().is_none_or(|(old, _)| rank < *old) {
            best = Some((rank, id));
        }
    }
    best.map_or_else(StringName::default, |(_, id)| id)
}
pub(super) fn elect(lobby: &mut Obj, exclude: &StringName) -> StringName {
    if LOBBY.own(lobby) & 32 != 0 {
        lobby.call("elect_host", vslice![*exclude]).to()
    } else {
        choose(lobby, exclude)
    }
}
fn apply(lobby: &mut Obj, gone: &StringName) -> StringName {
    let previous = lobby.get("host_id").to::<StringName>();
    remove(lobby, gone);
    let next = elect(lobby, &StringName::default());
    lobby.set("host_id", &next.to_variant());
    if next != previous {
        lobby.emit_signal("host_changed", vslice![previous, next]);
    }
    next
}
pub(super) fn migrate(lobby: &mut Obj, gone: &StringName) -> StringName {
    if LOBBY.own(lobby) & 64 != 0 {
        lobby.call("migrate_from", vslice![*gone]).to()
    } else {
        apply(lobby, gone)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimP2PLobby {}
#[godot_api]
impl GSSimP2PLobby {
    #[func(gd_self)]
    fn add_member(this: Gd<Self>, id: StringName, name: GString, now_ms: i64) -> Variant {
        let mut lobby = this.upcast();
        match insert(&mut lobby, &id, name, now_ms) {
            Ok(()) => result(&lobby, Variant::nil()),
            Err((code, why)) => fail(&lobby, code, &why),
        }
    }
    #[func(gd_self)]
    fn remove_member(this: Gd<Self>, id: StringName) {
        erase(&mut this.upcast(), &id);
    }
    #[func(gd_self)]
    fn member_ids(this: Gd<Self>) -> PackedStringArray {
        sorted(&this.upcast())
    }
    #[func(gd_self)]
    fn has(this: Gd<Self>, id: StringName) -> bool {
        members(&this.upcast()).contains_key(&id)
    }
    #[func(gd_self)]
    fn set_ready(this: Gd<Self>, id: StringName, ready: bool) {
        update(&this.upcast(), &id, "ready", ready.to_variant());
    }
    #[func(gd_self)]
    fn all_ready(this: Gd<Self>) -> bool {
        let table = members(&this.upcast());
        !table.is_empty()
            && table
                .iter_shared()
                .all(|(_, row)| row.call("get", vslice!["ready"]).booleanize())
    }
    #[func(gd_self)]
    fn note_latency(this: Gd<Self>, id: StringName, ms: i64) {
        update(&this.upcast(), &id, "latency_ms", ms.to_variant());
    }
    #[func(gd_self)]
    fn note_unstable(this: Gd<Self>, id: StringName, stable: bool) {
        update(&this.upcast(), &id, "stable", stable.to_variant());
    }
    #[func(gd_self)]
    fn elect_host(
        this: Gd<Self>,
        #[opt(default=&StringName::default())] exclude: StringName,
    ) -> StringName {
        choose(&mut this.upcast(), &exclude)
    }
    #[func(gd_self)]
    fn migrate_from(this: Gd<Self>, gone: StringName) -> StringName {
        apply(&mut this.upcast(), &gone)
    }
    #[func(gd_self)]
    fn is_host(this: Gd<Self>, id: StringName) -> bool {
        this.upcast::<Object>().get("host_id") == id.to_variant()
    }
}
