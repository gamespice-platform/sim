//! Shared loading frame callbacks. The work started by a transition remains
//! in the gate's setup and completion hooks.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{AudioServer, Camera3D, INode, INode3D, Node, Node2D, Node3D, Time};
use godot::prelude::*;
type Obj = Gd<Object>;

pub(super) fn tick() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}

pub(super) fn progress() -> Option<Obj> {
    crate::fc_tick::global("GSLoadProgress")
}

pub(super) fn list(of: &Obj, key: &str) -> AnyArray {
    of.get(key)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

pub(super) fn gate_open(gate: &mut Obj) -> bool {
    static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
    if GATE.extends(gate) && GATE.own(gate) == 0 {
        return whole(gate, "_state") == 2;
    }
    gate.call("is_open", &[]).booleanize()
}

fn expired(gate: &Obj, now: i64, load: Option<&Obj>) -> bool {
    let closed = whole(gate, "_closed_msec");
    let last = closed
        .max(whole(gate, "_advanced_msec"))
        .max(load.map_or(0, |p| whole(p, "_arrived_msec")));
    let timeout = num(gate, "timeout_sec");
    let ceiling = num(gate, "timeout_ceiling_sec");
    now - last > (timeout * 1000.) as i64
        || (ceiling > 0. && now - closed > (timeout.max(ceiling) * 1000.) as i64)
}

fn advance(gate: &mut Obj) {
    let state = whole(gate, "_state");
    if state == 2 {
        return;
    }
    if flag(gate, "_audio_muted") && !AudioServer::singleton().is_bus_mute(0) {
        AudioServer::singleton().set_bus_mute(0, true);
    }
    let now = tick();
    let load = progress();
    let serial = load.as_ref().map_or(-1, |p| whole(p, "_serial"));
    if serial != whole(gate, "_progress_serial")
        && gate.get("_progress_text").stringify().is_empty()
        && now - whole(gate, "_progress_emit_msec") >= 50
    {
        gate.set("_progress_serial", &serial.to_variant());
        gate.set("_progress_emit_msec", &now.to_variant());
        gate.call("_emit_progress", &[]);
    }
    if state == 1 {
        let hosted = obj(gate, "_host").is_some();
        if (!hosted && obj(gate, "_warmup").is_none())
            || (hosted
                && now - whole(gate, "_host_wait_msec")
                    > (num(gate, "host_wait_sec") * 1000.) as i64)
        {
            if hosted {
                godot_warn!("The host did not finish its warm-up in time, opening.");
            }
            gate.call("_open", &[]);
        }
        return;
    }
    let order = gate.get("_order");
    let pending = gate.get("_requires");
    // Gathered first: erasing a row ends a live walk of the dictionary.
    let waiting: Vec<_> = crate::any_dict::element(&pending).iter_shared().collect();
    for (key, request) in waiting {
        let Some(predicate) = request
            .try_to::<AnyArray>()
            .ok()
            .and_then(|v| v.get(0))
            .and_then(|v| v.try_to::<Callable>().ok())
        else {
            continue;
        };
        if !predicate.is_valid() || predicate.call(&[]).booleanize() {
            pending.call("erase", std::slice::from_ref(&key));
            order.call("erase", &[key]);
            gate.call("_emit_progress", &[]);
        }
    }
    if !list(gate, "_order").is_empty() && expired(gate, now, load.as_ref()) {
        gate.get("_timed_out")
            .call("assign", std::slice::from_ref(&order));
        gate.call("_log_timeout", &[]);
        for key in ["_holds", "_requires", "_order"] {
            gate.get(key).call("clear", &[]);
        }
        gate.call("_emit_progress", &[]);
    }
    if list(gate, "_order").is_empty()
        && whole(gate, "_settled") >= whole(gate, "settle_physics_frames")
        && !flag(gate, "_settling")
        && (flag(gate, "_settle_done")
            || whole(gate, "settle_frames") <= 0
            || !gate.call("_begin_settle", &[]).booleanize())
    {
        gate.call("_begin_warming", &[]);
    }
}

fn position(node: &Obj) -> Variant {
    if let Ok(body) = node.clone().try_cast::<Node3D>() {
        return body.get_global_position().to_variant();
    }
    node.clone()
        .try_cast::<Node2D>()
        .ok()
        .map_or_else(Variant::nil, |body| body.get_global_position().to_variant())
}

fn distance(a: &Variant, b: &Variant) -> f32 {
    if let (Ok(a), Ok(b)) = (a.try_to::<Vector3>(), b.try_to::<Vector3>()) {
        return a.distance_to(b);
    }
    if let (Ok(a), Ok(b)) = (a.try_to::<Vector2>(), b.try_to::<Vector2>()) {
        return a.distance_to(b);
    }
    f32::INFINITY
}

fn rest(gate: &Obj, check: bool) -> bool {
    let mut quiet = check;
    for (_, row) in crate::any_dict::element(&gate.get("_frozen")).iter_shared() {
        let Ok(mut entry) = row.try_to::<VarDictionary>() else {
            continue;
        };
        if entry.get("through_settle").is_some_and(|v| v.booleanize()) {
            continue;
        }
        let Some(mut node) = entry
            .get("ref")
            .and_then(|v| v.try_to::<Obj>().ok())
            .and_then(|mut weak| weak.call("get_ref", &[]).try_to::<Obj>().ok())
        else {
            continue;
        };
        let at = position(&node);
        let prev = entry.get("rest_pos").unwrap_or_default();
        let mut still = 0;
        if distance(&at, &prev) < 0.001 {
            still = entry.get("still").map_or(1, |v| v.to::<i64>() + 1);
        }
        entry.set("still", still);
        entry.set("rest_pos", &at);
        if !quiet || still >= 3 || at.is_nil() {
            continue;
        }
        if !node.has_method("is_on_floor") || !node.call("is_on_floor", &[]).booleanize() {
            quiet = false;
            continue;
        }
        let speed = node.get("velocity");
        let velocity = if speed.is_nil() {
            node.get("linear_velocity")
        } else {
            speed
        };
        let magnitude = distance(&velocity, &Vector3::ZERO.to_variant())
            .min(distance(&velocity, &Vector2::ZERO.to_variant()));
        if magnitude.is_finite() && f64::from(magnitude) > num(gate, "settle_rest_speed") {
            quiet = false;
        }
    }
    quiet
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimLoadGateNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimLoadGateNode {
    fn process(&mut self, _delta: f64) {
        let mut gate = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        advance(&mut gate);
    }
    fn physics_process(&mut self, _delta: f64) {
        let mut gate = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if whole(&gate, "_state") != 0 {
            return;
        }
        if !list(&gate, "_order").is_empty() {
            gate.set("_settled", &0i64.to_variant());
        } else if flag(&gate, "_settling") {
            let frames = whole(&gate, "_settle_ran") + 1;
            gate.set("_settle_ran", &frames.to_variant());
            let quiet = rest(&gate, flag(&gate, "settle_until_rest") && frames >= 2);
            if frames >= whole(&gate, "settle_frames") || quiet {
                gate.set("_settling", &false.to_variant());
                gate.set("_settle_done", &true.to_variant());
            }
        } else {
            let settled = whole(&gate, "_settled") + 1;
            gate.set("_settled", &settled.to_variant());
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimRenderWarmupNode {
    base: Base<Node3D>,
}

fn put(of: &mut Obj, key: &str, value: i64) {
    of.set(key, &value.to_variant());
}

/// Sizes the next budgeted round from the last: its first frame less the cheapest frame seen is what its
/// items cost, priced at the dearer of that mean and the dearest seen lately.
fn resize(warm: &mut Obj) {
    let placed = whole(warm, "_round_placed");
    if placed <= 0 {
        return;
    }
    let budget = num(warm, "budget_msec");
    let base = whole(warm, "_base_usec").max(0);
    // A bare frame past the budget still gives the warm-up half of it.
    let room = (budget * 1000. - base as f64).max(budget * 500.);
    let cost = (whole(warm, "_first_cost_usec") - base) as f64;
    let mean = (cost / placed as f64).max(1.);
    let mut dear = num(warm, "_dear_usec");
    if cost > room {
        dear = dear.max(mean);
    } else {
        dear *= num(warm, "dear_decay");
    }
    warm.set("_dear_usec", &dear.to_variant());
    let mut n = (room / mean.max(dear)) as i64;
    let growth = num(warm, "growth");
    if growth > 0. {
        n = n.min((placed as f64 * growth) as i64);
    }
    // At least one item a round: a round must make progress.
    let mut cap = n.max(1);
    let batch = whole(warm, "batch_size");
    if batch > 0 {
        cap = cap.min(batch);
    }
    put(warm, "_cap", cap);
}
#[godot_api]
impl GSSimRenderWarmupNode {
    #[func]
    fn _resize(&mut self) {
        crate::calls::hit("GSSimRenderWarmupNode._resize");
        let mut warm = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        resize(&mut warm);
    }

    /// One drawn frame of the warm-up (connected to RenderingServer.frame_post_draw while it runs).
    #[func]
    fn _on_drawn(&mut self) {
        crate::calls::hit("GSSimRenderWarmupNode._on_drawn");
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        let mut warm = node.clone().upcast::<Object>();
        warm.set("_start_msec", &tick().to_variant());
        let now = Time::singleton().get_ticks_usec() as i64;
        let mut drawn = whole(&warm, "_drawn");
        if drawn == 0 {
            let first = now - whole(&warm, "_round_usec");
            put(&mut warm, "_first_cost_usec", first);
            if first > whole(&warm, "_longest_usec") {
                let items = whole(&warm, "_round_placed");
                put(&mut warm, "_longest_usec", first);
                put(&mut warm, "_longest_items", items);
            }
            let budget = num(&warm, "budget_msec");
            if budget > 0. && first > (budget * 1000.) as i64 {
                let over = whole(&warm, "_over_rounds") + 1;
                put(&mut warm, "_over_rounds", over);
            }
            let slow = num(&warm, "slow_round_msec");
            if slow > 0. && first >= (slow * 1000.) as i64 {
                warm.call("_log_slow_round", &[first.to_variant()]);
            }
        } else {
            let base = whole(&warm, "_base_usec");
            let frame = now - whole(&warm, "_draw_usec");
            if base < 0 || frame < base {
                put(&mut warm, "_base_usec", frame);
            }
        }
        put(&mut warm, "_draw_usec", now);
        drawn += 1;
        put(&mut warm, "_drawn", drawn);
        let total = whole(&warm, "_frames_total") + 1;
        put(&mut warm, "_frames_total", total);
        if drawn < whole(&warm, "frames") {
            return;
        }
        let items = list(&warm, "_items").len() as i64;
        let pass_done = whole(&warm, "_next") >= items;
        if pass_done && whole(&warm, "_pass") >= list(&warm, "_passes").len() as i64 {
            warm.call("_finish", &[]);
            return;
        }
        put(&mut warm, "_drawn", 0);
        let stage = obj(&warm, "_own_stage").map(|stage| stage.instance_id());
        let lights = list(&warm, "_pass_lights");
        for mut child in node.get_children().iter_shared() {
            if stage == Some(child.instance_id()) || lights.contains(&child.to_variant()) {
                continue;
            }
            child.queue_free();
        }
        if pass_done {
            warm.call("_begin_light_pass", &[]);
        }
        if let Some(mut load) = progress() {
            let done = items * whole(&warm, "_pass") + whole(&warm, "_next");
            let all = items * (1 + list(&warm, "_passes").len() as i64);
            load.call(
                "report",
                &[
                    StringName::from("materials").to_variant(),
                    done.to_variant(),
                    all.to_variant(),
                ],
            );
        }
        if num(&warm, "budget_msec") > 0. {
            resize(&mut warm);
        }
        warm.call("_place_batch", &[]);
    }
}

#[godot_api]
impl INode3D for GSSimRenderWarmupNode {
    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        let mut warm = node.clone().upcast::<Object>();
        let live = flag(&warm, "_started") && !flag(&warm, "_done");
        if live && flag(&warm, "follow_camera") {
            static WARM: Stock = Stock::new("gs_render_warmup.gd", &["_follow"]);
            if WARM.own(&warm) != 0 {
                warm.call("_follow", &[]);
            } else if let Some(cam) = node.get_viewport().and_then(|view| view.get_camera_3d()) {
                node.set_global_transform(
                    cam.get_global_transform()
                        .translated_local(Vector3::FORWARD * num(&warm, "_offset") as f32),
                );
            }
        }
        if let (Ok(mut camera), Ok(source)) = (
            warm.get("_own_stage_cam").try_to::<Gd<Camera3D>>(),
            warm.get("_own_stage_src").try_to::<Gd<Camera3D>>(),
        ) {
            camera.set_global_transform(source.get_global_transform());
        }
        if live {
            let elapsed = tick() - whole(&warm, "_start_msec");
            if elapsed > (num(&warm, "timeout_sec") * 1000.) as i64
                || (elapsed > 0 && list(&warm, "_items").is_empty())
            {
                warm.call("_finish", &[]);
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimMapImportNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimMapImportNode {
    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if tick() >= node.get("_hide_at_msec").to::<i64>() {
            if let Ok(mut layer) = node.get("_layer").try_to::<Obj>() {
                layer.set("visible", &false.to_variant());
            }
            node.set_process(false);
        }
    }
}
mod busy;
pub(crate) mod timeline;
