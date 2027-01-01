//! Fatal Contact's process boundaries. Trace timestamps use the same microsecond clock
//! as GSFrameCost. The first and last nodes have the priorities set by the game.
use godot::classes::{RenderingServer, Time};
use godot::prelude::*;

use crate::game_frame::obj;
use crate::names::{names, read, write};

names!(Keys {
    trace, ids = "_ids", names = "_names", events = "_events",
    head = "arena.pf_head", head_signals = "arena.pf_head_signals", nodes = "arena.pf_nodes",
    tail = "arena.pf_tail", tail_msgq = "arena.pf_tail_msgq", tail_timers = "arena.pf_tail_timers",
    mq_head = "arena.mq.head", split_depth, msgq_split, first, span_name, mq_name
});
thread_local! { static KEYS: Keys = Keys::default(); }

fn now() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

fn tracing(cost: &Gd<Object>) -> bool {
    KEYS.with(|k| read(cost, &k.trace))
}

pub(crate) fn charge(cost: &mut Gd<Object>, system: &str, start: i64) {
    let end = now();
    let name = StringName::from(system);
    if tracing(cost) {
        span(cost, &name, start, end);
    }
    let rows_key = StringName::from("_rows");
    let mut rows: VarDictionary = read(cost, &rows_key);
    let mut row = rows
        .get(&name)
        .and_then(|v| v.try_to::<PackedInt64Array>().ok())
        .unwrap_or_else(|| PackedInt64Array::from(vec![0, 0, 0]));
    let elapsed = end - start;
    row[0] += elapsed;
    row[1] += 1;
    row[2] = row[2].max(elapsed);
    rows.set(&name, &row);
    write(cost, &rows_key, rows);
}

fn span(cost: &mut Gd<Object>, name: &StringName, start: i64, end: i64) {
    if start <= 0 || end < start {
        return;
    }
    KEYS.with(|k| {
        let mut ids: VarDictionary = read(cost, &k.ids);
        let id = ids
            .get(name)
            .and_then(|v| v.try_to::<i64>().ok())
            .unwrap_or_else(|| {
                let mut names: Array<StringName> = read(cost, &k.names);
                let id = names.len() as i64;
                names.push(name);
                ids.set(name, id);
                id
            });
        let mut events: PackedInt64Array = read(cost, &k.events);
        events.push(start);
        events.push(end);
        events.push(id);
        write(cost, &k.events, events);
    });
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcProcessSpans {
    cost: Option<Gd<Object>>,
    frame: i64,
    late: i64,
    first: i64,
    last: i64,
    msgq: i64,
    open: Option<(StringName, i64)>,
    queue: Option<(StringName, i64)>,
    connected: bool,
    markers: bool,
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimFcProcessSpans {
    fn enter_tree(&mut self) {
        let node = self.to_gd();
        self.cost = obj(&node.clone().upcast(), "_cost");
        let Some(mut tree) = node.get_tree_or_null() else {
            return;
        };
        tree.connect("process_frame", &node.callable("_on_process_frame"));
        RenderingServer::singleton().connect("frame_pre_draw", &node.callable("_on_pre_draw"));
    }

    fn exit_tree(&mut self) {
        let node = self.to_gd();
        if let Some(mut tree) = node.get_tree_or_null() {
            tree.disconnect("process_frame", &node.callable("_on_process_frame"));
            if self.connected {
                tree.disconnect("process_frame", &node.callable("_on_process_frame_late"));
                self.connected = false;
            }
        }
        RenderingServer::singleton().disconnect("frame_pre_draw", &node.callable("_on_pre_draw"));
        self.cost = None;
    }

    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd();
        let Some(cost) = self.cost.as_mut().filter(|cost| tracing(cost)) else {
            self.first = 0;
            self.open = None;
            self.queue = None;
            return;
        };
        let at = now();
        if !self.connected
            && let Some(mut tree) = node.get_tree_or_null()
        {
            tree.connect("process_frame", &node.callable("_on_process_frame_late"));
            self.connected = true;
        }
        let frame = self.frame;
        let late = self.late;
        KEYS.with(|k| {
            span(cost, &k.head, frame, at);
            if late > frame {
                span(cost, &k.head_signals, frame, late);
            }
            self.first = at;
            if read::<bool>(&node, &k.msgq_split) {
                node.call_deferred("mq_mark", &[k.mq_head.to_variant()]);
            }
            if !self.markers && read::<i64>(&node, &k.split_depth) > 0 {
                self.markers = true;
                node.call_deferred("_put_markers", &[]);
            }
        });
    }
}

#[godot_api]
impl GSSimFcProcessSpans {
    #[func]
    fn _on_process_frame(&mut self) {
        self.frame = self
            .cost
            .as_ref()
            .filter(|cost| tracing(cost))
            .map_or(0, |_| now());
        self.late = 0;
    }

    #[func]
    fn _on_process_frame_late(&mut self) {
        self.late = self
            .cost
            .as_ref()
            .filter(|cost| tracing(cost))
            .map_or(0, |_| now());
    }

    #[func]
    fn _on_pre_draw(&mut self) {
        let last = std::mem::take(&mut self.last);
        if last <= 0 {
            return;
        }
        if let Some(cost) = self.cost.as_mut().filter(|cost| tracing(cost)) {
            KEYS.with(|k| span(cost, &k.tail, last, now() - 1));
        }
    }

    #[func]
    fn mq_mark(&mut self, name: StringName) {
        if self.last == 0 {
            self.queue = None;
            return;
        }
        let Some(cost) = self.cost.as_mut().filter(|cost| tracing(cost)) else {
            return;
        };
        let at = now();
        if let Some((name, start)) = self.queue.replace((name, at)) {
            span(cost, &name, start, at);
        }
    }

    #[func]
    fn _tail_msgq(&mut self) {
        if self.last == 0 {
            return;
        }
        let Some(cost) = self.cost.as_mut().filter(|cost| tracing(cost)) else {
            return;
        };
        let at = now();
        if let Some((name, start)) = self.queue.take() {
            span(cost, &name, start, at);
        }
        KEYS.with(|k| span(cost, &k.tail_msgq, self.last, at));
        self.msgq = at;
    }

    #[func]
    fn _tail_timers(&mut self) {
        let at = std::mem::take(&mut self.msgq);
        if at <= 0 {
            return;
        }
        if let Some(cost) = self.cost.as_mut().filter(|cost| tracing(cost)) {
            KEYS.with(|k| span(cost, &k.tail_timers, at, now()));
        }
    }
}

impl GSSimFcProcessSpans {
    fn split(&mut self, name: StringName, queue: StringName) {
        let Some(cost) = self.cost.as_mut().filter(|cost| tracing(cost)) else {
            return;
        };
        let at = now();
        if let Some((name, start)) = self.open.replace((name, at)) {
            span(cost, &name, start, at);
        }
        if !queue.is_empty() {
            self.to_gd().call_deferred("mq_mark", &[queue.to_variant()]);
        }
    }

    fn finish(&mut self) {
        let Some(cost) = self.cost.as_mut().filter(|cost| tracing(cost)) else {
            self.last = 0;
            return;
        };
        let at = now();
        if let Some((name, start)) = self.open.take() {
            span(cost, &name, start, at);
        }
        KEYS.with(|k| span(cost, &k.nodes, self.first, at));
        self.last = at;
        self.msgq = 0;
        let mut node = self.to_gd();
        if !KEYS.with(|k| read::<i64>(&node, &k.split_depth) > 0) {
            return;
        }
        node.call_deferred("_tail_msgq", &[]);
        if let Some(mut tree) = node.get_tree_or_null() {
            let mut timer = tree.create_timer(0.0);
            timer.connect("timeout", &node.callable("_tail_timers"));
        }
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcProcessEdge {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimFcProcessEdge {
    fn process(&mut self, _delta: f64) {
        let edge = self.to_gd();
        KEYS.with(|k| {
            let Ok(mut first) = edge.get(&k.first).try_to::<Gd<GSSimFcProcessSpans>>() else {
                return;
            };
            let mut spans = first.bind_mut();
            if edge.get("last").booleanize() {
                spans.finish();
            } else {
                spans.split(read(&edge, &k.span_name), read(&edge, &k.mq_name));
            }
        });
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcOwnerNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimFcOwnerNode {
    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        let Some(server) = obj(&node.clone().upcast(), "server") else {
            return;
        };
        if owner(&server) == 0 {
            return;
        }
        node.set_process(false);
        let Some(module) = obj(&node.clone().upcast(), "module") else {
            return;
        };
        let Some(quota) = obj(&module, "_bot_quota") else {
            return;
        };
        let Some(mut mode) = obj(&quota, "mode_cvar") else {
            return;
        };
        let Some(mut count) = obj(&quota, "quota_cvar") else {
            return;
        };
        let target = count
            .call("get_int", &[])
            .try_to_relaxed::<i64>()
            .unwrap_or_default()
            + 1;
        count.call("force_set", &[target.to_string().to_variant()]);
        mode.call("force_set", &["fill".to_variant()]);
    }
}

#[godot_api]
impl GSSimFcOwnerNode {
    #[func(gd_self)]
    fn owner_peer(this: Gd<Self>) -> i64 {
        obj(&this.clone().upcast(), "server").as_ref().map_or(0, owner)
    }
}

fn owner(server: &Gd<Object>) -> i64 {
    let sessions = server
        .get("_sessions")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    for (_, value) in sessions.iter_shared() {
        if let Ok(session) = value.try_to::<Gd<Object>>()
            && !session.get("local").booleanize()
        {
            return session.get("peer_id").try_to().unwrap_or_default();
        }
    }
    0
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcLaunchNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimFcLaunchNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        let waited = node.get("_waited").try_to_relaxed::<f64>().unwrap_or_default() + delta;
        node.set("_waited", &waited.to_variant());
        let claimed = obj(&node.clone().upcast(), "console").is_some_and(|console| {
            let lines = node
                .get("_pending")
                .try_to::<Array<GString>>()
                .unwrap_or_default();
            lines.iter_shared().any(|line| {
                let text = line.to_string();
                let name = text.split(' ').next().unwrap_or_default();
                claims(&console, name)
            })
        });
        if claimed || waited >= 10.0 {
            node.set_process(false);
            node.call_deferred(if claimed { "_run_ready" } else { "_give_up" }, &[]);
        }
    }
}

fn claims(console: &Gd<Object>, name: &str) -> bool {
    let script = console
        .get_script()
        .map(|s| s.get_path().to_string())
        .unwrap_or_default();
    let lower = name.to_lowercase();
    if script.ends_with("/gs_console_local.gd") {
        return ["_commands", "_vars"].iter().any(|key| {
            console
                .get(*key)
                .try_to::<VarDictionary>()
                .is_ok_and(|table| table.contains_key(lower.as_str()))
        });
    }
    if script.ends_with("/fc_host_console.gd") {
        return obj(console, "local").is_some_and(|local| claims(&local, name))
            || obj(console, "source").is_some_and(|source| {
                source
                    .get("_known")
                    .try_to::<PackedStringArray>()
                    .is_ok_and(|known| {
                        known
                            .as_slice()
                            .iter()
                            .any(|entry| entry.to_string() == lower)
                    })
            });
    }
    console
        .clone()
        .call("claims", &[name.to_variant()])
        .booleanize()
}
