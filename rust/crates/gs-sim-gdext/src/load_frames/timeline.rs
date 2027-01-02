//! Native timestamps and frame accounting for the FC load timeline.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{list, tick};
use crate::game_frame::obj;
use crate::net_glue::{flag, whole};
use godot::classes::rendering_server::RenderingInfo;
use godot::classes::{Engine, INode, Node, RenderingServer, Time};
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
                owner.set("_trace_left", &trace_left);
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

const SOURCES: [(RenderingInfo, &str); 4] = [
    (RenderingInfo::PIPELINE_COMPILATIONS_MESH, "mesh"),
    (RenderingInfo::PIPELINE_COMPILATIONS_SURFACE, "surface"),
    (RenderingInfo::PIPELINE_COMPILATIONS_DRAW, "draw"),
    (
        RenderingInfo::PIPELINE_COMPILATIONS_SPECIALIZATION,
        "specialization",
    ),
];
/// A traced warm-up draw at least this long names its items.
const WARM_ITEM_MARK_MS: i64 = 100;

fn drawn(owner: &mut Obj) {
    let Some(script) = owner.get_script() else {
        return;
    };
    let script = script.upcast::<Object>();
    let server = RenderingServer::singleton();
    let by_source: Array<i64> = SOURCES
        .iter()
        .map(|(info, _)| server.get_rendering_info(*info) as i64)
        .collect();
    let pipelines: i64 = by_source.iter_shared().sum();
    let texture_kb = server.get_rendering_info(RenderingInfo::TEXTURE_MEM_USED) as i64 >> 10;
    let buffer_kb = server.get_rendering_info(RenderingInfo::BUFFER_MEM_USED) as i64 >> 10;
    let draws = server.get_rendering_info(RenderingInfo::TOTAL_DRAW_CALLS_IN_FRAME);
    // -1 until a trace's first draw, which is its own baseline.
    let first = whole(owner, "_drawn_pipelines") < 0;
    let before: Array<i64> = if first {
        by_source.clone()
    } else {
        owner
            .get("_drawn_by_source")
            .try_to()
            .unwrap_or_else(|_| by_source.clone())
    };
    let was = |key: &str, now: i64| if first { now } else { whole(owner, key) };
    let more = pipelines - was("_drawn_pipelines", pipelines);
    let textures = texture_kb - was("_drawn_texture_kb", texture_kb);
    let buffers = buffer_kb - was("_drawn_buffer_kb", buffer_kb);
    let sources: Vec<String> = SOURCES
        .iter()
        .zip(by_source.iter_shared().zip(before.iter_shared()))
        .filter(|(_, (now, then))| now > then)
        .map(|((_, name), (now, then))| format!("{name} {}", now - then))
        .collect();
    let detail = format!(
        "pipelines +{more}{}, draws {draws}, textures {textures:+} KB, buffers {buffers:+} KB",
        if sources.is_empty() {
            String::new()
        } else {
            format!(" ({})", sources.join(", "))
        }
    );
    mark(
        &script,
        "drawn",
        GString::from(detail.as_str()).to_variant(),
    );
    owner.set("_drawn_pipelines", &pipelines.to_variant());
    owner.set("_drawn_by_source", &by_source.to_variant());
    owner.set("_drawn_texture_kb", &texture_kb.to_variant());
    owner.set("_drawn_buffer_kb", &buffer_kb.to_variant());
    let now = Time::singleton().get_ticks_usec() as i64;
    let since = (now - whole(owner, "_drawn_usec")) / 1000;
    let warm = list(owner, "_warm_new");
    if !warm.is_empty() && since >= WARM_ITEM_MARK_MS {
        let names: Vec<String> = warm
            .iter_shared()
            .map(|n| n.stringify().to_string())
            .collect();
        let label = format!("warm drew {}: {since} ms", names.join(", "));
        mark(&script, &label, Variant::nil());
    }
    owner.get("_warm_new").call("clear", &[]);
    owner.set("_drawn_usec", &now.to_variant());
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
    /// "drawn" with what that draw cost the renderer: pipelines compiled since the last draw (by source), its draw calls,
    /// and how far texture and buffer memory moved. A slow draw with pipelines is shader first-use; with memory, an upload.
    #[func(gd_self)]
    fn _on_drawn(this: Gd<Self>) {
        drawn(&mut this.upcast::<Object>());
    }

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
                RenderingServer::singleton()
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
