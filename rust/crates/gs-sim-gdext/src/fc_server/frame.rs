//! `GSSimFcServerFrame`: the solo server process's frame (`game/fc_sim_server.gd`): its frame tallies, the step cap and
//! bot shedding that follow the ticks' cost, the once-a-second rate decision, the stop file, the frame wait and the
//! count of how long its player has been gone. The script keeps what happens once: the boot, the prints and the quit.

use std::cell::{Cell, RefCell};

use godot::builtin::AnyArray;
use godot::classes::{Engine, FileAccess, Time};
use godot::prelude::*;

use super::module::GSSimFcServerModule;
use super::retier::GSSimFcRetier;
use crate::fc_client::client_loop::tick_cost::GSSimFcTickCost;
use crate::fc_tick::{global, int, object, path};
use crate::timer::GSSimPacer;

/// Seconds without its player before a server quits: once one had joined, and when none ever came.
const GONE_SEC: f64 = 5.0;
const NEVER_SEC: f64 = 120.0;
const STOP_POLL_SEC: f64 = 0.1;

/// The launch flags, set once.
#[derive(Default)]
struct Knobs {
    stop: Cell<bool>,
    stop_path: GString,
    load_us: i64,
    slow_fps: i32,
    slow_usec: i64,
    slow_lines: i64,
    bench_usec: i64,
}

#[derive(Default)]
struct Parts {
    budget: Option<Gd<GSSimFcTickCost>>,
    pacer: Option<Gd<GSSimPacer>>,
    retier: Option<Gd<GSSimFcRetier>>,
    paces: bool,
    catch_up: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcServerFrame {
    knobs: RefCell<Knobs>,
    parts: RefCell<Parts>,
    at: Cell<i64>,
    gap_max: Cell<i64>,
    frames: Cell<i64>,
    capped: Cell<i64>,
    step_cap: Cell<i64>,
    ticks: Cell<i64>,
    slow_left: Cell<i64>,
    costs_seen: Cell<usize>,
    retier_sec: Cell<f64>,
    check_sec: Cell<f64>,
    stop_sec: Cell<f64>,
    alone_sec: Cell<f64>,
    joined: Cell<bool>,
    bench_from: Cell<i64>,
    grow_at: Cell<i64>,
}

fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

fn rate() -> i64 {
    i64::from(Engine::singleton().get_physics_ticks_per_second())
}

fn quit(server: &Gd<Object>, why: &str) {
    if let Some(mut watch) = object(server, "FcSimWatch")
        && let Ok(node) = server.clone().try_cast::<Node>()
    {
        watch.call(
            "quit_server",
            &[node.get_tree().to_variant(), why.to_variant()],
        );
    }
}

/// The players on this server that are not in its own process.
fn remote(server: &Gd<Object>) -> i64 {
    let Some(mut host) = object(server, "_server") else {
        return 0;
    };
    let Ok(sessions) = host.call("sessions", &[]).try_to::<AnyArray>() else {
        return 0;
    };
    sessions
        .iter_shared()
        .filter_map(|session| session.try_to::<Gd<Object>>().ok())
        .filter(|session| !session.get("local").booleanize())
        .count() as i64
}

impl GSSimFcServerFrame {
    /// Counts the frame and the ticks it ran, and tells one far over its time.
    fn tally(&self, server: &mut Gd<Object>, now: i64) {
        let at = self.at.replace(now);
        if at > 0 {
            let gap = now - at;
            self.gap_max.set(self.gap_max.get().max(gap));
            let slow = self.knobs.borrow().slow_usec;
            if slow > 0 && gap >= slow * 4 && self.take_slow() {
                server.call(
                    "_report_slow_frame",
                    &[gap.to_variant(), self.ticks.get().to_variant()],
                );
            }
        }
        // Physics runs before the frame: the count is this frame's catch-up.
        self.frames.set(self.frames.get() + 1);
        if self.ticks.get() >= self.step_cap.get() {
            self.capped.set(self.capped.get() + 1);
        }
        self.ticks.set(0);
    }

    fn take_slow(&self) -> bool {
        let left = self.slow_left.get();
        self.slow_left.set((left - 1).max(0));
        left > 0
    }

    /// The step cap fits the tick budget and, while ticks outrun their length, the bots' think periods stretch. Only
    /// bots think less often; no tick is skipped or changed.
    fn adapt(&self, server: &Gd<Object>, module: &Gd<Object>, delta: f64) -> Option<()> {
        let ticks = object(module, "_native")?
            .try_cast::<GSSimFcServerModule>()
            .ok()?;
        let (fresh, seen) = ticks.bind().fresh_costs(self.costs_seen.get());
        self.costs_seen.set(seen);
        let parts = self.parts.borrow();
        let sum = parts.retier.as_ref()?.bind().note_costs(&fresh);
        let mean = if fresh.is_empty() {
            0.0
        } else {
            sum as f64 / fresh.len() as f64 * 0.000_001
        };
        let mut budget = parts.budget.clone()?;
        drop(parts);
        let mut engine = Engine::singleton();
        let period = 1.0 / (rate() as f64).max(1.0);
        let cap = i64::from(engine.get_max_physics_steps_per_frame());
        let (_, began) = budget.bind_mut().drew(delta, period, cap);
        let mut script = object(server, "_budget")?;
        if began {
            script.call("_say_behind", &[period.to_variant(), cap.to_variant()]);
        }
        let limit = int(&script.get("server_limit"));
        let budget_ms = int(&script.get("server_budget_ms"));
        let steps = budget.bind_mut().server_steps(mean, limit, budget_ms);
        engine.set_max_physics_steps_per_frame(steps as i32);
        let scale = if script.get("server_shed").booleanize() {
            budget.bind().load(period)
        } else {
            1.0
        };
        path(server, &["FcBots", "tiers"])?.set("load_scale", &scale.to_variant());
        Some(())
    }

    /// Once a second: the player count and the measured cost say whether the rate should change.
    fn retier(&self, server: &Gd<Object>, module: &Gd<Object>, delta: f64) -> Option<()> {
        let sec = self.retier_sec.get() + delta;
        self.retier_sec.set(sec);
        if sec < 1.0 {
            return None;
        }
        let game = object(server, "_game")?;
        self.retier_sec.set(0.0);
        let mut script = object(server, "_retier")?;
        let (native, budget) = {
            let parts = self.parts.borrow();
            (parts.retier.clone()?, parts.budget.clone()?)
        };
        let native = native.bind();
        native.note_map(object(&game, "map").map_or(0, |map| map.instance_id().to_i64()));
        let config = object(&game, "config")?;
        let now = int(&game.get("tick_rate"));
        let players = int(&game.get("_players").call("size", &[])) + i64::from(remote(server) == 0);
        let quantile = script.get("quantile").try_to::<f64>().unwrap_or(0.5);
        let over = budget.bind().cost() > 1.0 / (rate() as f64).max(1.0);
        let asked = PackedFloat64Array::from([
            players as f64,
            now as f64,
            int(&config.get("tick_rate")) as f64,
            f64::from(u8::from(over)),
            sec,
            native.cost_sec(now, quantile),
        ]);
        let to = native.step(script.clone(), config.get("solo_tick_tiers"), asked);
        drop(native);
        if to > 0 {
            script.call(
                "apply",
                &[game.to_variant(), module.to_variant(), to.to_variant()],
            );
        }
        Some(())
    }

    /// True once the host asked this server to stop.
    fn stopped(&self, server: &Gd<Object>, delta: f64) -> bool {
        self.stop_sec.set(self.stop_sec.get() + delta);
        let knobs = self.knobs.borrow();
        if self.stop_sec.get() < STOP_POLL_SEC || !knobs.stop.get() {
            return false;
        }
        self.stop_sec.set(0.0);
        if !FileAccess::file_exists(&knobs.stop_path) {
            return false;
        }
        knobs.stop.set(false);
        drop(knobs);
        quit(server, "asked by its host; quitting so the log is closed");
        true
    }

    /// Waits for the next tick. gs-server sets the engine's cap at every tick rate change, so it is set again here.
    fn wait(&self) {
        let slow_fps = self.knobs.borrow().slow_fps;
        let mut engine = Engine::singleton();
        if slow_fps > 0 {
            // One tick a frame, so the lost time is never caught up.
            engine.set_max_fps(slow_fps);
            engine.set_max_physics_steps_per_frame(1);
            return;
        }
        let parts = self.parts.borrow();
        let Some(pacer) = parts.pacer.as_ref().filter(|_| parts.paces) else {
            return;
        };
        engine.set_max_fps(0);
        let waited = pacer.clone().bind_mut().pace(rate(), parts.catch_up);
        // The span names the wait in a profile, so it does not read as frame time nobody owns.
        if let Some(mut costs) = global("GSFrameCost")
            && costs.get("trace").booleanize()
        {
            let name = StringName::from("sim.pace_wait").to_variant();
            costs.call(
                "span",
                &[name, (usec() - waited).to_variant(), waited.to_variant()],
            );
        }
    }

    /// Once a second: a bench's end, or how long this server has had no player. A solo client that crashed cannot tell
    /// its server to stop, and a process cannot ask after its parent.
    fn watch(&self, server: &mut Gd<Object>, now: i64, delta: f64) {
        let sec = self.check_sec.get() + delta;
        self.check_sec.set(sec);
        if sec < 1.0 || object(server, "_server").is_none() {
            return;
        }
        let bench = self.knobs.borrow().bench_usec;
        if bench > 0 && now - self.bench_from.get() >= bench {
            server.call("_end_bench", &[]);
            if let Ok(node) = server.clone().try_cast::<Node>() {
                node.get_tree().quit();
            }
            return;
        }
        self.check_sec.set(0.0);
        if remote(server) > 0 {
            self.alone_sec.set(0.0);
            self.joined.set(true);
            return;
        }
        self.alone_sec.set(self.alone_sec.get() + sec);
        let limit = if self.joined.get() {
            GONE_SEC
        } else {
            NEVER_SEC
        };
        // A bench ends on its own clock, never on being alone.
        if bench <= 0 && self.alone_sec.get() >= limit {
            quit(
                server,
                "alone: its player left or stayed silent past client_timeout; host gone",
            );
        }
    }
}

#[godot_api]
impl GSSimFcServerFrame {
    /// Takes [param server]'s pacer, budget and re-tier, and its launch flags: `stop_path`, `load_us`, `slow_fps`,
    /// `slow_tick_ms`, `slow_lines` (told a window) and `bench_usec`. Until then a frame does nothing.
    #[func]
    fn open(&self, server: Gd<Object>, flags: VarDictionary) {
        crate::calls::hit("GSSimFcServerFrame.open");
        let flag = |name: &str| int(&flags.get(name).unwrap_or_default());
        let stop_path = flags.get("stop_path").unwrap_or_default().stringify();
        self.slow_left.set(flag("slow_lines"));
        self.step_cap.set(i64::from(
            Engine::singleton().get_max_physics_steps_per_frame(),
        ));
        *self.knobs.borrow_mut() = Knobs {
            stop: Cell::new(!stop_path.is_empty()),
            stop_path,
            load_us: flag("load_us"),
            slow_fps: flag("slow_fps") as i32,
            slow_usec: flag("slow_tick_ms") * 1000,
            slow_lines: flag("slow_lines"),
            bench_usec: flag("bench_usec"),
        };
        let native = |name| path(&server, &[name, "_native"]);
        let pacer = object(&server, "_pacer");
        let yes = |name: &str| pacer.as_ref().is_some_and(|p| p.get(name).booleanize());
        *self.parts.borrow_mut() = Parts {
            budget: native("_budget").and_then(|b| b.try_cast().ok()),
            pacer: native("_pacer").and_then(|p| p.try_cast().ok()),
            retier: native("_retier").and_then(|r| r.try_cast().ok()),
            paces: yes("enabled"),
            catch_up: yes("catch_up"),
        };
    }

    /// The server is up: a bench counts from here, and its bots grow [param grow_sec] later (0: never).
    #[func]
    fn started(&self, grow_sec: f64) {
        crate::calls::hit("GSSimFcServerFrame.started");
        let now = usec();
        self.bench_from.set(now);
        if grow_sec > 0.0 {
            self.grow_at.set(now + (grow_sec * 1.0e6) as i64);
        }
    }

    /// The server's whole frame, its wait last.
    #[func]
    fn frame(&self, mut server: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcServerFrame.frame");
        let now = usec();
        self.tally(&mut server, now);
        if let Some(module) = object(&server, "_module") {
            self.adapt(&server, &module, delta);
            self.retier(&server, &module, delta);
        }
        if self.grow_at.get() > 0 && now >= self.grow_at.get() {
            self.grow_at.set(0);
            server.call("_grow", &[]);
        }
        if self.stopped(&server, delta) {
            return;
        }
        self.wait();
        self.watch(&mut server, now, delta);
    }

    /// One physics tick begins; `--sim_load_us` burns its time here.
    #[func]
    fn tick(&self) {
        crate::calls::hit("GSSimFcServerFrame.tick");
        self.ticks.set(self.ticks.get() + 1);
        let parts = self.parts.borrow();
        if let Some(pacer) = &parts.pacer {
            pacer.clone().bind_mut().note_tick();
        }
        if let Some(budget) = &parts.budget {
            budget.clone().bind_mut().ticked();
        }
        let load = self.knobs.borrow().load_us;
        if load > 0 {
            let until = usec() + load;
            while usec() < until {
                std::hint::spin_loop();
            }
        }
    }

    /// The report window so far: the longest frame gap (usec), frames, frames that ran the whole step cap, and that cap.
    #[func]
    fn window(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimFcServerFrame.window");
        PackedInt64Array::from([
            self.gap_max.get(),
            self.frames.get(),
            self.capped.get(),
            self.step_cap.get(),
        ])
    }

    /// Starts the next report window.
    #[func]
    fn reset_window(&self) {
        crate::calls::hit("GSSimFcServerFrame.reset_window");
        self.gap_max.set(0);
        self.frames.set(0);
        self.capped.set(0);
        self.step_cap.set(i64::from(
            Engine::singleton().get_max_physics_steps_per_frame(),
        ));
        self.slow_left.set(self.knobs.borrow().slow_lines);
    }

    /// The ticks this frame has run when a slow tick may still be told in this window (one fewer after), else -1.
    #[func]
    fn slow_tick(&self) -> i64 {
        crate::calls::hit("GSSimFcServerFrame.slow_tick");
        if self.take_slow() {
            self.ticks.get()
        } else {
            -1
        }
    }
}
