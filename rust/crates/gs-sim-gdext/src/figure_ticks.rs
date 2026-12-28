//! `GSSimFigureTicks`: gs-player-char's figure ticker asks here which figures have a frame to run instead of calling
//! every figure to compare its place in script. Each figure's settled place is written when the figure finds its floor
//! ([method settle]); the only thing read a frame is each node's `global_position`.

use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_figure::ticks::Ticks;
use gs_sim_math::Vec3 as V3;

use crate::figure_steps::GSSimFigureSteps;

/// One ticker's figures, by the slot [method join] gave each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureTicks {
    ticks: Ticks,
    nodes: Vec<Option<InstanceId>>,
    /// Each slot's place on the batch's step list ([method follow]), None before its first batch.
    follows: Vec<Option<(Gd<GSSimFigureSteps>, usize)>>,
    out: Vec<i32>,
    #[init(val = StringName::from("_central_step"))]
    step_name: StringName,
}

#[godot_api]
impl GSSimFigureTicks {
    /// One frame of every listed figure that has one to run: calls each due figure's `_central_step`, and drops the
    /// freed ones and those that answer false (they went back to their own `_process`). [param ask_all] calls every
    /// figure, due or not. [param lift_range] is [method due_between]'s.
    #[func(gd_self)]
    fn run(this: Gd<Self>, frame: i64, delta: f64, lift_range: f64, ask_all: bool) {
        crate::calls::hit("GSSimFigureTicks.run");
        // Copied out: a step settles, follows, joins and frees figures, so nothing stays bound across a call.
        let (due, name) = {
            let mut own = this.clone();
            let mut own = own.bind_mut();
            let due: Vec<(i32, Option<InstanceId>)> = if ask_all {
                let all = own.nodes.iter().enumerate();
                all.filter(|(_, id)| id.is_some()).map(|(slot, id)| (slot as i32, *id)).collect()
            } else {
                own.gather(Some(lift_range));
                own.out.iter().map(|&slot| (slot, own.nodes[slot as usize])).collect()
            };
            (due, own.step_name.clone())
        };
        let args = [frame.to_variant(), delta.to_variant()];
        for (slot, id) in due {
            let node = id.and_then(|id| Gd::<Node3D>::try_from_instance_id(id).ok());
            if let Some(mut figure) = node {
                if figure.call(&name, &args).try_to::<bool>().unwrap_or(false) {
                    continue;
                }
                // A step that freed its own figure leaves nothing to tell.
                if figure.is_instance_valid() {
                    figure.set("_tick_slot", &(-1).to_variant());
                    figure.set("_tick_native", &Variant::nil());
                }
            }
            let mut own = this.clone();
            let mut own = own.bind_mut();
            // An earlier figure's step may have handed this slot to another one.
            if own.nodes[slot as usize] == id {
                own.leave(slot);
            }
        }
    }

    /// How many figures are listed.
    #[func]
    fn count(&self) -> i32 {
        crate::calls::hit("GSSimFigureTicks.count");
        self.nodes.iter().flatten().count() as i32
    }

    /// Puts [param figure] on the list and returns its slot. [param always]: it runs every frame, moved or not.
    #[func]
    fn join(&mut self, figure: Gd<Node3D>, always: bool) -> i32 {
        crate::calls::hit("GSSimFigureTicks.join");
        let slot = self.ticks.join(always);
        if slot == self.nodes.len() {
            self.nodes.push(None);
            self.follows.push(None);
        }
        self.follows[slot] = None;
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
            self.follows[slot] = None;
        }
    }

    /// The figure in [param slot] has the floor under [param at]: it is not due again until it is drawn elsewhere.
    /// An infinite place makes it due.
    #[func]
    pub(crate) fn settle(&mut self, slot: i32, at: Vector3) {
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

    /// The figure in [param slot] is [param step_slot] on [param steps]: [method due_between] reads there how far it was
    /// from the camera and whether it was seen. A negative [param step_slot] forgets it.
    #[func]
    fn follow(&mut self, slot: i32, steps: Gd<GSSimFigureSteps>, step_slot: i32) {
        crate::calls::hit("GSSimFigureTicks.follow");
        if let Ok(slot) = usize::try_from(slot)
            && self.ticks.used(slot)
        {
            self.follows[slot] = usize::try_from(step_slot).ok().map(|at| (steps, at));
        }
    }

    /// The slots with a frame to run, in slot order: moved off their settled place, always run, or freed (the caller
    /// drops those with [method leave]). A figure outside the tree is not due.
    #[func]
    fn due(&mut self) -> PackedInt32Array {
        crate::calls::hit("GSSimFigureTicks.due");
        self.gather(None)
    }

    /// [method due] without the moved figures that would not look for their floor before their next clip step: past
    /// [param lift_range] from the camera or out of its view (0: none), as the list they [method follow] last counted.
    #[func]
    fn due_between(&mut self, lift_range: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimFigureTicks.due_between");
        self.gather(Some(lift_range))
    }
}

impl GSSimFigureTicks {
    fn gather(&mut self, lift_range: Option<f64>) -> PackedInt32Array {
        self.out.clear();
        for (slot, id) in self.nodes.iter().enumerate() {
            let Some(id) = id else {
                continue;
            };
            let Ok(node) = Gd::<Node3D>::try_from_instance_id(*id) else {
                self.out.push(slot as i32);
                continue;
            };
            if let Some(range) = lift_range
                && !self.ticks.always(slot)
                && let Some((steps, at)) = &self.follows[slot]
                && !steps.bind().between(*at, *id, range)
            {
                continue;
            }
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
