//! Native timestamps and frame accounting for the FC load timeline.
use super::{list, tick};
use crate::game_frame::obj;
use crate::net_glue::{flag, whole};
use godot::classes::{Engine, INode, Node, Time};
use godot::prelude::*;
type Obj = Gd<Object>;

pub(crate) fn mark(script: &Obj, label: &str, detail: Variant) {
    let row = varray![
        tick(),
        Engine::singleton().get_process_frames() as i64,
        label,
        &detail
    ];
    script.get("_marks").call("append", &[row.to_variant()]);
}

fn bump(owner: &mut Obj, key: &str, amount: i64) {
    let raised = (whole(owner, key) + amount).to_variant();
    owner.set(key, &raised);
}

fn record(owner: &mut Obj, script: &Obj, now: i64, settling: bool) {
    let ms = now - whole(owner, "_last_ms");
    owner.set("_last_ms", &now.to_variant());
    let key = if settling {
        "_settle_worst"
    } else {
        "_worst_ms"
    };
    if ms > whole(owner, key) {
        owner.set(key, &ms.to_variant());
    }
    if ms >= if settling { 50 } else { 100 } {
        bump(
            owner,
            if settling {
                "_settle_slow"
            } else {
                "_slow_frames"
            },
            1,
        );
        mark(script, "slow_frame ms", ms.to_variant());
    }
}

fn advance(node: &mut Gd<Node>) {
    let mut owner = node.clone().upcast::<Object>();
    let Some(script) = owner.get_script() else {
        return;
    };
    let script = script.upcast::<Object>();
    let now = tick();
    let until = whole(&owner, "_settle_until");
    if until > 0 {
        record(&mut owner, &script, now, true);
        if now >= until {
            owner.set("_settle_until", &0i64.to_variant());
            node.set_process(false);
            if flag(&owner, "_trace_load") {
                let trace_left = whole(&owner, "_trace_left").min(1).to_variant();
                owner.set(
                    "_trace_left",
                    &trace_left,
                );
            }
            owner.call_deferred(
                "_report_settle",
                vslice![now, list(&script, "_marks").len() as i64],
            );
        }
        return;
    }
    if flag(&owner, "_done") {
        return;
    }
    let Some(mut gate) = obj(&owner, "gate") else {
        return;
    };
    record(&mut owner, &script, now, false);
    let reasons = gate.get("_order");
    let previous = owner.get("_holds");
    if reasons != previous {
        for key in list(&gate, "_order").iter_shared() {
            if !previous
                .call("has", std::slice::from_ref(&key))
                .booleanize()
            {
                mark(&script, "hold+", key);
            }
        }
        for key in list(&owner, "_holds").iter_shared() {
            if !reasons.call("has", std::slice::from_ref(&key)).booleanize() {
                mark(&script, "hold-", key);
            }
        }
        owner.set("_holds", &reasons.call("duplicate", &[]));
    }
    let state = whole(&gate, "_state");
    if state != whole(&owner, "_state") {
        owner.set("_state", &state.to_variant());
        mark(&script, "gate", state.to_variant());
    }
    if !super::gate_open(&mut gate) {
        owner.set("_seen_closed", &true.to_variant());
    } else if flag(&owner, "_seen_closed") {
        owner.set("_done", &true.to_variant());
        if flag(&owner, "_trace_load")
            && let Some(mut tree) = node.get_tree_or_null()
        {
            let callback = owner.callable("_on_node_added");
            if tree.is_connected("node_added", &callback) {
                tree.disconnect("node_added", &callback);
            }
        }
        owner.call_deferred("_report", &[]);
        owner.set(
            "_settle_from",
            &(list(&script, "_marks").len() as i64).to_variant(),
        );
        owner.set("_settle_until", &(now + 8000).to_variant());
        owner.set("_settle_worst", &0i64.to_variant());
        owner.set("_settle_slow", &0i64.to_variant());
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFcTimelineNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimFcTimelineNode {
    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        advance(&mut node);
    }
    fn physics_process(&mut self, _delta: f64) {
        let mut owner = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        bump(&mut owner, "_ticks", 1);
        let elapsed = Time::singleton().get_ticks_usec() as i64 - whole(&owner, "_tick_started");
        bump(&mut owner, "_tick_usec", elapsed);
    }
}

#[godot_api]
impl GSSimFcTimelineNode {
    #[func(gd_self)]
    fn _on_tick(this: Gd<Self>) {
        this.upcast::<Object>().set(
            "_tick_started",
            &(Time::singleton().get_ticks_usec() as i64).to_variant(),
        );
    }

    #[func(gd_self)]
    fn _on_frame(this: Gd<Self>) {
        let mut owner = this.upcast::<Object>();
        let Some(mut script) = owner.get_script() else {
            return;
        };
        let ticks = whole(&owner, "_ticks");
        let ms = whole(&owner, "_tick_usec") / 1000;
        mark(
            &script.clone().upcast(),
            &format!("frame: {ticks} ticks, nodes {ms} ms"),
            Variant::nil(),
        );
        owner.set("_ticks", &0i64.to_variant());
        owner.set("_tick_usec", &0i64.to_variant());
        bump(&mut owner, "_trace_left", -1);
        if whole(&owner, "_trace_left") <= 0 {
            if let Some(mut tree) = owner.clone().cast::<Node>().get_tree_or_null() {
                tree.disconnect("physics_frame", &owner.callable("_on_tick"));
                tree.disconnect("process_frame", &owner.callable("_on_frame"));
                godot::classes::RenderingServer::singleton()
                    .disconnect("frame_post_draw", &owner.callable("_on_drawn"));
            }
            owner.call("set_physics_process", &[false.to_variant()]);
            for key in ["_pass_start", "_pass_end"] {
                if let Some(mut node) = obj(&owner, key) {
                    node.call("set_process", &[false.to_variant()]);
                }
            }
            script.set("tracing", &false.to_variant());
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFcTimelinePassNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimFcTimelinePassNode {
    fn process(&mut self, _delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        if let Some(script) = node.get_parent().and_then(|parent| parent.get_script()) {
            let label = if node.get_process_priority() < 0 {
                "process pass"
            } else {
                "process end"
            };
            mark(&script.clone().upcast(), label, Variant::nil());
        }
    }
}
