//! Wall time between iteration boundaries, including headless frames.
use godot::{
    classes::{RenderingServer, SceneTree, Time},
    prelude::*,
};
use std::collections::VecDeque;

#[derive(Default)]
struct Frame {
    start: i64,
    wall: i64,
    physics: i64,
    script: i64,
    render: i64,
    steps: i64,
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimMenuFrameClock {
    #[var]
    #[init(val=Callable::invalid())]
    on_frame: Callable,
    tree: Option<Gd<SceneTree>>,
    current: Frame,
    phys_start: i64,
    script_start: i64,
    pre_draw: i64,
    in_iter: bool,
    history: VecDeque<Frame>,
    total: i64,
    hitches: VecDeque<i64>,
    worst_hitch: f64,
}

fn time() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

impl GSSimMenuFrameClock {
    fn begin(&mut self, now: i64) {
        if self.current.start != 0 {
            if self.script_start != 0 && self.pre_draw == 0 {
                self.current.script = now - self.script_start;
            }
            let mut frame = std::mem::take(&mut self.current);
            frame.wall = now - frame.start;
            if frame.wall >= 50000 {
                self.hitches.push_back(frame.start);
                self.worst_hitch = self.worst_hitch.max(frame.wall as f64 / 1000.);
            }
            let args = vslice![
                frame.wall,
                frame.physics,
                frame.script,
                frame.render,
                frame.steps
            ];
            frame.steps = frame.steps.min(255);
            if self.history.len() >= 960 {
                self.history.pop_front();
            }
            self.history.push_back(frame);
            self.total += 1;
            if self.on_frame.is_valid() {
                self.on_frame.call(args);
            }
        }
        self.current.start = now;
        self.in_iter = true;
        self.phys_start = 0;
        self.script_start = 0;
        self.pre_draw = 0;
    }

    fn signals(this: &Gd<Self>, tree: &Gd<SceneTree>, connect: bool) {
        let server = RenderingServer::singleton();
        for (mut emitter, name, method) in [
            (tree.clone().upcast::<Object>(), "physics_frame", "physics"),
            (
                tree.clone().upcast::<Object>(),
                "process_frame",
                "script_frame",
            ),
            (
                server.clone().upcast::<Object>(),
                "frame_pre_draw",
                "pre_draw",
            ),
            (server.upcast::<Object>(), "frame_post_draw", "post_draw"),
        ] {
            let cb = this.callable(method);
            if connect {
                emitter.connect(name, &cb);
            } else if emitter.is_instance_valid() && emitter.is_connected(name, &cb) {
                emitter.disconnect(name, &cb);
            }
        }
    }
}

#[godot_api]
impl GSSimMenuFrameClock {
    #[func(gd_self)]
    fn start(mut this: Gd<Self>, tree: Option<Gd<SceneTree>>) {
        let Some(tree) = tree else {
            return;
        };
        if this.bind().tree.is_some() {
            return;
        }
        {
            let mut clock = this.bind_mut();
            clock.tree = Some(tree.clone());
            clock.current = Frame::default();
            clock.in_iter = false;
        }
        Self::signals(&this, &tree, true);
    }
    #[func(gd_self)]
    fn stop(mut this: Gd<Self>) {
        let tree = this.bind_mut().tree.take();
        if let Some(tree) = tree {
            Self::signals(&this, &tree, false);
        }
    }
    #[func]
    fn is_running(&self) -> bool {
        self.tree.is_some()
    }
    #[func]
    fn total_frames(&self) -> i64 {
        self.total
    }
    #[func]
    fn reset(&mut self) {
        self.history.clear();
        self.hitches.clear();
        self.worst_hitch = 0.;
        self.in_iter = false;
        self.current = Frame::default();
    }
    #[func]
    fn physics(&mut self) {
        let now = time();
        if !self.in_iter || self.script_start != 0 {
            self.begin(now);
        }
        if self.phys_start == 0 {
            self.phys_start = now;
        }
        self.current.steps += 1;
    }
    #[func]
    fn script_frame(&mut self) {
        let now = time();
        if !self.in_iter || self.script_start != 0 {
            self.begin(now);
        }
        if self.phys_start != 0 {
            self.current.physics = now - self.phys_start;
        }
        self.script_start = now;
    }
    #[func]
    fn pre_draw(&mut self) {
        let now = time();
        if self.script_start != 0 {
            self.current.script = now - self.script_start;
        }
        self.pre_draw = now;
    }
    #[func]
    fn post_draw(&mut self) {
        if self.pre_draw != 0 {
            self.current.render = time() - self.pre_draw;
        }
        self.in_iter = false;
    }

    #[func]
    pub(super) fn summary(&mut self, #[opt(default = 1.0)] seconds: f64) -> VarDictionary {
        let now = time();
        let since = now - (seconds * 1e6) as i64;
        let mut times = Vec::new();
        let (mut wall, mut physics, mut script, mut render, mut steps) = (0, 0, 0, 0, 0);
        for frame in self.history.iter().rev().take_while(|f| f.start >= since) {
            wall += frame.wall;
            physics += frame.physics;
            script += frame.script;
            render += frame.render;
            steps += frame.steps;
            times.push(frame.wall);
        }
        while self.hitches.front().is_some_and(|t| *t < now - 60_000_000) {
            self.hitches.pop_front();
        }
        times.sort_unstable();
        let n = times.len();
        let divisor = n.max(1) as f64 * 1000.;
        let ms = |i: usize| times.get(i).copied().unwrap_or_default() as f64 / 1000.;
        let fps = if wall == 0 {
            0.
        } else {
            n as f64 * 1e6 / wall as f64
        };
        vdict! {"frames" => n as i64,"fps" => fps,"mean_ms" => wall as f64/divisor,"worst_ms" => ms(n.saturating_sub(1)),
        "p50_ms" => ms(n/2),"p95_ms" => ms(((n as f64)*0.95) as usize),
        "physics_ms" => physics as f64/divisor,"script_ms" => script as f64/divisor,
        "render_ms" => render as f64/divisor,"wait_ms" => (wall-physics-script-render).max(0) as f64/divisor,
        "steps" => steps as f64/n.max(1) as f64,"hitches" => self.hitches.len() as i64,"worst_hitch_ms" => self.worst_hitch}
    }

    #[func]
    fn describe(&mut self) -> VarDictionary {
        let mut result = self.summary(1.);
        result.set("running", self.tree.is_some());
        result.set("total_frames", self.total);
        result
    }
}
