//! The numbers a recording samples (`GSProfilerMetrics`, `GSProfilerServer`) and what the engine tells it one event at a
//! time: nodes entering and leaving the tree, and physics time each frame.

use godot::classes::performance::Monitor;
use godot::classes::{MultiplayerPeer, Node, Performance, Time};
use godot::prelude::*;

use crate::game_frame::obj;

const MB: f64 = 1_048_576.0;
/// `ENetConnection.HOST_TOTAL_SENT_DATA` and `HOST_TOTAL_RECEIVED_DATA`: ENet is optional in a template.
const ENET_SENT: i64 = 0;
const ENET_RECEIVED: i64 = 2;

fn whole(of: &Gd<Object>, name: &str) -> i64 {
    of.get(name).try_to_relaxed::<i64>().unwrap_or_default()
}

/// What `of.name()` counts, 0 without such a method.
fn asked(of: Option<Gd<Object>>, name: &str) -> i64 {
    let Some(mut of) = of.filter(|of| of.has_method(name)) else {
        return 0;
    };
    of.call(name, &[])
        .try_to_relaxed::<i64>()
        .unwrap_or_default()
}

fn put_memory(out: &mut VarDictionary) {
    let engine = Performance::singleton();
    out.set("static_mb", engine.get_monitor(Monitor::MEMORY_STATIC) / MB);
    out.set(
        "static_max_mb",
        engine.get_monitor(Monitor::MEMORY_STATIC_MAX) / MB,
    );
    for (name, monitor) in [
        ("objects", Monitor::OBJECT_COUNT),
        ("nodes", Monitor::OBJECT_NODE_COUNT),
        ("orphans", Monitor::OBJECT_ORPHAN_NODE_COUNT),
        ("resources", Monitor::OBJECT_RESOURCE_COUNT),
    ] {
        out.set(name, engine.get_monitor(monitor) as i64);
    }
}

/// One reader of a peer's bytes: its rates are since its own last call.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimProfilerMetrics {
    bytes: [i64; 2],
    before: [i64; 2],
    read_usec: i64,
    /// The `gs_server` service and the node whose multiplayer peer is read, once [method serve] gave them.
    server: Option<InstanceId>,
    at: Option<InstanceId>,
}

#[godot_api]
impl GSSimProfilerMetrics {
    /// Static memory in MB and the object, node, orphan and resource counts.
    #[func]
    fn memory() -> VarDictionary {
        crate::calls::hit("GSSimProfilerMetrics.memory");
        let mut out = VarDictionary::new();
        put_memory(&mut out);
        out
    }

    /// Samples a server from now on: [param at] is the node whose peer is read, [param server] counts its players and
    /// bots (null for none).
    #[func]
    fn serve(&mut self, server: Option<Gd<Object>>, at: Gd<Node>) {
        crate::calls::hit("GSSimProfilerMetrics.serve");
        self.server = server.map(|server| server.instance_id());
        self.at = Some(at.instance_id());
    }

    /// `GSProfilerMetrics.net`: bytes in and out on [param peer] and the rates since the last call.
    #[func(gd_self)]
    fn net(this: Gd<Self>, peer: Option<Gd<MultiplayerPeer>>) -> VarDictionary {
        crate::calls::hit("GSSimProfilerMetrics.net");
        let mut out = VarDictionary::new();
        Self::put_net(this, peer, &mut out);
        out
    }

    /// `GSProfilerServer.net`: the served peer's bytes and rates, its players and bots.
    #[func(gd_self)]
    fn served(this: Gd<Self>) -> VarDictionary {
        crate::calls::hit("GSSimProfilerMetrics.served");
        let mut out = VarDictionary::new();
        Self::put_served(this, &mut out);
        out
    }

    /// The row a recording samples: memory, and the served peer when there is one.
    #[func(gd_self)]
    fn sample(this: Gd<Self>) -> VarDictionary {
        crate::calls::hit("GSSimProfilerMetrics.sample");
        let mut out = VarDictionary::new();
        put_memory(&mut out);
        let serves = this.bind().at.is_some();
        if serves {
            Self::put_served(this, &mut out);
        }
        out
    }
}

impl GSSimProfilerMetrics {
    fn put_served(this: Gd<Self>, out: &mut VarDictionary) {
        let (server, at) = {
            let me = this.bind();
            (me.server, me.at)
        };
        let node = at.and_then(|id| Gd::<Node>::try_from_instance_id(id).ok());
        let peer = node
            .filter(|node| node.is_inside_tree())
            .and_then(|node| node.get_multiplayer())
            .and_then(|multiplayer| multiplayer.get_multiplayer_peer());
        Self::put_net(this, peer, out);
        let server = server.and_then(|id| Gd::<Object>::try_from_instance_id(id).ok());
        let source = server.as_ref().and_then(|of| obj(of, "query_source"));
        let snapshot = source
            .filter(|source| source.has_method("snapshot"))
            .and_then(|mut source| {
                let said = source.call("snapshot", &[]);
                said.try_to::<Gd<Object>>().ok()
            });
        out.set("players", asked(server, "player_count"));
        out.set("bots", asked(snapshot, "bot_count"));
    }

    /// The peer is script or a wrapper that may be: no borrow is held while it is read.
    fn put_net(mut this: Gd<Self>, peer: Option<Gd<MultiplayerPeer>>, out: &mut VarDictionary) {
        let had = this.bind().bytes;
        let read = peer.and_then(|peer| read(peer.upcast(), had));
        out.set("metered", read.is_some());
        let Some(bytes) = read else {
            return;
        };
        let now = Time::singleton().get_ticks_usec() as i64;
        let mut me = this.bind_mut();
        let passed = if me.read_usec > 0 {
            (now - me.read_usec) as f64 / 1.0e6
        } else {
            0.0
        };
        for (i, (total, rate)) in [("bytes_in", "kbps_in"), ("bytes_out", "kbps_out")]
            .into_iter()
            .enumerate()
        {
            let more = (bytes[i] - me.before[i]) as f64 / 1024.0;
            out.set(total, bytes[i]);
            out.set(rate, if passed > 0.0 { more / passed } else { 0.0 });
        }
        me.bytes = bytes;
        me.before = bytes;
        me.read_usec = now;
    }
}

/// Total bytes in and out on `peer`, given the totals `had`; None when it cannot be read. A metered peer says its own;
/// an ENet peer's host statistics are drained and summed, so nothing else may pop them.
fn read(peer: Gd<Object>, had: [i64; 2]) -> Option<[i64; 2]> {
    if peer.is_class("GSSimMeteredPeer") {
        return Some([whole(&peer, "bytes_in"), whole(&peer, "bytes_out")]);
    }
    let mut host = obj(&peer, "host").filter(|host| host.has_method("pop_statistic"))?;
    let mut pop = |what: i64| float_of(&host.call("pop_statistic", &[what.to_variant()]));
    let sent = pop(ENET_SENT);
    Some([had[0] + pop(ENET_RECEIVED), had[1] + sent])
}

/// ENet gives a double.
fn float_of(value: &Variant) -> i64 {
    crate::game_frame::float(value) as i64
}

/// Nodes that entered and left the tree while recording, connected straight to the tree's signals.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNodeTraffic {
    #[var(no_set)]
    added: i64,
    #[var(no_set)]
    removed: i64,
}

#[godot_api]
impl GSSimNodeTraffic {
    #[func]
    fn enter(&mut self, _node: Variant) {
        crate::calls::hit("GSSimNodeTraffic.enter");
        self.added += 1;
    }

    #[func]
    fn leave(&mut self, _node: Variant) {
        crate::calls::hit("GSSimNodeTraffic.leave");
        self.removed += 1;
    }
}

/// The engine's physics time averaged over the frames it was sampled in.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPhysicsTime {
    sum_ms: f64,
    frames: i64,
}

#[godot_api]
impl GSSimPhysicsTime {
    #[func]
    fn sample(&mut self) {
        crate::calls::hit("GSSimPhysicsTime.sample");
        let monitor = Monitor::TIME_PHYSICS_PROCESS;
        self.sum_ms += Performance::singleton().get_monitor(monitor) * 1000.0;
        self.frames += 1;
    }

    #[func]
    fn average_ms(&self) -> f64 {
        crate::calls::hit("GSSimPhysicsTime.average_ms");
        self.sum_ms / self.frames.max(1) as f64
    }
}
