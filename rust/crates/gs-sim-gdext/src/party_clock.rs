use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{classes::Engine, prelude::*};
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
    } else if obj(node, "party").is_some_and(|party| party.get("stage").to::<i64>() == 2) {
        num(&cfg, "ready_poll_sec")
    } else {
        num(&cfg, "poll_sec")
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
        for (key, _) in node
            .get("parties")
            .to::<godot::builtin::AnyDictionary>()
            .iter_shared()
        {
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
        tick(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _end(this: Gd<Self>, reason: GString) {
        expire(&mut this.upcast(), &reason.to_string());
    }
}
