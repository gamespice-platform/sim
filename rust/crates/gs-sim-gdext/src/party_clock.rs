// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{
    builtin::{AnyArray, AnyDictionary},
    classes::Engine,
    prelude::*,
};
use std::collections::{HashMap, HashSet};
type Obj = Gd<Object>;
static CLIENT: Stock = Stock::new("gs_party_client.gd", &["poll_interval"]);
static SERVER: Stock = Stock::new("gs_party_server.gd", &[]);
static LEASE: Stock = Stock::new(
    "gs_party_reservations.gd",
    &["tick", "_now", "_end", "release"],
);
static BOOKING: Stock = Stock::new("gs_party_reservation.gd", &["seconds_left"]);
fn advance(node: &mut Obj, counter: &str, delta: f64) -> f64 {
    let elapsed = num(node, counter) + delta;
    node.set(counter, &elapsed.to_variant());
    elapsed
}
/// Fast in a ready round (stage 2), relaxed otherwise.
fn poll_every(node: &Obj, cfg: &Obj) -> f64 {
    let ready = obj(node, "party").is_some_and(|party| whole(&party.get("stage")) == 2);
    num(cfg, if ready { "ready_poll_sec" } else { "poll_sec" })
}
/// GDScript's `int(v)`.
fn whole(v: &Variant) -> i64 {
    match v.get_type() {
        VariantType::INT => v.to(),
        VariantType::FLOAT => v.to::<f64>() as i64,
        VariantType::BOOL => i64::from(v.booleanize()),
        VariantType::STRING | VariantType::STRING_NAME => v.stringify().to_int(),
        _ => 0,
    }
}
/// The most players the site takes in one report. A bigger server reports its first ones rather than having every report
/// refused.
const MAX_PLAYERS: usize = 256;
/// The site's IngestPlayer, or `None` for a player with no name: the site requires one, and a single empty name refused the
/// whole report. The session uid is deliberately not sent: the backbone matches by name and steam id, and a server that
/// shipped uids would hand the site's own account ids back tagged with which server they were seen on.
fn wire(player: &AnyDictionary, place: bool) -> Option<VarDictionary> {
    let read = |key: &str| player.get(&key.to_variant());
    let name = read("name")?.stringify().strip_edges().to_string();
    if name.is_empty() {
        return None;
    }
    let mut out = VarDictionary::new();
    let mut put = |key: &str, value: Variant| out.set(&key.to_variant(), &value);
    put(
        "name",
        name.chars().take(128).collect::<String>().to_variant(),
    );
    if let Some(steam) = read("steamId").map(|id| id.stringify())
        && !steam.is_empty()
    {
        put("steamId", steam.to_variant());
    }
    for key in ["score", "kills", "deaths", "assist", "seconds"] {
        if let Some(value) = read(key) {
            put(key, whole(&value).to_variant());
        }
    }
    if place && let Some(value) = read("place") {
        put("place", whole(&value).to_variant());
    }
    Some(out)
}
/// One roster row, read once.
struct Row {
    member: Obj,
    id: String,
    state: i64,
    role: i64,
    ready: bool,
}
fn roster(party: &Obj) -> Vec<Row> {
    let Ok(rows) = party.get("roster").try_to::<AnyArray>() else {
        return Vec::new();
    };
    rows.iter_shared()
        .filter_map(|row| row.try_to::<Obj>().ok())
        .map(|member| Row {
            id: member.get("user_id").stringify().to_string(),
            state: whole(&member.get("state")),
            role: whole(&member.get("role")),
            ready: whole(&member.get("ready_at")) > 0,
            member,
        })
        .collect()
}
/// Announces who joined, changed or left between two snapshots of one party. The order is the roster's, which is the
/// backbone's join order, so two clients announce the same people in the same order.
fn diff(node: &mut Obj, prev: &Obj, next: &Obj) {
    const JOINED: i64 = 0;
    let (prev, next) = (roster(prev), roster(next));
    let before: HashMap<&str, &Row> = prev
        .iter()
        .filter(|row| row.state == JOINED)
        .map(|row| (row.id.as_str(), row))
        .collect();
    let after: HashSet<&str> = next
        .iter()
        .filter(|row| row.state == JOINED)
        .map(|row| row.id.as_str())
        .collect();
    for row in next.iter().filter(|row| row.state == JOINED) {
        let Some(old) = before.get(row.id.as_str()) else {
            node.emit_signal("member_joined", vslice![row.member]);
            continue;
        };
        if old.role != row.role {
            node.emit_signal("role_changed", vslice![row.member, old.role]);
        }
        if old.ready != row.ready {
            node.emit_signal("ready_changed", vslice![row.member]);
        }
    }
    for gone in prev
        .iter()
        .filter(|row| row.state == JOINED && !after.contains(row.id.as_str()))
    {
        let reason = next
            .iter()
            .filter(|row| row.id == gone.id)
            .fold("left", |reason, row| match row.state {
                2 => "kicked",
                3 => "banned",
                _ => reason,
            });
        node.emit_signal("member_left", vslice![gone.member, reason]);
    }
}
fn client(node: &mut Obj, delta: f64) {
    if Engine::singleton().is_editor_hint() || obj(node, "backend").is_none() {
        return;
    }
    let Some(cfg) = obj(node, "config") else {
        return;
    };
    let poll = advance(node, "_since_poll", delta);
    let heartbeat = advance(node, "_since_beat", delta);
    if obj(node, "party").is_some() && heartbeat >= num(&cfg, "heartbeat_sec") {
        node.set("_since_beat", &0.0.to_variant());
        node.call("_beat", &[]);
    }
    let interval = if CLIENT.own(node) != 0 {
        node.call("poll_interval", &[]).to()
    } else {
        poll_every(node, &cfg)
    };
    if poll >= interval {
        node.set("_since_poll", &0.0.to_variant());
        node.call("refresh", &[]);
    }
}
fn server(node: &mut Obj, delta: f64) {
    if node
        .get("parties")
        .to::<godot::builtin::AnyDictionary>()
        .is_empty()
    {
        return;
    }
    let Some(cfg) = obj(node, "config") else {
        return;
    };
    let state = advance(node, "_since_state", delta);
    let roster = advance(node, "_since_roster", delta);
    if state >= num(&cfg, "state_report_sec") {
        node.set("_since_state", &0.0.to_variant());
        node.call("report_state", &[]);
    }
    if roster >= num(&cfg, "roster_refresh_sec") {
        node.set("_since_roster", &0.0.to_variant());
        // A copy of the ids: a refresh may drop its party.
        let ids = node
            .get("parties")
            .to::<godot::builtin::AnyDictionary>()
            .keys_array();
        for key in ids.iter_shared() {
            node.call("refresh", vslice![key.stringify()]);
        }
    }
}
fn expire(node: &mut Obj, reason: &str) {
    if LEASE.own(node) & 4 != 0 {
        node.call("_end", vslice![reason]);
        return;
    }
    let Some(current) = obj(node, "current") else {
        return;
    };
    node.set("current", &Variant::nil());
    node.set("party", &Variant::nil());
    node.set("_empty_since", &0i64.to_variant());
    node.emit_signal("reservation_ended", vslice![current, reason]);
}
fn tick(node: &mut Obj) {
    let hooks = LEASE.own(node);
    if hooks & 1 != 0 {
        node.call("tick", &[]);
        return;
    }
    let (Some(mut current), Some(cfg)) = (obj(node, "current"), obj(node, "config")) else {
        return;
    };
    let now = if hooks & 2 != 0 {
        node.call("_now", &[]).to::<i64>()
    } else {
        node.get("now_fn")
            .to::<Callable>()
            .callv(&varray![])
            .to::<i64>()
    };
    let end = current.get("ends_at").to::<i64>();
    if now >= end {
        expire(node, "expired");
        return;
    }
    let left = if !BOOKING.extends(&current) || BOOKING.own(&current) != 0 {
        current.call("seconds_left", vslice![now]).to::<i64>()
    } else {
        end - now
    };
    let warn = num(&cfg, "reservation_warn_sec");
    if !node.get("_warned").booleanize() && warn > 0. && left <= warn as i64 {
        node.set("_warned", &true.to_variant());
        node.emit_signal("reservation_ending", vslice![current, left]);
    }
    let empty = node.get("_empty_since").to::<i64>();
    let limit = num(&cfg, "release_when_empty_sec");
    if limit > 0. && empty > 0 && now - empty >= limit as i64 {
        if hooks & 8 != 0 {
            node.call("release", vslice!["empty"]);
            return;
        }
        let Some(current) = obj(node, "current") else {
            return;
        };
        let id = current.get("id");
        node.set("_given_up_id", &id);
        expire(node, "empty");
        node.call("_tell_released", vslice![id]);
    }
}
fn lease(node: &mut Obj, delta: f64) {
    let elapsed = advance(node, "_since_tick", delta);
    let sync = advance(node, "_since_sync", delta);
    if elapsed >= 1. {
        node.set("_since_tick", &0.0.to_variant());
        tick(node);
    }
    if node.get("fetch_fn").to::<Callable>().is_valid()
        && obj(node, "config").is_some_and(|cfg| sync >= num(&cfg, "reservation_sync_sec"))
    {
        node.set("_since_sync", &0.0.to_variant());
        node.call("sync", &[]);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPartyNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimPartyNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if CLIENT.extends(&node) {
            client(&mut node, delta);
        } else if SERVER.extends(&node) {
            server(&mut node, delta);
        } else if LEASE.extends(&node) {
            lease(&mut node, delta);
        }
    }
}
#[godot_api]
impl GSSimPartyNode {
    #[func(gd_self)]
    fn tick_reservation(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "tick");
        tick(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _end(this: Gd<Self>, reason: GString) {
        let _entered = crate::stock::entered(&this, "_end");
        expire(&mut this.upcast(), &reason.to_string());
    }
    /// How often the stock client polls now.
    #[func(gd_self)]
    fn stock_poll_interval(this: Gd<Self>) -> f64 {
        let node: Obj = this.upcast();
        obj(&node, "config").map_or(0., |cfg| poll_every(&node, &cfg))
    }
    /// Emits the member signals for what changed between two snapshots of one party.
    #[func(gd_self)]
    fn diff_members(this: Gd<Self>, prev: Obj, next: Obj) {
        diff(&mut this.upcast(), &prev, &next);
    }
    /// The players a report carries, from the host's player rows: named ones only, at most 256. `places` adds each row's
    /// finishing place.
    #[func(gd_self)]
    fn wire_players(_this: Gd<Self>, rows: AnyArray, places: bool) -> VarArray {
        rows.iter_shared()
            .filter_map(|row| wire(&row.try_to::<AnyDictionary>().ok()?, places))
            .take(MAX_PLAYERS)
            .map(|row| row.to_variant())
            .collect()
    }
}
