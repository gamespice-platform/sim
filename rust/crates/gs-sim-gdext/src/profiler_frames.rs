//! gs-profiler's per-frame work, from the record gs-core's hitch log measures of each frame. `GSSimFrameAverages` runs
//! while the profiler watches; `GSSimFrameLog` only while it records. The script builds the reports from both.

use godot::builtin::AnyDictionary;
use godot::classes::performance::Monitor;
use godot::classes::{Engine, Performance, RenderingServer, Time};
use godot::obj::EngineEnum;
use godot::prelude::*;
use std::collections::BTreeMap;

use crate::game_frame::float;

const PHASES: [&str; 4] = ["physics", "script", "render", "wait"];
/// The weight of the new frame in the watched averages.
const WEIGHT: f64 = 0.1;
/// A system that stopped reporting is dropped once its average is this small.
const DROP_BELOW_MS: f64 = 0.005;

fn number(of: &AnyDictionary, key: &str) -> f64 {
    of.get(key).map_or(0.0, |v| float(&v))
}

fn inner(of: &AnyDictionary, key: &str) -> Option<AnyDictionary> {
    of.get(key)?.try_to::<AnyDictionary>().ok()
}

/// The {name: {...}} entries of `of`.
fn rows(of: &AnyDictionary) -> Vec<(String, AnyDictionary)> {
    let mut out = Vec::new();
    for key in of.keys_array().iter_shared() {
        let row = of.get(&key).unwrap_or_default();
        if let Ok(row) = row.try_to::<AnyDictionary>() {
            out.push((key.stringify().to_string(), row));
        }
    }
    out
}

fn phases_of(values: [f64; 4]) -> VarDictionary {
    let mut out = VarDictionary::new();
    for (name, value) in PHASES.iter().zip(values) {
        out.set(*name, value);
    }
    out
}

/// What one system cost in all the frames of a recording.
#[derive(Default)]
struct SystemSum {
    ms: f64,
    calls: i64,
    worst_ms: f64,
    what: String,
}

/// The moving averages the overlay and the status line show, and a recording's sums.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFrameAverages {
    ms: f64,
    phases: [f64; 4],
    systems: BTreeMap<String, f64>,
    rec_frames: Vec<f32>,
    rec_phases: [f64; 4],
    rec_systems: BTreeMap<String, SystemSum>,
}

#[godot_api]
impl GSSimFrameAverages {
    /// Takes one frame's record; its sums too while [param recording].
    #[func]
    pub(crate) fn step(&mut self, rec: VarDictionary, recording: bool) {
        crate::calls::hit("GSSimFrameAverages.step");
        let rec = rec.upcast_any_dictionary();
        let ms = number(&rec, "ms");
        self.ms += (ms - self.ms) * WEIGHT;
        let systems = match inner(&rec, "systems") {
            Some(of) => rows(&of),
            None => Vec::new(),
        };
        self.systems.retain(|name, average| {
            if systems.iter().any(|(there, _)| there == name) {
                return true;
            }
            *average *= 1.0 - WEIGHT;
            *average >= DROP_BELOW_MS
        });
        for (name, row) in &systems {
            let average = self.systems.entry(name.clone()).or_default();
            *average += (number(row, "ms") - *average) * WEIGHT;
        }
        for (i, name) in PHASES.iter().enumerate() {
            let spent = number(&rec, name);
            self.phases[i] += (spent - self.phases[i]) * WEIGHT;
            if recording {
                self.rec_phases[i] += spent;
            }
        }
        if !recording {
            return;
        }
        self.rec_frames.push(ms as f32);
        for (name, row) in systems {
            let sum = self.rec_systems.entry(name).or_default();
            sum.ms += number(&row, "ms");
            sum.calls += number(&row, "calls") as i64;
            let worst = number(&row, "worst_ms");
            if worst >= sum.worst_ms {
                sum.worst_ms = worst;
                let what = row.get("what").unwrap_or_default().stringify();
                if !what.is_empty() {
                    sum.what = what.to_string();
                }
            }
        }
    }

    /// Forgets the sums of the last recording; the averages stay.
    #[func]
    fn begin(&mut self) {
        crate::calls::hit("GSSimFrameAverages.begin");
        self.rec_frames.clear();
        self.rec_phases = [0.0; 4];
        self.rec_systems.clear();
    }

    /// The average frame, ms.
    #[func]
    fn frame_ms(&self) -> f64 {
        crate::calls::hit("GSSimFrameAverages.frame_ms");
        self.ms
    }

    /// The average ms of each phase.
    #[func]
    fn phases(&self) -> VarDictionary {
        crate::calls::hit("GSSimFrameAverages.phases");
        phases_of(self.phases)
    }

    /// The average ms of each system.
    #[func]
    fn systems(&self) -> VarDictionary {
        crate::calls::hit("GSSimFrameAverages.systems");
        let mut out = VarDictionary::new();
        for (name, average) in &self.systems {
            out.set(name.as_str(), *average);
        }
        out
    }

    /// Every recorded frame's ms.
    #[func]
    fn recorded_frames(&self) -> PackedFloat32Array {
        crate::calls::hit("GSSimFrameAverages.recorded_frames");
        packed(&self.rec_frames)
    }

    /// The recording's ms in each phase.
    #[func]
    fn recorded_phases(&self) -> VarDictionary {
        crate::calls::hit("GSSimFrameAverages.recorded_phases");
        phases_of(self.rec_phases)
    }

    /// The recording's {system: {ms, calls, worst_ms, what}}.
    #[func]
    fn recorded_systems(&self) -> VarDictionary {
        crate::calls::hit("GSSimFrameAverages.recorded_systems");
        let mut out = VarDictionary::new();
        for (name, sum) in &self.rec_systems {
            let mut row = VarDictionary::new();
            row.set("ms", sum.ms);
            row.set("calls", sum.calls);
            row.set("worst_ms", sum.worst_ms);
            row.set("what", sum.what.as_str());
            out.set(name.as_str(), &row.to_variant());
        }
        out
    }
}

/// The physics queries of one kind a system made.
#[derive(Default)]
struct QuerySum {
    ms: f64,
    calls: i64,
    worst_ms: f64,
}

/// One recording's frame columns: times, phases, engine monitors, counters, physics ticks and queries.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFrameLog {
    /// The monitors read each frame and what each is multiplied by.
    monitors: Vec<(Monitor, f64)>,
    /// 0 no render times, 1 the cpu and gpu ms of `viewport`, 2 its draw split too.
    render: i64,
    #[init(val = Rid::Invalid)]
    viewport: Rid,
    counters: Vec<Callable>,
    timeline: bool,
    budget_ms: f64,
    flag_x: f64,
    flag_min_ms: f64,
    /// A frame longer than this is kept whole.
    #[init(val = f64::INFINITY)]
    keep_above: f64,

    frames: Vec<f32>,
    times: Vec<f32>,
    phases: [Vec<f32>; 4],
    /// The monitors, then the render numbers.
    columns: Vec<Vec<f32>>,
    counted: Vec<Vec<f32>>,
    ticks: i64,
    histogram: BTreeMap<i64, i64>,
    catch_up: i64,
    spiral: i64,
    spans: i64,
    overhead_us: i64,
    overhead_max_us: i64,
    queries: BTreeMap<String, BTreeMap<String, QuerySum>>,
    /// The running average the timeline flags against, and what it was before the last frame.
    average: f64,
    average_before: f64,
    churn_first: [f64; 3],
    churn_last: [f64; 3],
    churn_up: [f64; 3],
}

fn packed(column: &[f32]) -> PackedFloat32Array {
    PackedFloat32Array::from(column)
}

/// Column `at`, empty when there is none.
fn nth(columns: &[Vec<f32>], at: i64) -> PackedFloat32Array {
    let at = usize::try_from(at).unwrap_or(usize::MAX);
    match columns.get(at) {
        Some(column) => packed(column),
        None => PackedFloat32Array::new(),
    }
}

/// Objects, resources and static bytes alive now.
fn churn_now() -> [f64; 3] {
    let engine = Performance::singleton();
    [
        engine.get_monitor(Monitor::OBJECT_COUNT),
        engine.get_monitor(Monitor::OBJECT_RESOURCE_COUNT),
        engine.get_monitor(Monitor::MEMORY_STATIC),
    ]
}

#[godot_api]
impl GSSimFrameLog {
    /// Starts an empty recording. [param monitors] are the engine monitors read each frame and [param scales] what each
    /// is multiplied by; [param render] is 0 for no render times, 1 for [param viewport]'s cpu and gpu ms, 2 for its
    /// draw split too; every callable of [param counters] gives a number each frame.
    #[func]
    fn begin(
        &mut self,
        monitors: PackedInt64Array,
        scales: PackedFloat64Array,
        render: i64,
        viewport: Rid,
        counters: VarArray,
    ) {
        crate::calls::hit("GSSimFrameLog.begin");
        let mut read = Vec::new();
        for (id, scale) in monitors.as_slice().iter().zip(scales.as_slice()) {
            if let Some(monitor) = Monitor::try_from_ord(*id as i32) {
                read.push((monitor, *scale));
            }
        }
        let mut called = Vec::new();
        for counter in counters.iter_shared() {
            let count = counter.try_to::<Callable>();
            called.push(count.unwrap_or_else(|_| Callable::invalid()));
        }
        let extra = match render {
            0 => 0,
            1 => 2,
            _ => 9,
        };
        let now = churn_now();
        self.columns = vec![Vec::new(); read.len() + extra];
        self.counted = vec![Vec::new(); called.len()];
        self.monitors = read;
        self.counters = called;
        self.render = render;
        self.viewport = viewport;
        self.churn_first = now;
        self.churn_last = now;
    }

    /// Flags frames for the timeline: one over [param budget_ms], or [param times] the running average and at least
    /// [param min_ms] above it.
    #[func]
    fn flag_frames(&mut self, budget_ms: f64, times: f64, min_ms: f64) {
        crate::calls::hit("GSSimFrameLog.flag_frames");
        self.timeline = true;
        self.budget_ms = budget_ms;
        self.flag_x = times;
        self.flag_min_ms = min_ms;
    }

    /// Asks for every frame longer than [param ms].
    #[func]
    fn keep_above(&mut self, ms: f64) {
        crate::calls::hit("GSSimFrameLog.keep_above");
        self.keep_above = ms;
    }

    /// Adds one frame's record, in which [param ticks] physics ticks ran. Gives 1 when the timeline flags it, plus 2
    /// when it is one to keep whole.
    #[func]
    pub(crate) fn add(&mut self, rec: VarDictionary, ticks: i64) -> i64 {
        crate::calls::hit("GSSimFrameLog.add");
        let rec = rec.upcast_any_dictionary();
        let ms = number(&rec, "ms");
        self.frames.push(ms as f32);
        for (column, name) in self.phases.iter_mut().zip(PHASES) {
            column.push(number(&rec, name) as f32);
        }
        self.ticks += ticks;
        *self.histogram.entry(ticks).or_default() += 1;
        if ticks > 1 {
            self.catch_up += 1;
        }
        if ticks >= i64::from(Engine::singleton().get_max_physics_steps_per_frame()) {
            self.spiral += 1;
        }
        self.read_columns();
        for (column, counter) in self.counted.iter_mut().zip(&self.counters) {
            let count = if counter.is_valid() {
                float(&counter.call(&[]))
            } else {
                0.0
            };
            column.push(count as f32);
        }
        let now = churn_now();
        for (i, value) in now.iter().enumerate() {
            self.churn_up[i] += (value - self.churn_last[i]).max(0.0);
        }
        self.churn_last = now;
        if let Some(queries) = inner(&rec, "queries") {
            self.add_queries(&queries);
        }
        let events = inner(&rec, "events").and_then(|of| of.get("events"));
        if let Some(events) = events.and_then(|v| v.try_to::<PackedInt64Array>().ok()) {
            self.spans += events.len() as i64 / 3;
        }
        let mut flags = 0;
        if self.timeline && self.time_frame(number(&rec, "t"), ms) {
            flags += 1;
        }
        if ms > self.keep_above {
            flags += 2;
        }
        flags
    }

    /// Charges the profiler's own work since [param from_usec] to the recording and gives it in microseconds.
    #[func]
    pub(crate) fn charge(&mut self, from_usec: i64) -> i64 {
        crate::calls::hit("GSSimFrameLog.charge");
        let now = Time::singleton().get_ticks_usec() as i64;
        let spent = now - from_usec;
        self.overhead_us += spent;
        self.overhead_max_us = self.overhead_max_us.max(spent);
        spent
    }

    /// The running average the last frame was compared with.
    #[func]
    fn average_before(&self) -> f64 {
        crate::calls::hit("GSSimFrameLog.average_before");
        self.average_before
    }

    /// One number of every frame: [param what] 0 its ms, 1 when it was (timeline only), 2 to 5 its phases.
    #[func]
    fn frames(&self, what: i64) -> PackedFloat32Array {
        crate::calls::hit("GSSimFrameLog.frames");
        match what {
            0 => packed(&self.frames),
            1 => packed(&self.times),
            _ => nth(&self.phases, what - 2),
        }
    }

    /// Column [param at]: the monitors in the order given to [method begin], then the render numbers.
    #[func]
    fn column(&self, at: i64) -> PackedFloat32Array {
        crate::calls::hit("GSSimFrameLog.column");
        nth(&self.columns, at)
    }

    /// The last frame's value of every column.
    #[func]
    fn last_columns(&self) -> PackedFloat32Array {
        crate::calls::hit("GSSimFrameLog.last_columns");
        let mut out = PackedFloat32Array::new();
        for column in &self.columns {
            out.push(column.last().copied().unwrap_or_default());
        }
        out
    }

    /// What counter [param at] gave each frame.
    #[func]
    fn counted(&self, at: i64) -> PackedFloat32Array {
        crate::calls::hit("GSSimFrameLog.counted");
        nth(&self.counted, at)
    }

    /// The sums: ticks, histogram {ticks in a frame: frames}, catch_up, spiral, spans, overhead_us, overhead_max_us.
    #[func]
    fn sums(&self) -> VarDictionary {
        crate::calls::hit("GSSimFrameLog.sums");
        let mut histogram = VarDictionary::new();
        for (ticks, frames) in &self.histogram {
            histogram.set(*ticks, *frames);
        }
        let mut out = VarDictionary::new();
        out.set("ticks", self.ticks);
        out.set("histogram", &histogram.to_variant());
        out.set("catch_up", self.catch_up);
        out.set("spiral", self.spiral);
        out.set("spans", self.spans);
        out.set("overhead_us", self.overhead_us);
        out.set("overhead_max_us", self.overhead_max_us);
        out
    }

    /// The physics queries as {system: {kind: {ms, calls, worst_ms}}}.
    #[func]
    fn queries(&self) -> VarDictionary {
        crate::calls::hit("GSSimFrameLog.queries");
        let mut out = VarDictionary::new();
        for (system, kinds) in &self.queries {
            let mut by_kind = VarDictionary::new();
            for (kind, sum) in kinds {
                let mut row = VarDictionary::new();
                row.set("ms", sum.ms);
                row.set("calls", sum.calls);
                row.set("worst_ms", sum.worst_ms);
                by_kind.set(kind.as_str(), &row.to_variant());
            }
            out.set(system.as_str(), &by_kind.to_variant());
        }
        out
    }

    /// Objects, resources and static bytes: what each grew by over the frames it grew in, then its net change.
    #[func]
    fn churn(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimFrameLog.churn");
        let mut out = PackedFloat64Array::from(self.churn_up.as_slice());
        for (last, first) in self.churn_last.iter().zip(self.churn_first) {
            out.push(last - first);
        }
        out
    }
}

impl GSSimFrameLog {
    fn read_columns(&mut self) {
        let engine = Performance::singleton();
        let mut now = Vec::with_capacity(self.columns.len());
        for (monitor, scale) in &self.monitors {
            now.push(engine.get_monitor(*monitor) * scale);
        }
        if self.render > 0 {
            self.read_render(&mut now);
        }
        for (column, value) in self.columns.iter_mut().zip(now) {
            column.push(value as f32);
        }
    }

    /// The draw split (visible, shadow and canvas draws; visible and shadow primitives, then objects), then the cpu
    /// and gpu ms. Asked by name: only a recording with render times on pays for it.
    fn read_render(&self, now: &mut Vec<f64>) {
        let mut server = RenderingServer::singleton();
        let there = self.viewport.is_valid();
        let viewport = self.viewport.to_variant();
        if self.render > 1 {
            // RenderingServer.ViewportRenderInfoType, then ViewportRenderInfo.
            for (pass, info) in [(0, 2), (1, 2), (2, 2), (0, 1), (1, 1), (0, 0), (1, 0)] {
                let args = [viewport.clone(), pass.to_variant(), info.to_variant()];
                now.push(if there {
                    float(&server.call("viewport_get_render_info", &args))
                } else {
                    0.0
                });
            }
        }
        let mut cpu = float(&server.call("get_frame_setup_time_cpu", &[]));
        let mut gpu = 0.0;
        if there {
            let of = [viewport];
            cpu += float(&server.call("viewport_get_measured_render_time_cpu", &of));
            gpu = float(&server.call("viewport_get_measured_render_time_gpu", &of));
        }
        now.push(cpu);
        now.push(gpu);
    }

    fn add_queries(&mut self, queries: &AnyDictionary) {
        for (system, kinds) in rows(queries) {
            let by_kind = self.queries.entry(system).or_default();
            for (kind, row) in rows(&kinds) {
                let sum = by_kind.entry(kind).or_default();
                sum.ms += number(&row, "ms");
                sum.calls += number(&row, "calls") as i64;
                sum.worst_ms = sum.worst_ms.max(number(&row, "worst_ms"));
            }
        }
    }

    /// Notes when the frame was; whether the timeline flags it.
    fn time_frame(&mut self, at: f64, ms: f64) -> bool {
        self.times.push(at as f32);
        let before = match self.average {
            seen if seen > 0.0 => seen,
            _ => ms,
        };
        self.average_before = before;
        self.average = before + (ms - before) * 0.05;
        let jumped = ms >= before * self.flag_x && ms - before >= self.flag_min_ms;
        ms >= self.budget_ms || jumped
    }
}
