//! `GSSimFigureTicks`: gs-player-char's figure ticker asks here which figures have a frame to run instead of calling
//! every figure to compare its place in script. Each figure's settled place is written when the figure finds its floor
//! ([method settle]); the only thing read a frame is each node's `global_position`.

use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_figure::ticks::Ticks;
use gs_sim_math::Vec3 as V3;

/// One ticker's figures, by the slot [method join] gave each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureTicks {
    ticks: Ticks,
    nodes: Vec<Option<InstanceId>>,
    out: Vec<i32>,
}

#[godot_api]
impl GSSimFigureTicks {
    /// Puts [param figure] on the list and returns its slot. [param always]: it runs every frame, moved or not.
    #[func]
    fn join(&mut self, figure: Gd<Node3D>, always: bool) -> i32 {
        crate::calls::hit("GSSimFigureTicks.join");
        let slot = self.ticks.join(always);
        if slot == self.nodes.len() {
            self.nodes.push(None);
        }
        self.nodes[slot] = Some(figure.instance_id());
        slot as i32
    }

    /// Frees [param slot] for the next [method join].
    #[func]
    fn leave(&mut self, slot: i32) {
        crate::calls::hit("GSSimFigureTicks.leave");
        if let Ok(slot) = usize::try_from(slot)
            && self.ticks.leave(slot)
        {
            self.nodes[slot] = None;
        }
    }

    /// The figure in [param slot] has the floor under [param at]: it is not due again until it is drawn elsewhere.
    /// An infinite place makes it due.
    #[func]
    fn settle(&mut self, slot: i32, at: Vector3) {
        crate::calls::hit("GSSimFigureTicks.settle");
        if let Ok(slot) = usize::try_from(slot) {
            self.ticks.settle(slot, V3::new(at.x, at.y, at.z));
        }
    }

    /// Whether the figure in [param slot] runs every frame.
    #[func]
    fn set_always(&mut self, slot: i32, on: bool) {
        crate::calls::hit("GSSimFigureTicks.set_always");
        if let Ok(slot) = usize::try_from(slot) {
            self.ticks.set_always(slot, on);
        }
    }

    /// The slots with a frame to run, in slot order: moved off their settled place, always run, or freed (the caller
    /// drops those with [method leave]). A figure outside the tree is not due.
    #[func]
    fn due(&mut self) -> PackedInt32Array {
        crate::calls::hit("GSSimFigureTicks.due");
        self.out.clear();
        for (slot, id) in self.nodes.iter().enumerate() {
            let Some(id) = id else {
                continue;
            };
            let Ok(node) = Gd::<Node3D>::try_from_instance_id(*id) else {
                self.out.push(slot as i32);
                continue;
            };
            if !node.is_inside_tree() {
                continue;
            }
            let p = node.get_global_position();
            if self.ticks.due(slot, V3::new(p.x, p.y, p.z)) {
                self.out.push(slot as i32);
            }
        }
        PackedInt32Array::from(self.out.as_slice())
    }
}
