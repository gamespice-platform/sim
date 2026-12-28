//! `GSSimStallWatch`: one log line for every frame longer than a limit, saying where the time went, with no profiler
//! running. It listens to the engine's frame signals itself, so nothing is called from GDScript per frame, and a
//! frame under the limit costs a few counter reads and no allocation.

use godot::classes::performance::Monitor;
use godot::classes::rendering_server::RenderingInfo;
use godot::classes::{Performance, RenderingServer, SceneTree, Time};
use godot::prelude::*;

/// What a long frame is compared on: pipeline compiles, resources, objects, nodes, static memory.
const NAMES: [&str; 5] = ["pipelines", "resources", "objects", "nodes", "memory_kb"];

fn counters() -> [i64; 5] {
    let rs = RenderingServer::singleton();
    let perf = Performance::singleton();
    let compiles = [
        RenderingInfo::PIPELINE_COMPILATIONS_MESH,
        RenderingInfo::PIPELINE_COMPILATIONS_SURFACE,
        RenderingInfo::PIPELINE_COMPILATIONS_DRAW,
        RenderingInfo::PIPELINE_COMPILATIONS_SPECIALIZATION,
    ];
    let monitor = |m: Monitor| perf.get_monitor(m) as i64;
    [
        compiles
            .into_iter()
            .map(|info| rs.get_rendering_info(info) as i64)
            .sum(),
        monitor(Monitor::OBJECT_RESOURCE_COUNT),
        monitor(Monitor::OBJECT_COUNT),
        monitor(Monitor::OBJECT_NODE_COUNT),
        monitor(Monitor::MEMORY_STATIC) / 1024,
    ]
}

fn usec() -> u64 {
    Time::singleton().get_ticks_usec()
}

#[derive(GodotClass)]
#[class(init, base=RefCounted)]
pub struct GSSimStallWatch {
    limit_usec: u64,
    frame_at: u64,
    physics_at: u64,
    draw_at: u64,
    drawn_at: u64,
    before: [i64; 5],
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimStallWatch {
    /// Watches [param tree]'s frames from now; a frame of [param limit_ms] or more is logged. Keep a reference.
    #[func]
    fn start(&mut self, mut tree: Gd<SceneTree>, limit_ms: i64) {
        crate::calls::hit("GSSimStallWatch.start");
        self.limit_usec = limit_ms.max(1) as u64 * 1000;
        let this = self.to_gd();
        let on = |name: &str| Callable::from_object_method(&this, name);
        tree.connect("process_frame", &on("on_frame"));
        tree.connect("physics_frame", &on("on_physics"));
        let mut rs = RenderingServer::singleton();
        rs.connect("frame_pre_draw", &on("on_draw"));
        rs.connect("frame_post_draw", &on("on_drawn"));
    }

    #[func]
    fn on_physics(&mut self) {
        crate::calls::hit("GSSimStallWatch.on_physics");
        if self.physics_at == 0 {
            self.physics_at = usec();
        }
    }

    #[func]
    fn on_draw(&mut self) {
        crate::calls::hit("GSSimStallWatch.on_draw");
        self.draw_at = usec();
    }

    #[func]
    fn on_drawn(&mut self) {
        crate::calls::hit("GSSimStallWatch.on_drawn");
        self.drawn_at = usec();
    }

    #[func]
    fn on_frame(&mut self) {
        crate::calls::hit("GSSimStallWatch.on_frame");
        let now = usec();
        let after = counters();
        if self.frame_at != 0 && now - self.frame_at >= self.limit_usec {
            self.report(now, after);
        }
        self.frame_at = now;
        self.physics_at = 0;
        self.draw_at = 0;
        self.drawn_at = 0;
        self.before = after;
    }

    fn report(&self, now: u64, after: [i64; 5]) {
        let ms = |from: u64, to: u64| to.saturating_sub(from) / 1000;
        // Signal order in a frame: scripts, pre draw, post draw, then the next iteration's physics steps.
        let physics = self.physics_at;
        let end = if physics != 0 { physics } else { now };
        let (scripts, draw, rest) = if self.draw_at != 0 {
            let drawn = if self.drawn_at != 0 {
                self.drawn_at
            } else {
                end
            };
            (
                ms(self.frame_at, self.draw_at),
                ms(self.draw_at, drawn),
                ms(drawn, end),
            )
        } else {
            (ms(self.frame_at, end), 0, 0)
        };
        let mut line = format!(
            "STALL frame {} ms: scripts {scripts}, draw {draw}, between {rest}, physics {}",
            ms(self.frame_at, now),
            if physics != 0 { ms(physics, now) } else { 0 }
        );
        for (at, name) in NAMES.iter().enumerate() {
            let change = after[at] - self.before[at];
            if change != 0 {
                line.push_str(&format!(", {name} {change:+}"));
            }
        }
        godot_print!("{line}");
    }
}
