//! `GSSimFigureTicks`: gs-player-char's figure ticker asks here which figures have a frame to run instead of calling
//! every figure to compare its place in script. Each figure's settled place is written when the figure finds its floor
//! ([method settle]); the only thing read a frame is each node's `global_position`.

use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_figure::ticks::Ticks;
use gs_sim_math::Vec3 as V3;

use crate::figure_steps::GSSimFigureSteps;
use crate::figure_tick::{self, Frame};

/// One ticker's figures, by the slot [method join] gave each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureTicks {
    ticks: Ticks,
    nodes: Vec<Option<InstanceId>>,
    /// Each slot's place on the batch's step list ([method follow]), None before its first batch.
    follows: Vec<Option<(Gd<GSSimFigureSteps>, usize)>>,
    out: Vec<i32>,
}

#[godot_api]
impl GSSimFigureTicks {
    /// One frame of every listed figure that has one to run, and one `animate_all` of [param batch] for those with a pose
    /// due. Drops the freed ones and those back on their own `_process`. [param ask_all] runs every figure, due or not.
    /// [param lift_range]: past it from the camera a figure is not stood on its floor between steps (0: always).
    #[func(gd_self)]
    pub(crate) fn run(
        this: Gd<Self>,
        frame: i64,
        delta: f64,
        lift_range: f64,
        ask_all: bool,
        batch: Gd<Object>,
    ) {
        crate::calls::hit("GSSimFigureTicks.run");
        // Copied out: a step settles, follows, joins and frees figures, so nothing stays bound across one.
        let due: Vec<(i32, Option<InstanceId>)> = {
            let mut own = this.clone();
            let mut own = own.bind_mut();
            if ask_all {
                let all = own.nodes.iter().enumerate();
                all.filter(|(_, id)| id.is_some())
                    .map(|(slot, id)| (slot as i32, *id))
                    .collect()
            } else {
                own.gather(lift_range);
                own.out
                    .iter()
                    .map(|&slot| (slot, own.nodes[slot as usize]))
                    .collect()
            }
        };
        let mut poses = Poses::default();
        for (slot, id) in due {
            let node = id.and_then(|id| Gd::<Node3D>::try_from_instance_id(id).ok());
            if let Some(mut figure) = node {
                match figure_tick::central(&mut figure, frame, delta, lift_range) {
                    Frame::Done => continue,
                    Frame::Pose(speed, step) => {
                        poses.add(&figure, speed, step);
                        continue;
                    }
                    Frame::Left => {}
                }
                figure.set("_tick_slot", &(-1).to_variant());
                figure.set("_tick_native", &Variant::nil());
            }
            let mut own = this.clone();
            let mut own = own.bind_mut();
            // An earlier figure's step may have handed this slot to another one.
            if own.nodes[slot as usize] == id {
                own.leave(slot);
            }
        }
        poses.draw(batch);
    }

    /// The frame of [param figure], which no list holds: `GSHumanoidFigure._tick`.
    #[func]
    pub(crate) fn step(mut figure: Gd<Node3D>, delta: f64, lift_range: f64, batch: Gd<Object>) {
        crate::calls::hit("GSSimFigureTicks.step");
        if let Some((speed, step)) = figure_tick::own(&mut figure, delta, lift_range) {
            let mut poses = Poses::default();
            poses.add(&figure, speed, step);
            poses.draw(batch);
        }
    }

    /// Stands [param figure] on the floor it is drawn inside: `GSHumanoidFigure._lift_body`.
    #[func]
    fn stand(mut figure: Gd<Node3D>) {
        crate::calls::hit("GSSimFigureTicks.stand");
        figure_tick::stand(&mut figure);
    }

    /// `GSHumanoidFigure.pose_apply` past the record: the lift and, on a floor, the feet.
    #[func]
    fn replayed(mut figure: Gd<Node3D>) {
        crate::calls::hit("GSSimFigureTicks.replayed");
        figure_tick::replayed(&mut figure);
    }

    /// How many figures are listed.
    #[func]
    fn count(&self) -> i32 {
        crate::calls::hit("GSSimFigureTicks.count");
        self.nodes.iter().flatten().count() as i32
    }

    /// Puts [param figure] on the list and returns its slot. [param always]: it runs every frame, moved or not.
    #[func]
    pub(crate) fn join(&mut self, figure: Gd<Node3D>, always: bool) -> i32 {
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
    fn settle(&mut self, slot: i32, at: Vector3) {
        crate::calls::hit("GSSimFigureTicks.settle");
        self.settle_row(slot, at);
    }

    /// [method settle] from this library, not counted as a script's call.
    pub(crate) fn settle_row(&mut self, slot: i32, at: Vector3) {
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

    /// The figure in [param slot] is [param step_slot] on [param steps]: a run reads there how far it was
    /// from the camera and whether it was seen. A negative [param step_slot] forgets it.
    #[func]
    pub(crate) fn follow(&mut self, slot: i32, steps: Gd<GSSimFigureSteps>, step_slot: i32) {
        crate::calls::hit("GSSimFigureTicks.follow");
        if let Ok(slot) = usize::try_from(slot)
            && self.ticks.used(slot)
        {
            self.follows[slot] = usize::try_from(step_slot).ok().map(|at| (steps, at));
        }
    }
}

/// The figures of one frame with a pose due.
#[derive(Default)]
struct Poses {
    figures: VarArray,
    speeds: Vec<f64>,
    deltas: Vec<f64>,
}

impl Poses {
    fn add(&mut self, figure: &Gd<Node3D>, speed: f64, delta: f64) {
        self.figures.push(&figure.to_variant());
        self.speeds.push(speed);
        self.deltas.push(delta);
    }

    fn draw(self, batch: Gd<Object>) {
        if self.speeds.is_empty() {
            return;
        }
        let speeds = PackedFloat64Array::from(self.speeds);
        let deltas = PackedFloat64Array::from(self.deltas);
        if let Ok(batch) = batch.try_cast::<crate::figure_batch::GSSimFigureBatch>() {
            crate::figure_batch::GSSimFigureBatch::animate(
                batch,
                self.figures.upcast_any_array(),
                speeds,
                deltas,
                -1,
            );
        }
    }
}

impl GSSimFigureTicks {
    /// Fills `out` with the slots that have a frame to run, in slot order: moved off their settled place, always run, or
    /// freed. Not one outside the tree, nor a moved one that would not look for its floor before its next clip step.
    fn gather(&mut self, lift_range: f64) {
        self.out.clear();
        for (slot, id) in self.nodes.iter().enumerate() {
            let Some(id) = id else {
                continue;
            };
            let Ok(node) = Gd::<Node3D>::try_from_instance_id(*id) else {
                self.out.push(slot as i32);
                continue;
            };
            if !self.ticks.always(slot)
                && let Some((steps, at)) = &self.follows[slot]
                && !steps.bind().between(*at, *id, lift_range)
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
    }
}
