//! `GSSimTimer`: a precise sleep for a loop that paces itself, where `OS.delay_usec` is rounded up to the OS timer tick
//! (Windows' 15.6 ms). Windows' high-resolution waitable timer, a futex wait elsewhere; and the Windows timer resolution
//! held while the object lives; and a server child's Windows process settings at boot (`apply_process_qos`). No script
//! original: the caller's fallback is `OS.delay_usec` and a spin, and no process settings.

use godot::prelude::*;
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
