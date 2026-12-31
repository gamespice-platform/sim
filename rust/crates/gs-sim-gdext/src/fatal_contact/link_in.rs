//! `GSSimFcLinkIn`: the receiving half of Fatal Contact's net link (`FcNetLink`): the counters, the profiler's network
//! table, the snapshots a poll holds back, and the bridge each message goes to. The link's RPC methods are one call here.

use std::cell::{Cell, RefCell};

use godot::classes::{GDScript, Node};
use godot::prelude::*;

use super::inbox::GSSimFcInbox;
use crate::fc_tick::probe::Probe;
use crate::names::{alive, held, names, read, write};
use crate::snapshot_hold::GSSimSnapshotHold;
use crate::stock::Stock;

type Obj = Gd<Object>;

pub(crate) fn arrival(
    link: &Obj,
    route: crate::gs_net::game_link::Route,
    payload: PackedByteArray,
) -> bool {
    use crate::gs_net::game_link::Route;
    let Ok(node) = link.clone().try_cast::<Node>() else {
        return false;
    };
    let Ok(inbox) = link.get("_in").try_to::<Gd<GSSimFcLinkIn>>() else {
        return false;
    };
    match route {
        Route::Snapshot => inbox
            .bind()
            .snapshot(node, payload, link.get("coalesce").booleanize()),
        Route::Event => inbox.bind().event(node, payload),
        _ => return false,
    }
    true
}

/// A bridge of another class, or one that overrides either, hears its own method.
static BRIDGE: Stock = Stock::new("fc_net_bridge.gd", &["receive_snapshot", "receive_event"]);
static LINK: Stock = Stock::new("fc_net_link.gd", &["_flush_held"]);
const SNAPSHOT: u32 = 1;
const EVENT: u32 = 2;

/// A gap this long between snapshots means this client fell behind: the backlog poll keeps only its newest tick and the
/// predicted history is dropped.
const BEHIND_MSEC: i64 = 250;

names!(Names {
    bridge,
    is_server,
    snapshots_received,
    snapshots_coalesced,
    events_received,
    hold = "_hold",
    inbox = "_inbox",
    inward = "_in",
    net,
    predictor,
    clear,
    receive_snapshot,
    receive_event,
    net_cost,
    net_cls = "_net_cls",
    enabled,
    add,
});

/// Hands the held snapshots over at the end of the frame, straight to the link's own intake.
fn flush_soon(inward: &StringName, link: &mut Gd<Node>) {
    match held::<GSSimFcLinkIn>(link, inward) {
        Some(mut intake) if LINK.own(link) == 0 => {
            intake.call_deferred("flush", &[link.to_variant()]);
        }
        _ => {
            link.call_deferred("_flush_held", &[]);
        }
    }
}

/// The scripts Rust cannot name.
struct Kit {
    probe: Obj,
    /// `GSGameProfiler`.
    profiler: Obj,
}

/// One link's.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcLinkIn {
    k: Names,
    kit: RefCell<Option<Kit>>,
    /// The held snapshots follow a stall.
    behind: Cell<bool>,
}

#[godot_api]
impl GSSimFcLinkIn {
    /// Once: `FcFrameProbe` and `GSGameProfiler`.
    #[func]
    fn setup(&self, probe: Obj, profiler: Obj) {
        *self.kit.borrow_mut() = Some(Kit { probe, profiler });
    }

    /// A snapshot off the wire. With [param coalesce] every poll's are held and only the newest tick's applied; without, only
    /// those of a client that fell behind.
    #[func]
    fn snapshot(&self, mut link: Gd<Node>, payload: PackedByteArray, coalesce: bool) {
        crate::calls::hit("GSSimFcLinkIn.snapshot");
        let k = &self.k;
        bump(&mut link, &k.snapshots_received);
        self.cost("snapshot", payload.len());
        let Some(bridge) = alive::<Node>(&link, &k.bridge) else {
            return;
        };
        if let Some(hold) = held::<GSSimSnapshotHold>(&link, &k.hold) {
            if coalesce {
                if hold.bind().hold(payload) {
                    flush_soon(&k.inward, &mut link);
                }
                return;
            }
            if !read::<bool>(&link, &k.is_server) {
                let kept = hold.bind().hold_after_gap(payload.clone(), BEHIND_MSEC);
                if kept == 1 {
                    self.behind.set(true);
                    flush_soon(&k.inward, &mut link);
                }
                if kept > 0 {
                    return;
                }
            }
        }
        self.apply(bridge, &payload);
    }

    /// An event off the wire, after the snapshots held before it: the order between state and events is kept.
    #[func]
    fn event(&self, mut link: Gd<Node>, payload: PackedByteArray) {
        crate::calls::hit("GSSimFcLinkIn.event");
        let k = &self.k;
        bump(&mut link, &k.events_received);
        self.cost("event", payload.len());
        self.release(&mut link);
        let Some(mut bridge) = alive::<Node>(&link, &k.bridge) else {
            return;
        };
        let since = Probe::now();
        match self.inbox(&bridge, EVENT) {
            Some(inbox) => {
                inbox.bind().event(bridge, payload);
            }
            None => {
                bridge.call(&k.receive_event, &[payload.to_variant()]);
            }
        }
        self.charge("net_event", since);
    }

    /// Applies the held snapshots of the newest tick, every part of it in arrival order, and drops the rest.
    #[func]
    fn flush(&self, mut link: Gd<Node>) {
        crate::calls::hit("GSSimFcLinkIn.flush");
        self.release(&mut link);
    }
}

impl GSSimFcLinkIn {
    fn release(&self, link: &mut Gd<Node>) {
        let k = &self.k;
        let Some(hold) = held::<GSSimSnapshotHold>(link, &k.hold) else {
            return;
        };
        let (parts, dropped) = hold.bind().newest();
        let Some(bridge) = alive::<Node>(link, &k.bridge).filter(|_| !parts.is_empty()) else {
            return;
        };
        write(link, &k.snapshots_coalesced, dropped);
        if self.behind.replace(false) {
            self.drop_prediction(&bridge);
        }
        for part in &parts {
            self.apply(bridge.clone(), part);
        }
    }

    /// The history predicted before a stall replays into nothing: the newest server state stands alone.
    fn drop_prediction(&self, bridge: &Gd<Node>) {
        let predictor = held::<Object>(bridge, &self.k.net)
            .and_then(|net| held::<Object>(&net, &self.k.predictor));
        if let Some(mut predictor) = predictor {
            predictor.call(&self.k.clear, &[]);
        }
    }

    /// Its own span: the receive (decode, apply, reconcile, push hooks) runs from the RPC poll, outside every frame span.
    fn apply(&self, mut bridge: Gd<Node>, payload: &PackedByteArray) {
        let since = Probe::now();
        match self.inbox(&bridge, SNAPSHOT) {
            Some(inbox) => {
                inbox.bind().snapshot(bridge, payload.clone());
            }
            None => {
                bridge.call(&self.k.receive_snapshot, &[payload.to_variant()]);
            }
        }
        self.charge("net_snapshot", since);
    }

    /// The bridge's own inbox, unless its class takes [param what] itself.
    fn inbox(&self, bridge: &Gd<Node>, what: u32) -> Option<Gd<GSSimFcInbox>> {
        if BRIDGE.own(bridge) & what != 0 {
            return None;
        }
        held(bridge, &self.k.inbox)
    }

    fn charge(&self, section: &str, since: i64) {
        let probe = self.kit.borrow().as_ref().map(|kit| kit.probe.clone());
        if let Some(probe) = probe {
            Probe::new(probe).add(section, since);
        }
    }

    /// `GSGameProfiler.net_cost`, asked only while a recording runs or before it looked its table up.
    fn cost(&self, class: &str, bytes: usize) {
        let profiler = self.kit.borrow().as_ref().map(|kit| kit.profiler.clone());
        let Some(mut profiler) = profiler else {
            return;
        };
        let args = [
            StringName::from(class).to_variant(),
            0_i64.to_variant(),
            (bytes as i64).to_variant(),
        ];
        let table = profiler.get(&self.k.net_cls);
        if table.is_nil() {
            profiler.call(&self.k.net_cost, &args);
        } else if let Ok(mut table) = table.try_to::<Gd<GDScript>>()
            && table.get(&self.k.enabled).booleanize()
        {
            table.call(&self.k.add, &args);
        }
    }
}

fn bump(link: &mut Gd<Node>, name: &StringName) {
    let count: i64 = read(link, name);
    write(link, name, count + 1);
}
