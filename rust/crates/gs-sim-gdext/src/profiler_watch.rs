//! `GSSimFrameWatch`: what gs-profiler does with each frame its hitch log measured. The numbers stay the script's own
//! fields; its only method that runs is the warning a frame over the budget is due.

use godot::builtin::AnyDictionary;
use godot::classes::{RenderingDevice, RenderingServer, ResourceLoader, Time};
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::port_gs_profiler::keep;
use crate::port_gs_profiler::spikes::GSSimSpikeTally;

type Obj = Gd<Object>;
/// `GSProfiler.CAUSE_SHARE`.
const CAUSE_SHARE: f64 = 0.25;
const COSTS: &str = "res://addons/gs_core/profile/gs_frame_cost.gd";

fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}
fn int(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to_relaxed::<i64>().unwrap_or_default()
}
fn table(of: &Obj, name: &str) -> VarDictionary {
    of.get(name).try_to::<VarDictionary>().unwrap_or_default()
}
fn stamps(of: Option<Variant>) -> PackedInt64Array {
    of.and_then(|v| v.try_to::<PackedInt64Array>().ok())
        .unwrap_or_default()
}
fn now() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}
/// Adds `more` to the number under `key`.
fn sum(rows: &mut VarDictionary, key: &Variant, more: f64) {
    let had = rows.get(key).map_or(0.0, |v| float(&v));
    rows.set(key, had + more);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFrameWatch {
    costs: Option<Gd<Resource>>,
}

#[godot_api]
impl GSSimFrameWatch {
    /// One measured frame [param rec] of [param profiler] (a `GSProfiler`): the averages, the sampler, a frame over
    /// the budget, the recording and its end. No borrow is held across a script call.
    #[func(gd_self)]
    fn frame(this: Gd<Self>, rec: VarDictionary, mut profiler: Obj) {
        crate::calls::hit("GSSimFrameWatch.frame");
        let from = now();
        let recording = flag(&profiler, "_recording");
        if let Some(mut averages) = obj(&profiler, "_averages").and_then(|v| {
            v.try_cast::<crate::profiler_frames::GSSimFrameAverages>()
                .ok()
        }) {
            averages.bind_mut().step(rec.clone(), recording);
        }
        let Some(config) = obj(&profiler, "config") else {
            return;
        };
        if recording {
            profiler.emit_signal("frame_recorded", &[rec.to_variant()]);
            Self::sample(&mut profiler, num(&config, "sample_hz"));
        }
        let ms = rec.get("ms").map_or(0.0, |v| float(&v));
        if ms >= num(&config, "budget_ms") {
            let tally = obj(&profiler, "_spikes");
            if let Some(tally) = tally.and_then(|v| v.try_cast::<GSSimSpikeTally>().ok()) {
                GSSimSpikeTally::note(tally, &mut profiler, &config, &rec, CAUSE_SHARE);
            }
        }
        // Asked again: a listener above may have stopped the recording.
        if !flag(&profiler, "_recording") {
            return;
        }
        if let Some(session) = obj(&profiler, "_session") {
            let ticks = match obj(&profiler, "_ticks").and_then(|t| obj(&t, "_stamps")) {
                Some(list) => list
                    .try_cast::<crate::tick_stamps::GSSimTickStamps>()
                    .ok()
                    .map_or_else(PackedInt64Array::new, |mut list| list.bind_mut().take()),
                None => PackedInt64Array::new(),
            };
            Self::record(session.clone(), &rec, ticks);
            if let Some(mut log) = obj(&session, "_log") {
                let spent = if let Ok(mut native) = log
                    .clone()
                    .try_cast::<crate::profiler_frames::GSSimFrameLog>()
                {
                    native.bind_mut().charge(from).to_variant()
                } else {
                    log.call("charge", vslice![from])
                };
                // The new frame pays for reading the last one: named, so a span around `process_frame` does not pass
                // it off as the game.
                Self::span(this, from, spent);
            }
        }
        if let Some(gpu) = obj(&profiler, "_gpu") {
            Self::read_gpu(gpu);
        }
        let ran = (now() - int(&profiler, "_rec_started_usec")) as f64 / 1.0e6;
        if !flag(&profiler, "_unlimited")
            && !flag(&profiler, "_stop_pending")
            && ran >= num(&profiler, "_rec_seconds")
        {
            // Deferred: stopping disconnects the hitch log that is emitting this.
            profiler.set("_stop_pending", &true.to_variant());
            profiler.call_deferred("_finish_recording", &[]);
        }
    }

    /// Adds one frame to [param tree] (a `GSProfilerTree`): [param rec] is a hitch log record, [param ticks] its physics
    /// ticks as pairs of tick start and scripts end. Gives the frame flat as id, inclusive, exclusive, calls.
    #[func]
    fn add_tree(&self, tree: Obj, rec: VarDictionary, ticks: PackedInt64Array) -> PackedInt64Array {
        crate::calls::hit("GSSimFrameWatch.add_tree");
        Self::grow(tree, &rec, ticks)
    }

    /// Adds one frame to [param session] (a `GSProfilerSession`) as [method frame] does while recording: its log, its
    /// tree and the frames it keeps. For a caller with its own records, such as a suite.
    #[func]
    fn add_frame(&self, session: Obj, rec: VarDictionary, ticks: PackedInt64Array) {
        crate::calls::hit("GSSimFrameWatch.add_frame");
        Self::record(session, &rec, ticks);
    }

    /// This frame's measured times of [param gpu] (a `GSProfilerGpuTime`): its viewports and the renderer's passes.
    #[func]
    fn sample_gpu(&self, gpu: Obj) {
        crate::calls::hit("GSSimFrameWatch.sample_gpu");
        Self::read_gpu(gpu);
    }
}

impl GSSimFrameWatch {
    /// Asks the game's sampler for a row when one is due.
    fn sample(profiler: &mut Obj, hz: f64) {
        let at = now();
        if hz <= 0.0 || at < int(profiler, "_next_sample_usec") {
            return;
        }
        let asks = profiler.get("sampler").try_to::<Callable>();
        let Some(asks) = asks.ok().filter(Callable::is_valid) else {
            return;
        };
        let next = at + (1.0e6 / hz) as i64;
        profiler.set("_next_sample_usec", &next.to_variant());
        let row = asks.call(&[]);
        if let Ok(mut fields) = row.try_to::<VarDictionary>() {
            let ran = (now() - int(profiler, "_rec_started_usec")) as f64 / 1.0e6;
            fields.set("t", (ran * 1000.0).round() / 1000.0);
            profiler.get("_rec_samples").call("append", &[row]);
        }
    }

    /// Adds the frame to a `GSProfilerSession`: its log, its tree, and the frames it keeps when the log asks.
    fn record(session: Obj, rec: &VarDictionary, ticks: PackedInt64Array) {
        let log = obj(&session, "_log");
        let log = log.and_then(|v| {
            v.try_cast::<crate::profiler_frames::GSSimFrameLog>()
                .ok()
        });
        let Some(mut log) = log else {
            return;
        };
        let ran = (ticks.len() / 2) as i64;
        let flags = log.bind_mut().add(rec.clone(), ran);
        let flat = match obj(&session, "tree") {
            Some(tree) => Self::grow(tree, rec, ticks),
            None => PackedInt64Array::new(),
        };
        if flags & 1 != 0 {
            keep::timeline(&session, &log, rec, &flat);
        }
        if flags & 2 != 0 {
            keep::worst(&session, &mut log, rec, ran, &flat);
        }
    }

    fn grow(mut tree: Obj, rec: &VarDictionary, ticks: PackedInt64Array) -> PackedInt64Array {
        let usec = stamps(rec.get("usec"));
        let usable =
            matches!(usec.as_slice(), [start, _, _, _, end, ..] if *start > 0 && end > start);
        let native = obj(&tree, "_native")
            .and_then(|n| n.try_cast::<crate::frame_tree::GSSimFrameTree>().ok());
        let (true, Some(mut native)) = (usable, native) else {
            return PackedInt64Array::new();
        };
        let told = rec
            .get("events")
            .and_then(|v| v.try_to::<AnyDictionary>().ok());
        if let Some(names) = told.as_ref().and_then(|of| of.get("names")) {
            tree.set("_span_names", &names);
        }
        let events = stamps(told.and_then(|of| of.get("events")));
        let known = tree.get("paths").try_to::<PackedStringArray>();
        let known = known.map_or(0, |paths| paths.len() as i64);
        let (flat, links) = native.bind_mut().grown(&usec, &events, &ticks, known);
        if flat.is_empty() {
            return flat;
        }
        let frames = int(&tree, "frames") + 1;
        tree.set("frames", &frames.to_variant());
        tree.set("_stale", &true.to_variant());
        keep::name_nodes(&mut tree, links);
        flat
    }

    fn span(this: Gd<Self>, from: i64, spent: Variant) {
        let kept = this.bind().costs.clone();
        let costs = kept.or_else(|| {
            let found = ResourceLoader::singleton().load(COSTS);
            this.clone().bind_mut().costs = found.clone();
            found
        });
        if let Some(mut costs) = costs.filter(|c| c.get("trace").booleanize()) {
            let name = StringName::from("profiler.on_frame");
            costs.call("span", &[name.to_variant(), from.to_variant(), spent]);
        }
    }

    fn read_gpu(mut gpu: Obj) {
        let frames = int(&gpu, "_frames") + 1;
        gpu.set("_frames", &frames.to_variant());
        let server = RenderingServer::singleton();
        let (mut cpu_ms, mut gpu_ms) = (table(&gpu, "_vp_cpu"), table(&gpu, "_vp_gpu"));
        let mut gone = false;
        let views = gpu.get("viewports").try_to::<AnyArray>();
        for view in views.iter().flat_map(|list| list.iter_shared()) {
            let Ok(view) = view.try_to::<VarDictionary>() else {
                continue;
            };
            let node = view.get("node").and_then(|v| v.try_to::<i64>().ok());
            // Zero is the root.
            if let Some(id) = node.and_then(InstanceId::try_from_i64)
                && !id.lookup_validity()
            {
                gone = true;
                continue;
            }
            let rid = view.get("rid").and_then(|v| v.try_to::<Rid>().ok());
            let Some(rid) = rid.filter(Rid::is_valid) else {
                continue;
            };
            let name = view.get("name").unwrap_or_default();
            sum(
                &mut cpu_ms,
                &name,
                server.viewport_get_measured_render_time_cpu(rid),
            );
            sum(
                &mut gpu_ms,
                &name,
                server.viewport_get_measured_render_time_gpu(rid),
            );
        }
        if gone {
            keep::forget_freed(&gpu);
        }
        let device = obj(&gpu, "_rd").and_then(|d| d.try_cast::<RenderingDevice>().ok());
        if let Some(device) = device {
            Self::read_passes(gpu, &device);
        }
    }

    /// Each pass costs the gap to the stamp before it.
    fn read_passes(mut gpu: Obj, device: &Gd<RenderingDevice>) {
        let count = device.get_captured_timestamps_count();
        if count < 2 {
            return;
        }
        let frames = int(&gpu, "_gpu_frames") + 1;
        gpu.set("_gpu_frames", &frames.to_variant());
        let mut spent = table(&gpu, "_pass_sum");
        let mut most = table(&gpu, "_pass_max");
        let mut times = table(&gpu, "_pass_n");
        let mut before = device.get_captured_timestamp_gpu_time(0) as i64;
        for i in 1..count {
            let at = device.get_captured_timestamp_gpu_time(i) as i64;
            let ms = (at - before) as f64 / 1.0e6;
            before = at;
            let name = device.get_captured_timestamp_name(i).to_variant();
            sum(&mut spent, &name, ms);
            let had = most.get(&name).map_or(0.0, |v| float(&v));
            most.set(&name, had.max(ms));
            let had = times.get(&name).and_then(|v| v.try_to::<i64>().ok());
            times.set(&name, had.unwrap_or_default() + 1);
        }
    }
}
