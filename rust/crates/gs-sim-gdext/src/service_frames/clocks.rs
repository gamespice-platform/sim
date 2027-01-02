//! Service frame clocks and the economy's tick-based buy window.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Stock, add, flag, num, obj, whole};
use godot::classes::Time;
use godot::prelude::*;

fn autosave(node: &mut Obj, delta: f64) {
    let Some(config) = obj(node, "slots").and_then(|slots| obj(&slots, "config")) else {
        return;
    };
    if add(node, "_since", delta) >= num(&config, "autosave_seconds") {
        node.set("_since", &0.0.to_variant());
        if flag(node, "_dirty") {
            node.call("flush", &[]);
        }
    }
}

fn save_cloud(node: &mut Obj, delta: f64) {
    if add(node, "_wait", -delta) <= 0.0 && !flag(node, "_busy") {
        node.call("_send_due", &[]);
    }
}

fn telemetry(node: &mut Obj, delta: f64) {
    static TELEMETRY: Stock = Stock::new("gs_telemetry.gd", &["next_flush_seconds", "flush"]);
    let Some(config) = obj(node, "config").filter(|c| flag(c, "enabled")) else {
        return;
    };
    let elapsed = add(node, "_since_flush", delta);
    let interval = if TELEMETRY.own(node) & 1 != 0 {
        node.call("next_flush_seconds", &[]).to::<f64>()
    } else {
        let base = num(&config, "flush_seconds");
        let cap = num(&config, "max_backoff_seconds");
        let failures = whole(node, "_failures");
        if failures == 0 || cap <= 0.0 {
            base
        } else {
            (base * 2f64.powi(failures.min(20) as i32)).min(base.max(cap))
        }
    };
    if elapsed < interval {
        return;
    }
    node.set("_since_flush", &0.0.to_variant());
    let Some(mut queue) = obj(node, "queue") else {
        return;
    };
    static BUFFER: Stock = Stock::new(
        "gs_bounded_buffer.gd",
        &["size", "take", "_compact", "_release"],
    );
    if TELEMETRY.own(node) & 2 != 0 || !BUFFER.extends(&queue) || BUFFER.own(&queue) != 0 {
        node.call("flush", &[]);
        return;
    }
    let batch = crate::bounded_buffer::take(&mut queue, whole(&config, "batch_size"));
    if batch.is_empty() {
        return;
    }
    node.emit_signal("batch_ready", vslice![batch]);
}

fn steps(config: &mut Obj) -> Vec<i64> {
    static CONFIG: Stock = Stock::new("gs_cloud_auto_update_config.gd", &["steps"]);
    if CONFIG.own(config) != 0 {
        return config
            .call("steps", &[])
            .to::<PackedInt32Array>()
            .as_slice()
            .iter()
            .map(|&n| n as i64)
            .collect();
    }
    let mut out: Vec<i64> = config
        .get("warn_steps")
        .to::<PackedStringArray>()
        .as_slice()
        .iter()
        .filter_map(|s| s.to_string().trim().parse().ok())
        .filter(|&n| n > 0)
        .collect();
    out.sort_unstable_by(|a, b| b.cmp(a));
    out.dedup();
    out
}

static UPDATE: Stock = Stock::new(
    "gs_cloud_auto_update.gd",
    &["step", "now", "_players", "_start_countdown", "_reset"],
);

/// One pass of the auto-update state machine, without asking an overridden `step`.
fn update(node: &mut Obj) {
    const IDLE: i64 = 0;
    const WAITING: i64 = 1;
    const COUNTDOWN: i64 = 2;
    let hooks = UPDATE.own(node);
    let state = whole(node, "state");
    if state > COUNTDOWN {
        return;
    }
    let Some(mut config) = obj(node, "config") else {
        return;
    };
    let t = if hooks & 2 != 0 {
        node.call("now", &[]).to::<f64>()
    } else {
        let clock = node.get("now_fn").to::<Callable>();
        if clock.is_valid() {
            crate::game_frame::float(&clock.call(&[]))
        } else {
            Time::singleton().get_ticks_msec() as f64 / 1000.0
        }
    };
    if !flag(&config, "enabled") {
        if state != IDLE {
            if hooks & 16 != 0 {
                node.call("_reset", &[]);
            } else {
                node.set("state", &IDLE.to_variant());
                node.set("updates", &VarArray::new().to_variant());
                node.set("_sent_steps", &VarDictionary::new().to_variant());
                node.set("_told_waiting", &false.to_variant());
            }
        }
        node.set("_next_check", &(-1.0).to_variant());
        return;
    }
    let interval = num(&config, "check_interval");
    if num(node, "_next_check") < 0.0 {
        node.set("_next_check", &(t + interval).to_variant());
    }
    if state == IDLE {
        if !flag(node, "_checking") && t >= num(node, "_next_check") {
            node.set("_next_check", &(t + interval).to_variant());
            node.call("check_now", &[]);
        }
        return;
    }
    let count = if hooks & 4 != 0 {
        node.call("_players", &[]).to::<i64>()
    } else {
        let players = node.get("players_fn").to::<Callable>();
        if players.is_valid() {
            crate::net_glue::int(&players.call(&[]))
        } else {
            0
        }
    };
    if count <= 0 {
        node.call("request_restart", vslice!["the server is empty"]);
        return;
    }
    let mut sent = node.get("_sent_steps").to::<VarDictionary>();
    if state == WAITING {
        let max = num(&config, "max_wait");
        if flag(&config, "when_empty") && (max <= 0.0 || t - num(node, "_found_at") < max) {
            node.set("_told_waiting", &true.to_variant());
            return;
        }
        if hooks & 8 != 0 {
            node.call("_start_countdown", vslice![t]);
            return;
        }
        let seconds = whole(&config, "warn_seconds");
        if seconds <= 0 {
            node.call(
                "request_restart",
                vslice!["an update with players present and no warning configured"],
            );
            return;
        }
        node.set("state", &COUNTDOWN.to_variant());
        node.set("_countdown_end", &(t + seconds as f64).to_variant());
        for s in steps(&mut config) {
            if s >= seconds {
                sent.set(s, true);
            }
        }
        node.call("_warn", vslice![seconds]);
        return;
    }
    let left = num(node, "_countdown_end") - t;
    if left <= 0.0 {
        node.call("request_restart", vslice!["the warning countdown ended"]);
        return;
    }
    let mut due = 0;
    for step in steps(&mut config) {
        if step as f64 >= left && !sent.contains_key(step) {
            sent.set(step, true);
            due = step;
        }
    }
    if due > 0 {
        node.call("_warn", vslice![due]);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimEconomyManagerNode {
    base: Base<Node>,
}
#[godot_api]
impl GSSimEconomyManagerNode {
    #[func(gd_self)]
    fn advance(this: Gd<Self>, tick: i64) {
        let mut node = this.upcast::<Object>();
        node.set("_tick", &tick.to_variant());
        if !flag(&node, "authoritative") || !flag(&node, "_buy_open") {
            return;
        }
        let start = whole(&node, "_round_start");
        let duration = obj(&node, "rules").map_or(0, |r| whole(&r, "buy_time_ticks"));
        if start < 0 || duration <= 0 || tick - start < duration {
            return;
        }
        static ECONOMY: Stock = Stock::new("gs_economy_manager.gd", &["_set_buy_open"]);
        if ECONOMY.own(&node) != 0 {
            node.call("_set_buy_open", vslice![false]);
        } else {
            node.set("_buy_open", &false.to_variant());
            node.emit_signal("buy_window", vslice![false]);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimSaveAutosaveNode {
    base: Base<Node>,
}
#[godot_api]
impl GSSimSaveAutosaveNode {
    /// One frame's work with the caller's own delta (a suite that steps the clock).
    #[func(gd_self)]
    fn step_frame(this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimSaveAutosaveNode.step_frame");
        autosave(&mut this.upcast::<Object>(), delta);
    }
}
#[godot_api]
impl INode for GSSimSaveAutosaveNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        autosave(&mut node, delta);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimSaveCloudNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimSaveCloudNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        save_cloud(&mut node, delta);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTelemetryNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimTelemetryNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        telemetry(&mut node, delta);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimCloudAutoUpdateNode {
    /// Seconds until a found update looks at the clock and the head count again.
    wait: f64,
    base: Base<Node>,
}
#[godot_api]
impl GSSimCloudAutoUpdateNode {
    /// One pass of the state machine, now.
    #[func(gd_self)]
    fn step(this: Gd<Self>) {
        update(&mut this.upcast::<Object>());
    }
}
#[godot_api]
impl INode for GSSimCloudAutoUpdateNode {
    fn process(&mut self, delta: f64) {
        /// `players_fn` is the host's script: a waiting update must not ask it every frame.
        const LOOK_EVERY: f64 = 0.25;
        let mut node = self.to_gd().upcast::<Object>();
        if UPDATE.own(&node) & 1 != 0 {
            let _free = self.base_mut();
            node.call("step", &[]);
            return;
        }
        if whole(&node, "state") == 0 {
            self.wait = 0.0;
        } else {
            self.wait -= delta;
            if self.wait > 0.0 {
                return;
            }
            self.wait = LOOK_EVERY;
        }
        let _free = self.base_mut();
        update(&mut node);
    }
}
