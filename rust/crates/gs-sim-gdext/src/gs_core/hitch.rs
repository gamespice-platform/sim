//! `GSSimHitchLogCore`: what gs-core's `GSHitchLog` stands on. It listens to the engine's frame signals itself, splits
//! every frame (physics, script, render, wait), counts what changed in it and keeps the long ones. The reports stay
//! the script's.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::performance::Monitor;
use godot::classes::rendering_server::RenderingInfo;
use godot::classes::{Performance, RenderingServer, ResourceLoader, SceneTree, Script, Time};
use godot::prelude::*;

use super::frame_cost;

const LOG: &str = "res://addons/gs_core/core/gs_log.gd";
/// New nodes, and log lines among the marks, named per frame.
const MOST_ADDED: usize = 8;
const MOST_LOGGED: usize = 6;
const COUNTERS: [&str; 10] = [
    "compile", "res", "obj", "node", "kb", "vram_kb", "draws", "added", "removed", "logs",
];
/// The place of "draws" in [`COUNTERS`], the one never told as a change.
const DRAWS: usize = 6;

fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

fn ms(from: i64, to: i64) -> f64 {
    (to - from) as f64 / 1000.0
}

/// `path`'s script, loaded.
fn script(path: &str) -> Option<Gd<Script>> {
    ResourceLoader::singleton()
        .load(path)
        .and_then(|found| found.try_cast::<Script>().ok())
}

/// The stamps of the frame in progress, 0 until each is reached.
#[derive(Default, Clone, Copy)]
struct Stamps {
    start: i64,
    physics: i64,
    pre_draw: i64,
    post_draw: i64,
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimHitchLogCore {
    /// A frame at least this long is a hitch.
    #[var]
    #[init(val = 33.0)]
    threshold_ms: f64,
    /// Hitches kept; the oldest is dropped first.
    #[var]
    #[init(val = 400)]
    keep: i64,
    /// Every hitch: {t, ms, physics, script, render, wait, systems, queries, usec, deltas, marks, added}.
    #[var]
    hitches: Array<VarDictionary>,
    #[var]
    frames: i64,
    #[var]
    worst_ms: f64,
    all_ms: Vec<f32>,
    tree: Option<Gd<SceneTree>>,
    running: bool,
    began: i64,
    at: Stamps,
    before: [i64; COUNTERS.len()],
    marks: Vec<GString>,
    added: Vec<GString>,
    roots: Vec<InstanceId>,
    nodes_added: i64,
    nodes_removed: i64,
    log_lines: i64,
    costs: Option<Gd<Script>>,
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimHitchLogCore {
    /// Every frame's split, {t, ms, physics, script, render, wait, systems, queries, events, usec}: `systems`,
    /// `queries` and `events` are GSFrameCost's take, take_queries and take_events (empty while off); `usec` is the
    /// window's stamps [start, first physics, pre draw, post draw, end] (0 when absent).
    #[signal]
    fn frame_measured(rec: VarDictionary);

    /// The same record, only for a frame of at least [member threshold_ms].
    #[signal]
    fn hitched(rec: VarDictionary);

    /// Starts watching `tree`'s frames.
    #[func]
    fn start(&mut self, tree: Option<Gd<SceneTree>>) {
        crate::calls::hit("GSSimHitchLogCore.start");
        let Some(mut tree) = tree.filter(|_| !self.running) else {
            return;
        };
        self.running = true;
        self.began = usec();
        self.at.start = 0;
        self.before = self.read();
        self.costs = script(frame_cost::SCRIPT);
        for (signal, method) in Self::TREE {
            tree.connect(signal, &self.to_gd().callable(method));
        }
        let mut rs = RenderingServer::singleton();
        for (signal, method) in Self::DRAW {
            rs.connect(signal, &self.to_gd().callable(method));
        }
        if let Some(mut bus) = Self::bus() {
            bus.connect("record", &self.to_gd().callable("on_log"));
        }
        self.tree = Some(tree);
    }

    #[func]
    fn stop(&mut self) {
        crate::calls::hit("GSSimHitchLogCore.stop");
        if !self.running {
            return;
        }
        self.running = false;
        if let Some(mut tree) = self.tree.take().filter(|t| t.is_instance_valid()) {
            for (signal, method) in Self::TREE {
                tree.disconnect(signal, &self.to_gd().callable(method));
            }
        }
        let mut rs = RenderingServer::singleton();
        for (signal, method) in Self::DRAW {
            rs.disconnect(signal, &self.to_gd().callable(method));
        }
        if let Some(mut bus) = Self::bus() {
            bus.disconnect("record", &self.to_gd().callable("on_log"));
        }
    }

    /// Attaches `label` to the frame in progress, for the event the caller knows about.
    #[func]
    fn mark(&mut self, label: GString) {
        crate::calls::hit("GSSimHitchLogCore.mark");
        self.marks.push(label);
    }

    /// Microseconds since [method start].
    #[func]
    fn watched_usec(&self) -> i64 {
        crate::calls::hit("GSSimHitchLogCore.watched_usec");
        usec() - self.began
    }

    /// The `p`th percentile frame time in ms (0..1), over every frame seen.
    #[func]
    fn percentile(&self, p: f64) -> f64 {
        crate::calls::hit("GSSimHitchLogCore.percentile");
        if self.all_ms.is_empty() {
            return 0.0;
        }
        let mut sorted = self.all_ms.clone();
        sorted.sort_by(f32::total_cmp);
        let last = sorted.len() - 1;
        f64::from(sorted[((p * last as f64) as i64).clamp(0, last as i64) as usize])
    }

    #[func]
    fn on_added(&mut self, node: Gd<Node>) {
        crate::calls::hit("GSSimHitchLogCore.on_added");
        self.nodes_added += 1;
        if self.added.len() >= MOST_ADDED {
            return;
        }
        // Only the root of each new subtree: its children would fill the list with one scene.
        let Some(parent) = node.get_parent() else {
            return;
        };
        if self.roots.contains(&parent.instance_id()) {
            return;
        }
        self.roots.push(node.instance_id());
        let kind = match node.get_script() {
            Some(script) => {
                let path = script.get_path().to_string();
                path.rsplit('/').next().unwrap_or_default().to_string()
            }
            None => node.get_class().to_string(),
        };
        let at = ms(self.at.start, usec());
        self.added.push(GString::from(&format!(
            "{}({kind})@{at:.0}ms",
            node.get_name()
        )));
    }

    #[func]
    fn on_removed(&mut self, _node: Gd<Node>) {
        crate::calls::hit("GSSimHitchLogCore.on_removed");
        self.nodes_removed += 1;
    }

    #[func]
    fn on_log(&mut self, rec: VarDictionary) {
        crate::calls::hit("GSSimHitchLogCore.on_log");
        self.log_lines += 1;
        if self.marks.len() >= MOST_LOGGED {
            return;
        }
        let said = |key: &str| {
            rec.get(key)
                .map_or_else(String::new, |v| v.stringify().to_string())
        };
        let message: String = said("message").chars().take(48).collect();
        let line = format!("log {}: {message}", said("channel"));
        self.marks.push(GString::from(&line));
    }

    #[func]
    fn on_physics(&mut self) {
        crate::calls::hit("GSSimHitchLogCore.on_physics");
        if self.at.physics == 0 {
            self.at.physics = usec();
        }
    }

    #[func]
    fn on_pre_draw(&mut self) {
        crate::calls::hit("GSSimHitchLogCore.on_pre_draw");
        self.at.pre_draw = usec();
    }

    #[func]
    fn on_post_draw(&mut self) {
        crate::calls::hit("GSSimHitchLogCore.on_post_draw");
        self.at.post_draw = usec();
    }

    /// The end of one frame's window and the start of the next. No borrow is held while a listener runs.
    #[func(gd_self)]
    fn on_process(mut this: Gd<Self>) {
        crate::calls::hit("GSSimHitchLogCore.on_process");
        let now = usec();
        if this.bind().at.start != 0 {
            let heard = this.has_connections("frame_measured");
            let costs = this.bind().costs.clone();
            let spent = costs.as_ref().map(frame_cost::drain).unwrap_or_default();
            let told = this.bind_mut().finish(now, heard, spent);
            if let Some((mut rec, hitch)) = told {
                this.emit_signal("frame_measured", &[rec.to_variant()]);
                if hitch {
                    this.emit_signal("hitched", &[rec.to_variant()]);
                    // Kept hitches would otherwise hold every traced span; listeners read them during the emit.
                    rec.remove("events");
                }
            }
        }
        let mut log = this.bind_mut();
        log.at = Stamps {
            start: now,
            ..Stamps::default()
        };
        log.marks.clear();
        log.added.clear();
        log.roots.clear();
        // The frame about to run is compared with this reading.
        log.before = log.read();
    }
}

impl GSSimHitchLogCore {
    const TREE: [(&'static str, &'static str); 4] = [
        ("physics_frame", "on_physics"),
        ("process_frame", "on_process"),
        ("node_added", "on_added"),
        ("node_removed", "on_removed"),
    ];
    const DRAW: [(&'static str, &'static str); 2] = [
        ("frame_pre_draw", "on_pre_draw"),
        ("frame_post_draw", "on_post_draw"),
    ];

    /// Where every log record is announced (`GSLog.signals()`).
    fn bus() -> Option<Gd<Object>> {
        let bus = script(LOG)?.call("signals", &[]);
        bus.try_to::<Option<Gd<Object>>>().ok().flatten()
    }

    /// The counters that betray a cause, in the order of [`COUNTERS`].
    fn read(&self) -> [i64; COUNTERS.len()] {
        let rs = RenderingServer::singleton();
        let perf = Performance::singleton();
        let monitor = |m: Monitor| perf.get_monitor(m) as i64;
        let compiles = [
            RenderingInfo::PIPELINE_COMPILATIONS_MESH,
            RenderingInfo::PIPELINE_COMPILATIONS_SURFACE,
            RenderingInfo::PIPELINE_COMPILATIONS_DRAW,
            RenderingInfo::PIPELINE_COMPILATIONS_SPECIALIZATION,
        ];
        [
            compiles
                .into_iter()
                .map(|info| rs.get_rendering_info(info) as i64)
                .sum(),
            monitor(Monitor::OBJECT_RESOURCE_COUNT),
            monitor(Monitor::OBJECT_COUNT),
            monitor(Monitor::OBJECT_NODE_COUNT),
            monitor(Monitor::MEMORY_STATIC) / 1024,
            monitor(Monitor::RENDER_VIDEO_MEM_USED) / 1024,
            monitor(Monitor::RENDER_TOTAL_DRAW_CALLS_IN_FRAME),
            self.nodes_added,
            self.nodes_removed,
            self.log_lines,
        ]
    }

    /// Splits the frame that ended at `now`: its record and whether it is a hitch, or nothing when it is neither long
    /// nor `heard`. A hitch is kept before it is told.
    fn finish(
        &mut self,
        now: i64,
        heard: bool,
        [systems, queries, events]: [VarDictionary; 3],
    ) -> Option<(VarDictionary, bool)> {
        let at = self.at;
        let wall = ms(at.start, now);
        self.frames += 1;
        self.all_ms.push(wall as f32);
        self.worst_ms = self.worst_ms.max(wall);
        let hitch = wall >= self.threshold_ms;
        if !hitch && !heard {
            return None;
        }
        // The window runs from one process_frame to the next: the previous frame's scripts and draw, then this
        // iteration's physics steps. Headless has no draw, so scripts take the rest.
        let physics = if at.physics != 0 {
            ms(at.physics, now)
        } else {
            0.0
        };
        let (scripts, render) = if at.pre_draw != 0 {
            let drawn = if at.post_draw != 0 { at.post_draw } else { now };
            (ms(at.start, at.pre_draw), ms(at.pre_draw, drawn))
        } else {
            ((wall - physics).max(0.0), 0.0)
        };
        let stamps = [at.start, at.physics, at.pre_draw, at.post_draw, now];
        let mut rec = VarDictionary::new();
        rec.set("t", (at.start - self.began) as f64 / 1.0e6);
        rec.set("ms", wall);
        rec.set("physics", physics);
        rec.set("script", scripts);
        rec.set("render", render);
        rec.set("wait", (wall - physics - scripts - render).max(0.0));
        rec.set("systems", &systems);
        rec.set("queries", &queries);
        rec.set("events", &events);
        rec.set("usec", &PackedInt64Array::from(stamps));
        if !hitch {
            return Some((rec, false));
        }
        let after = self.read();
        let mut deltas = VarDictionary::new();
        for (i, name) in COUNTERS.into_iter().enumerate() {
            let change = after[i] - self.before[i];
            if change != 0 && i != DRAWS {
                deltas.set(name, change);
            }
        }
        let list = |of: &[GString]| of.iter().cloned().collect::<Array<GString>>();
        rec.set("deltas", &deltas);
        rec.set("marks", &list(&self.marks));
        rec.set("added", &list(&self.added));
        self.hitches.push(&rec);
        if self.hitches.len() as i64 > self.keep {
            self.hitches.pop_front();
        }
        Some((rec, true))
    }
}
