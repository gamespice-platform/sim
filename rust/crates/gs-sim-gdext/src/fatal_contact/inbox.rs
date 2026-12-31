//! `GSSimFcInbox`: what the server sends one of Fatal Contact's clients, handed to GameSpice Net (`FcNetBridge`'s
//! `receive_snapshot` and `receive_event`): the round trip each snapshot is timed with, the replays `cl_perf` counts, and
//! the events past a frame's budget, which wait for the next.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use godot::classes::{Engine, Node, SceneTree};
use godot::prelude::*;

use crate::fc_tick::{float, probe::Probe};
use crate::names::{held, names, read};
use crate::net_glue;

type Obj = Gd<Object>;

/// The authority's peer id: every event comes from it.
const AUTHORITY: i64 = 1;

names!(Names {
    net,
    is_server,
    rtt_source,
    stats,
    latency,
    predictor,
    interval,
    event_budget_usec,
});

/// The scripts Rust cannot name.
struct Kit {
    probe: Obj,
    result: Obj,
}

/// One bridge's. A handler of what arrives may ask it again, so nothing is borrowed while the net runs.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcInbox {
    k: Names,
    kit: RefCell<Option<Kit>>,
    waiting: RefCell<VecDeque<PackedByteArray>>,
    /// The bridge the waiting events are for, and the tree whose frames hand them over; empty while none wait.
    draining: RefCell<Option<(Gd<Node>, Gd<SceneTree>)>>,
    /// Microseconds of events handled in `frame`.
    frame: Cell<i64>,
    spent: Cell<i64>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcInbox {
    /// Once: `FcFrameProbe` and `GSResult`.
    #[func]
    fn setup(&self, probe: Obj, result: Obj) {
        *self.kit.borrow_mut() = Some(Kit { probe, result });
    }

    /// A snapshot for [param bridge]'s net. A `GSResult`.
    #[func]
    pub(crate) fn snapshot(&self, bridge: Gd<Node>, payload: PackedByteArray) -> Variant {
        crate::calls::hit("GSSimFcInbox.snapshot");
        let k = &self.k;
        let net = held::<Object>(&bridge, &k.net).filter(|net| !read::<bool>(net, &k.is_server));
        let Some(net) = net else {
            return self.fail("forbidden", "Only a client receives these.");
        };
        self.note_rtt(&bridge, &net);
        let Some(result) = self.result() else {
            return Variant::nil();
        };
        let Some(probe) = self.recording() else {
            return crate::net_packets::snapshot(net, payload, result);
        };
        let since = Probe::now();
        let before = self.replays(&net);
        let received = crate::net_packets::snapshot(net.clone(), payload, result);
        let mut probe = Probe::new(probe);
        if let (Some(predictor), Some(before)) = (held::<Object>(&net, &k.predictor), before)
            && self.replays(&net) != Some(before)
        {
            if let Ok(native) = predictor
                .get("_native")
                .try_to::<Gd<crate::predict::GSSimPredictor>>()
            {
                probe.count("replay_n", native.bind().last_replay_ticks().to_variant());
            }
        }
        probe.add("snapshot", since);
        received
    }

    /// An event for [param bridge]'s net, now or, past its `event_budget_usec`, on a later frame. A `GSResult`.
    #[func]
    pub(crate) fn event(&self, bridge: Gd<Node>, payload: PackedByteArray) -> Variant {
        crate::calls::hit("GSSimFcInbox.event");
        let Some(net) = held::<Object>(&bridge, &self.k.net) else {
            return self.fail("state", "No manager.");
        };
        let budget: i64 = read(&bridge, &self.k.event_budget_usec);
        if budget <= 0 {
            return self.receive(net, &payload);
        }
        if self.waiting.borrow().is_empty() && self.spent_this_frame() < budget {
            return self.timed(net, &payload);
        }
        self.waiting.borrow_mut().push_back(payload);
        self.wait(bridge);
        self.result().map_or_else(Variant::nil, |mut result| {
            net_glue::success(&mut result, &0_i64.to_variant())
        })
    }

    /// Events held for a later frame.
    #[func]
    pub(crate) fn waiting(&self) -> i64 {
        crate::calls::hit("GSSimFcInbox.waiting");
        self.waiting.borrow().len() as i64
    }

    /// On `process_frame`, after the frame's poll: what the poll's events left of the budget goes to the oldest waiting.
    #[func]
    fn drain(&self) {
        crate::calls::hit("GSSimFcInbox.drain");
        let Some((bridge, mut tree)) = self.draining.borrow().clone() else {
            return;
        };
        let net = || {
            bridge
                .is_instance_valid()
                .then(|| held::<Object>(&bridge, &self.k.net))
                .flatten()
        };
        while let Some(net) = net() {
            if self.spent_this_frame() >= read::<i64>(&bridge, &self.k.event_budget_usec) {
                break;
            }
            let Some(next) = self.waiting.borrow_mut().pop_front() else {
                break;
            };
            self.timed(net, &next);
        }
        if net().is_none() {
            self.waiting.borrow_mut().clear();
        }
        if self.waiting.borrow().is_empty() {
            *self.draining.borrow_mut() = None;
            tree.disconnect("process_frame", &self.on_frame());
        }
    }
}

impl GSSimFcInbox {
    fn on_frame(&self) -> Callable {
        Callable::from_object_method(&self.to_gd(), "drain")
    }

    /// Asks for the next frame, once; a bridge outside the tree has none.
    fn wait(&self, bridge: Gd<Node>) {
        if self.draining.borrow().is_some() || !bridge.is_inside_tree() {
            return;
        }
        let mut tree = bridge.get_tree();
        tree.connect("process_frame", &self.on_frame());
        *self.draining.borrow_mut() = Some((bridge, tree));
    }

    /// The one place a round trip is written: GameSpice Net never touches a transport, and without a sample its clock's
    /// lead leaves the flight time out, so past about 30 ms every command arrives late.
    fn note_rtt(&self, bridge: &Gd<Node>, net: &Obj) {
        let k = &self.k;
        let source: Callable = bridge
            .get(&k.rtt_source)
            .try_to()
            .unwrap_or_else(|_| Callable::invalid());
        if !source.is_valid() {
            return;
        }
        let (stats, latency) = (
            held::<Object>(net, &k.stats),
            held::<Object>(net, &k.latency),
        );
        if let (Some(stats), Some(latency)) = (stats, latency) {
            let trip = float(&source.call(&[])) + float(&latency.get("_effective")) * 2000.0;
            crate::net_say::note_rtt(&stats, trip);
        }
    }

    /// `FcFrameProbe` while a report gathers.
    fn recording(&self) -> Option<Obj> {
        let kit = self.kit.borrow();
        let probe = &kit.as_ref()?.probe;
        (float(&probe.get(&self.k.interval)) > 0.0).then(|| probe.clone())
    }

    /// The predictor's reconciliations so far.
    fn replays(&self, net: &Obj) -> Option<i64> {
        let predictor = held::<Object>(net, &self.k.predictor)?;
        let native = predictor
            .get("_native")
            .try_to::<Gd<crate::predict::GSSimPredictor>>()
            .ok()?;
        Some(native.bind().replays())
    }

    fn receive(&self, net: Obj, payload: &PackedByteArray) -> Variant {
        let Some(result) = self.result() else {
            return Variant::nil();
        };
        crate::net_packets::packet(net, payload.clone(), AUTHORITY, result)
    }

    fn spent_this_frame(&self) -> i64 {
        if self.frame.get() == Engine::singleton().get_process_frames() as i64 {
            self.spent.get()
        } else {
            0
        }
    }

    fn timed(&self, net: Obj, payload: &PackedByteArray) -> Variant {
        let frame = Engine::singleton().get_process_frames() as i64;
        if self.frame.replace(frame) != frame {
            self.spent.set(0);
        }
        let started = Probe::now();
        let received = self.receive(net, payload);
        self.spent.set(self.spent.get() + Probe::now() - started);
        received
    }

    fn fail(&self, code: &str, why: &str) -> Variant {
        self.result().map_or_else(Variant::nil, |mut result| {
            net_glue::fail(&mut result, &code.to_variant(), why)
        })
    }

    fn result(&self) -> Option<Obj> {
        self.kit.borrow().as_ref().map(|kit| kit.result.clone())
    }
}
