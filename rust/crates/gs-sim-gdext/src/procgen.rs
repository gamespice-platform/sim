//! `GSSimProcgen`: the loops over every cell of a generated map (`gs_sim_procgen`). GameSpice
//! Procedural Generation asks it while a map is made; the random draws stay in script.

use godot::prelude::*;
use gs_sim_procgen::{Limits, flood, seal, smooth, walkable};

fn side(length: i64) -> usize {
    usize::try_from(length).unwrap_or(0)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimProcgen {}

#[godot_api]
impl GSSimProcgen {
    /// [param cells] after [param iterations] cave smoothing passes.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn smooth(
        &self,
        cells: PackedByteArray,
        width: i64,
        height: i64,
        iterations: i64,
        birth: i64,
        death: i64,
        solid_border: bool,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimProcgen.smooth");
        let limits = Limits {
            birth,
            death,
            solid_border,
        };
        PackedByteArray::from(smooth(
            cells.as_slice(),
            side(width),
            side(height),
            side(iterations),
            limits,
        ))
    }

    /// The walkable cells reachable four ways from ([param x], [param y]), in the order they are met.
    #[func]
    fn flood(
        &self,
        cells: PackedByteArray,
        width: i64,
        height: i64,
        x: i64,
        y: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimProcgen.flood");
        PackedInt32Array::from(flood(cells.as_slice(), side(width), side(height), x, y))
    }

    /// How many of [param cells] can be walked on.
    #[func]
    fn walkable(&self, cells: PackedByteArray) -> i64 {
        crate::calls::hit("GSSimProcgen.walkable");
        walkable(cells.as_slice()) as i64
    }

    /// [param cells] with every walkable cell not in [param reached] made solid.
    #[func]
    fn seal(&self, cells: PackedByteArray, reached: PackedInt32Array) -> PackedByteArray {
        crate::calls::hit("GSSimProcgen.seal");
        PackedByteArray::from(seal(cells.as_slice(), reached.as_slice()))
    }
}

use godot::builtin::AnyArray;
use godot::classes::{INode, Node, Time};

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimProcgenRunnerNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimProcgenRunnerNode {
    fn process(&mut self, _delta: f64) {
        let mut runner = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if !runner.get("_running").booleanize() {
            return;
        }
        let start = Time::singleton().get_ticks_msec() as i64;
        runner.set("_started_ms", &start.to_variant());
        let Ok(pipeline) = runner.get("pipeline").try_to::<Gd<Object>>() else {
            return;
        };
        let Ok(mut root) = runner.get("_root").try_to::<Gd<Object>>() else {
            return;
        };
        let Ok(mut doc) = runner.get("_doc").try_to::<Gd<Object>>() else {
            return;
        };
        let steps = pipeline.get("steps").to::<AnyArray>();
        let mut index = runner.get("_index").to::<i64>();
        while index < steps.len() as i64 {
            let step = steps.at(index as usize);
            index += 1;
            runner.set("_index", &index.to_variant());
            let Ok(mut step) = step.try_to::<Gd<Object>>() else {
                continue;
            };
            if !step.get("enabled").booleanize() {
                continue;
            }
            let name = step.get("step_name");
            runner.emit_signal("step_started", vslice![name, index, steps.len() as i64]);
            let stream = root.call("stream", &[name.clone()]);
            let Ok(mut result) = step
                .call("apply", vslice![doc, stream])
                .try_to::<Gd<Object>>()
            else {
                return;
            };
            if !result.get("ok").booleanize() {
                let failure = result.call(
                    "wrap",
                    &[format!("step '{}'", name.stringify()).to_variant()],
                );
                runner.call("_on_attempt_failed", &[failure]);
                return;
            }
            if Time::singleton().get_ticks_msec() as i64 - start
                >= runner.get("frame_budget_ms").to::<i64>()
            {
                return;
            }
        }
        runner.set("_running", &false.to_variant());
        runner.set_process(false);
        let fingerprint = doc.call("fingerprint", &[]);
        doc.get("meta")
            .call("set", vslice!["fingerprint", fingerprint]);
        let Ok(mut result) = runner.get("_result_type").try_to::<Gd<Object>>() else {
            return;
        };
        let value = result.call("success", vslice![doc]);
        runner.emit_signal("finished", vslice![doc, value]);
    }
}
