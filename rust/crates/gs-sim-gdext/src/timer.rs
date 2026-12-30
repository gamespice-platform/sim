//! `GSSimTimer`: a precise sleep for a loop that paces itself, where `OS.delay_usec` is rounded up to the OS timer tick
//! (Windows' 15.6 ms). Windows' high-resolution waitable timer, a futex wait elsewhere; and the Windows timer resolution
//! held while the object lives; and a server child's Windows process settings at boot (`apply_process_qos`). No script
//! original: the caller's fallback is `OS.delay_usec` and a spin, and no process settings.

use godot::prelude::*;
use gs_sim_timer::pacer::Pacer;
use gs_sim_timer::{Resolution, Sleeper};

/// One pacing thread's sleeper; drop it (or call [method release_resolution]) to give the timer resolution back.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTimer {
    sleeper: Sleeper,
    resolution: Option<Resolution>,
}

#[godot_api]
impl GSSimTimer {
    /// Blocks for at least [param usec] microseconds, on time whatever the OS timer tick.
    #[func]
    fn sleep_usec(&self, usec: i64) {
        crate::calls::hit("GSSimTimer.sleep_usec");
        self.sleeper.sleep_usec(usec.max(0) as u64);
    }

    /// How [method sleep_usec] waits: "high-res waitable timer", "Sleep (global timer tick)" or "futex wait".
    #[func]
    fn sleep_kind(&self) -> GString {
        crate::calls::hit("GSSimTimer.sleep_kind");
        self.sleeper.kind().name().into()
    }

    /// True when [method sleep_usec] wakes on time without a raised resolution (every system but a Windows older than 10 1803).
    #[func]
    fn is_precise(&self) -> bool {
        crate::calls::hit("GSSimTimer.is_precise");
        self.sleeper.kind() != gs_sim_timer::Kind::Sleep
    }

    /// Raises the Windows timer resolution to [param ms] (timeBeginPeriod, kept even while hidden or throttled) until
    /// [method release_resolution] or this object is freed. False elsewhere, where there is nothing to raise.
    #[func]
    fn request_resolution_ms(&mut self, ms: i64) -> bool {
        crate::calls::hit("GSSimTimer.request_resolution_ms");
        self.resolution = None;
        self.resolution = gs_sim_timer::request_resolution(ms.clamp(1, 1000) as u32);
        self.resolution.is_some()
    }

    #[func]
    fn release_resolution(&mut self) {
        crate::calls::hit("GSSimTimer.release_resolution");
        self.resolution = None;
    }

    /// A self-paced server child's process settings, once at boot, for the caller's cvar [param mode]: 0 or less touches
    /// nothing (the old path); 1 opts out of Windows power throttling (EcoQoS execution speed and ignored timer resolution),
    /// holds a 1 ms timer resolution on this object (as [method request_resolution_ms]) and raises the priority class to
    /// at least normal; 2 or more raises it to at least above normal. A class is never lowered. A no-op on every
    /// system but Windows. Returns what was set: [code]line[/code] (one log line, e.g. "process qos 2: power throttling
    /// off, timer 1 ms, priority normal -> above normal"), [code]mode[/code], [code]windows[/code],
    /// [code]throttling[/code], [code]resolution[/code], [code]priority[/code] (each "done", "refused" or "not asked"),
    /// [code]resolution_ms[/code], [code]priority_before[/code] and [code]priority_after[/code] (class names, "" when unknown).
    #[func]
    fn apply_process_qos(&mut self, mode: i64) -> VarDictionary {
        crate::calls::hit("GSSimTimer.apply_process_qos");
        let (a, guard) = gs_sim_timer::qos::apply(mode);
        if guard.is_some() {
            self.resolution = None;
            self.resolution = guard;
        }
        let class = |p: Option<gs_sim_timer::qos::Priority>| p.map_or("", |p| p.name());
        let mut out = VarDictionary::new();
        out.set("line", &a.line().to_variant());
        out.set("mode", &a.mode.to_variant());
        out.set("windows", &a.windows.to_variant());
        out.set("throttling", &a.throttling.name().to_variant());
        out.set("resolution", &a.resolution.name().to_variant());
        out.set("priority", &a.priority.name().to_variant());
        out.set("resolution_ms", &i64::from(a.resolution_ms).to_variant());
        out.set("priority_before", &class(a.priority_before).to_variant());
        out.set("priority_after", &class(a.priority_after).to_variant());
        out
    }

    /// The resolution held in ms, 0 when none.
    #[func]
    fn resolution_ms(&self) -> i64 {
        crate::calls::hit("GSSimTimer.resolution_ms");
        self.resolution.as_ref().map_or(0, |r| i64::from(r.ms()))
    }
}

/// Paces a sim host's frames to its tick rate and measures why a tick came late. Holds a 1 ms OS timer resolution while it
/// lives (Windows; nothing elsewhere).
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimPacer {
    pacer: Pacer,
    resolution: Option<Resolution>,
}

#[godot_api]
impl IRefCounted for GSSimPacer {
    fn init(_base: Base<RefCounted>) -> Self {
        GSSimPacer {
            pacer: Pacer::default(),
            resolution: gs_sim_timer::request_resolution(1),
        }
    }
}

#[godot_api]
impl GSSimPacer {
    /// Call once per physics tick, as it starts.
    #[func]
    pub(crate) fn note_tick(&mut self) {
        crate::calls::hit("GSSimPacer.note_tick");
        self.pacer.note_tick();
    }

    /// Call once per frame, last: blocks until the next tick at [param rate] ticks a second is due and returns how long it
    /// waited (usec). With [param catch_up] a frame that ran late starts the next one at once.
    #[func]
    pub(crate) fn pace(&mut self, rate: i64, catch_up: bool) -> i64 {
        crate::calls::hit("GSSimPacer.pace");
        if rate <= 0 {
            return 0;
        }
        self.pacer.pace(1_000_000 / rate, catch_up)
    }

    /// The window since the last [method reset_window] at [param rate], times in usec: [code][tick gaps, their p50, p95, max,
    /// gaps over 1.5 periods, sleep overshoot max, spin stalls, stall max, spin time, frames, frames over a period, wall
    /// time][/code].
    #[func]
    fn window(&self, rate: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimPacer.window");
        let w = self.pacer.window(1_000_000 / rate.max(1));
        PackedInt64Array::from([
            w.gaps,
            w.gap_p50,
            w.gap_p95,
            w.gap_max,
            w.late,
            w.over_max,
            w.stalls,
            w.stall_max,
            w.spin,
            w.frames,
            w.frames_over,
            w.wall,
        ])
    }

    #[func]
    fn reset_window(&mut self) {
        crate::calls::hit("GSSimPacer.reset_window");
        self.pacer.reset_window();
    }

    /// How the wait sleeps, for a log line: the sleep's kind, and whether the 1 ms resolution is held.
    #[func]
    fn sleep_line(&self) -> GString {
        crate::calls::hit("GSSimPacer.sleep_line");
        let held = if self.resolution.is_some() {
            ", 1 ms resolution held"
        } else {
            ""
        };
        (&format!("{}{held}", self.pacer.sleeper().kind().name())).into()
    }
}
