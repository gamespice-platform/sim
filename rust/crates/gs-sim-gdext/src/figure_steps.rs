//! `GSSimFigureSteps`: gs-player-char's `GSHumanoidFigureBatch.animate_all` hands a frame's figures here instead of
//! asking each one in script whether it is posed this frame. Every figure's counters live here from its first batch on
//! (the figure's own fields read and write them); one [method run] looks at all of them from the cameras, sets their
//! shadows and draw ranges, and returns only the ones to pose, to lift or to give another body.

use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::classes::camera_3d::{KeepAspect, ProjectionType};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{Camera3D, Engine, MeshInstance3D, Skeleton3D};
use godot::obj::{InstanceId, Singleton};
use godot::prelude::*;
use gs_sim_figure::floor_plan::{HOLD, Limits, PLAN_ROW, Stand, TOLD_ROW};
use gs_sim_figure::steps::{Entry, Eye, Look, Place, Row, Tune, look};
use gs_sim_math::Vec3 as V3;

use crate::carry_state::GSSimCarryState;
use crate::figure::{GSSimLegs, GSSimTurnLimit, xf};
use crate::figure_batch::{MIND_ROW, carry_on};
use crate::figure_crowd::Settling;
use crate::figure_frame::Frame;
use crate::figure_held::{Held, Mood};
use crate::figure_mind::GSSimFigureMind;
use crate::names::read;
use crate::world_hold::gt;

/// One figure: its node, its drawn mesh and its counters.
pub(crate) struct Figure {
    pub(crate) id: InstanceId,
    mesh: Option<InstanceId>,
    pub(crate) row: Row,
    pub(crate) mood: Mood,
    pub(crate) held: Option<Held>,
    pub(crate) bones: Option<Bones>,
    pub(crate) mind: Option<Mind>,
    pub(crate) frame: Option<Frame>,
    /// What its settling hung on when the script was last asked, and the staged steps since.
    pub(crate) settling: (Option<Settling>, u32),
}

/// What a figure decides with, handed over once ([method GSSimFigureSteps.bind_mind]): its mind, its carry's clocks and the
/// motion Dictionary its game fills, the same one the script holds.
pub(crate) struct Mind {
    pub(crate) mind: Gd<GSSimFigureMind>,
    pub(crate) carry: Option<Gd<GSSimCarryState>>,
    pub(crate) motion: AnyDictionary,
}

/// How many values [method GSSimFigureSteps.minds] reads a figure: its slot, delta, speed and `GSSimFigureMind.step`'s bits.
const MIND_ARGS: usize = 4;

/// What a figure's restore and lower need of its body, handed over once per body ([method GSSimFigureSteps.bind_body]).
pub(crate) struct Bones {
    pub(crate) legs: Gd<GSSimLegs>,
    pub(crate) turn: Gd<GSSimTurnLimit>,
    pub(crate) stride: Gd<GSSimTurnLimit>,
    skeleton: InstanceId,
    pub(crate) model: InstanceId,
    to_model: Transform3D,
    floor_y: PackedFloat32Array,
    /// The model in its figure as it was built, before any lift ([method GSSimFigureSteps.stand_body]).
    base: Option<Transform3D>,
    /// What only a setting changes ([method GSSimFigureSteps.limits_body]).
    pub(crate) limits: Option<Limits>,
}

impl Bones {
    /// The skeleton's frame in its figure, multiplied as the engine does.
    pub(crate) fn to_figure(&self) -> Option<Transform3D> {
        let model = Gd::<Node3D>::try_from_instance_id(self.model).ok()?;
        Some(gt(xf(&model.get_transform()).mul(&xf(&self.to_model))))
    }

    pub(crate) fn skeleton(&self) -> Option<Gd<Skeleton3D>> {
        Gd::try_from_instance_id(self.skeleton).ok()
    }
}

/// How many values [method GSSimFigureSteps.lower] reads a figure: `GSSimLegs.lower`'s thirteen, the wall's normal and
/// distance, and the way up.
const LOWER_ROW: usize = 20;
const LOWER_ARGS: usize = 13;
// [method GSSimFigureSteps.lower_plan] reads `PLAN_ROW` a figure: [constant LOWER_ROW], then flags, the lift before this step, the
// height, the flight floor, the drop, the hold's reach and settle and release lift, the landing's plant and the step off.
/// What it answers a figure: the flags, then the drop.
const PLAN_OUT: usize = 2;

/// The camera of one viewport on one process frame.
struct View {
    frame: u64,
    viewport: InstanceId,
    camera: Option<InstanceId>,
    eye: Option<Eye>,
}

crate::names::names!(TuneKeys {
    tuning_revision,
    shadow_range,
    draw_range,
    lift_range,
    anim_near_range,
    anim_far_range,
    offscreen_step,
    unseen_step,
    lazy_unseen,
    lod_bias,
});

thread_local! { static TUNE_KEYS: TuneKeys = TuneKeys::default(); }

/// Every batched figure, by the slot [method join] gave each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureSteps {
    pub(crate) figures: Vec<Figure>,
    slots: HashMap<InstanceId, usize>,
    tune: Tune,
    /// The script's `tuning_revision` that [member tune] was read at.
    tuned: Option<i64>,
    view: Option<View>,
    due: Vec<(usize, usize)>,
    lifts: Vec<(usize, usize)>,
    details: Vec<(usize, i64)>,
    eyes: Vec<Eye>,
    out: Vec<f64>,
}

impl GSSimFigureSteps {
    /// Whether `id`, in `slot`, follows the floor between its clip's steps. True when the slot holds another figure:
    /// the caller then asks the script.
    pub(crate) fn between(&self, slot: usize, id: InstanceId, lift_range: f64) -> bool {
        self.figures
            .get(slot)
            .is_none_or(|f| f.id != id || f.row.between(lift_range))
    }
}

#[godot_api]
impl GSSimFigureSteps {
    /// Puts [param figure] on the list with its counters as the script left them ([method write]'s fields in order) and
    /// returns its slot. A freed figure's slot is given out again.
    #[func]
    fn join(&mut self, figure: Gd<Node3D>, counters: PackedFloat64Array, lift_at: Vector3) -> i32 {
        crate::calls::hit("GSSimFigureSteps.join");
        let id = figure.instance_id();
        let mut row = Row::default();
        row.lift_at = v3(lift_at);
        for (field, value) in counters.as_slice().iter().enumerate() {
            set(&mut row, field, *value);
        }
        let made = Figure {
            id,
            mesh: None,
            row,
            mood: Mood::default(),
            held: None,
            bones: None,
            mind: None,
            frame: None,
            settling: (None, 0),
        };
        let dead = |f: &Figure| Gd::<Node3D>::try_from_instance_id(f.id).is_err();
        let slot = match self.slots.get(&id) {
            Some(slot) => *slot,
            None => self
                .figures
                .iter()
                .position(dead)
                .unwrap_or(self.figures.len()),
        };
        if slot == self.figures.len() {
            self.figures.push(made);
        } else {
            self.slots.remove(&self.figures[slot].id);
            self.figures[slot] = made;
        }
        self.slots.insert(id, slot);
        slot as i32
    }

    /// The body in [param slot]: the mesh drawn, how many bodies it swaps between by distance, whether it has clips to
    /// step, and its height in metres. Told whenever the figure is built or cleared.
    #[func]
    fn body(
        &mut self,
        slot: i32,
        mesh: Option<Gd<MeshInstance3D>>,
        details: i64,
        posed: bool,
        height: f64,
    ) {
        crate::calls::hit("GSSimFigureSteps.body");
        if let Some(figure) = self.figure(slot) {
            figure.mesh = mesh.map(|m| m.instance_id());
            figure.row.details = details;
            figure.row.posed = posed;
            figure.row.height = height;
        }
    }

    /// The bones [method restore] and [method lower] pose for the figure in [param slot]: its native legs and limits, the
    /// skeleton, the model it hangs under with the skeleton's frame in it ([param to_model]) and the drawn height of each
    /// ankle at rest. Told whenever one of them changes; a null one unbinds. Returns whether the slot is bound.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn bind_body(
        &mut self,
        slot: i32,
        legs: Option<Gd<GSSimLegs>>,
        turn: Option<Gd<GSSimTurnLimit>>,
        stride: Option<Gd<GSSimTurnLimit>>,
        skeleton: Option<Gd<Skeleton3D>>,
        model: Option<Gd<Node3D>>,
        to_model: Transform3D,
        floor_y: PackedFloat32Array,
    ) -> bool {
        crate::calls::hit("GSSimFigureSteps.bind_body");
        let Some(figure) = self.figure(slot) else {
            return false;
        };
        figure.bones = match (legs, turn, stride, skeleton, model) {
            (Some(legs), Some(turn), Some(stride), Some(skeleton), Some(model)) => Some(Bones {
                legs,
                turn,
                stride,
                skeleton: skeleton.instance_id(),
                model: model.instance_id(),
                to_model,
                floor_y,
                base: None,
                limits: None,
            }),
            _ => None,
        };
        figure.bones.is_some()
    }

    /// The mind of the figure in [param slot], its carry's clocks (or null) and its motion Dictionary, which is read where it
    /// is, not copied. Told when one of them is another object; a null mind unbinds. Returns whether the slot has a mind.
    #[func]
    pub(crate) fn bind_mind(
        &mut self,
        slot: i32,
        mind: Option<Gd<GSSimFigureMind>>,
        carry: Option<Gd<GSSimCarryState>>,
        motion: AnyDictionary,
    ) -> bool {
        crate::calls::hit("GSSimFigureSteps.bind_mind");
        let Some(figure) = self.figure(slot) else {
            return false;
        };
        figure.mind = mind.map(|mind| Mind {
            mind,
            carry,
            motion,
        });
        figure.mind.is_some()
    }

    /// `GSSimLegs.restore_with` for the bound figure in each of [param slots], in order.
    #[func]
    pub(crate) fn restore(&mut self, slots: PackedInt32Array) {
        crate::calls::hit("GSSimFigureSteps.restore");
        for slot in slots.as_slice() {
            let Some(bones) = self.bones(*slot) else {
                continue;
            };
            let skeleton = bones.skeleton();
            let (turn, stride) = (bones.turn.clone(), bones.stride.clone());
            bones
                .legs
                .bind_mut()
                .restore_with(skeleton, Some(turn), Some(stride));
        }
    }

    /// `GSSimLegs.lower` for the bound figure in each of [param slots], in order, with the frames read from its nodes:
    /// twenty of [param rows] a figure, `lower`'s thirteen `args`, the wall's normal and distance, and the way up (both in
    /// skeleton space). Returns each one's `holding`, 0 for a slot with no bound body.
    #[func]
    fn lower(&mut self, slots: PackedInt32Array, rows: PackedFloat64Array) -> PackedByteArray {
        crate::calls::hit("GSSimFigureSteps.lower");
        let mut held = PackedByteArray::new();
        for (slot, row) in slots
            .as_slice()
            .iter()
            .zip(rows.as_slice().as_chunks::<LOWER_ROW>().0)
        {
            held.push(u8::from(self.lower_one(*slot, row).unwrap_or(false)));
        }
        held
    }

    /// The model of the bound figure in [param slot] as it was built, before any lift. [method lower_plan] needs it, and
    /// [method bind_body] forgets it.
    #[func]
    fn stand_body(&mut self, slot: i32, base: Transform3D) {
        crate::calls::hit("GSSimFigureSteps.stand_body");
        if let Some(bones) = self.bones(slot) {
            bones.base = Some(base);
        }
    }

    /// [method lower] with `GSHumanoidFigure._floor_plan` decided here too, for bodies that do not lean: the lower
    /// ankle's height, the drop through a run's flight (the model is moved), the landing and the feet's hold. Thirty of
    /// [param rows] a figure. Returns two a figure: flags (the plan's three bits, 8 holding, 16 landing) and the drop;
    /// flags of -1 for a slot with no bound body.
    #[func]
    fn lower_plan(
        &mut self,
        slots: PackedInt32Array,
        rows: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureSteps.lower_plan");
        let mut out = Vec::with_capacity(slots.len() * PLAN_OUT);
        for (slot, row) in slots
            .as_slice()
            .iter()
            .zip(rows.as_slice().as_chunks::<PLAN_ROW>().0)
        {
            out.extend(self.plan_one(*slot, row).unwrap_or([-1.0, row[24]]));
        }
        PackedFloat64Array::from(out)
    }

    /// What a planned lower of the bound figure in [param slot] takes that only a setting changes: its height, flight
    /// floor, the hold's reach, settle speed and step's lift, the landing's plant and the step off, the hold's height and
    /// release, and 1 to draw the shoes on the legs.
    /// [method lower_told] needs it, and [method bind_body] forgets it. Returns whether it was taken.
    #[func]
    pub(crate) fn limits_body(&mut self, slot: i32, values: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimFigureSteps.limits_body");
        let Ok(values) = <&[f64; Limits::VALUES]>::try_from(values.as_slice()) else {
            return false;
        };
        let Some(bones) = self.bones(slot) else {
            return false;
        };
        bones.limits = Some(Limits::from_values(values));
        true
    }

    /// [method lower_plan] for bodies off the walls, told seven of [param rows] a figure: bits, delta, the lift, the lift
    /// before it, the drop and the turn rates of legs and arms; the rest is what [method limits_body] was told. The bits
    /// are the plan's six, then 64 seen and 128 the legs drawn as posed. The same answer.
    #[func]
    fn lower_told(
        &mut self,
        slots: PackedInt32Array,
        rows: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureSteps.lower_told");
        let mut out = Vec::with_capacity(slots.len() * PLAN_OUT);
        for (slot, told) in slots
            .as_slice()
            .iter()
            .zip(rows.as_slice().as_chunks::<TOLD_ROW>().0)
        {
            let limits = self.bones(*slot).and_then(|bones| bones.limits);
            let answer = limits.and_then(|limits| self.plan_one(*slot, &limits.row(told)));
            out.extend(answer.unwrap_or([-1.0, told[4]]));
        }
        PackedFloat64Array::from(out)
    }

    /// [method shut] for each of [param slots].
    #[func]
    fn shut_all(&mut self, slots: PackedInt32Array) {
        crate::calls::hit("GSSimFigureSteps.shut_all");
        for slot in slots.as_slice() {
            if let Some(figure) = self.figure(*slot) {
                figure.row.shut();
            }
        }
    }

    /// Whether the figure in [param slot] is drawn at the eye: near and in view while shown, by no camera test.
    #[func]
    fn set_at_eye(&mut self, slot: i32, on: bool) {
        crate::calls::hit("GSSimFigureSteps.set_at_eye");
        if let Some(figure) = self.figure(slot) {
            figure.row.at_eye = on;
        }
    }

    /// The figure in [param slot] looked for the floor under [param at].
    #[func]
    fn settle(&mut self, slot: i32, at: Vector3) {
        crate::calls::hit("GSSimFigureSteps.settle");
        self.settle_row(slot, at);
    }

    /// [method settle] from this library, not counted as a script's call.
    pub(crate) fn settle_row(&mut self, slot: i32, at: Vector3) {
        if let Some(figure) = self.figure(slot) {
            figure.row.lift_at = v3(at);
        }
    }

    /// `GSHumanoidFigure`'s static ranges and steps, told when one changed.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn tune(
        &mut self,
        shadow_range: f64,
        draw_range: f64,
        lift_range: f64,
        near: f64,
        far: f64,
        offscreen_step: i64,
        unseen_step: i64,
        lazy_unseen: bool,
        lod_bias: f64,
    ) {
        crate::calls::hit("GSSimFigureSteps.tune");
        self.tune = Tune {
            shadow_range,
            draw_range,
            lift_range,
            near,
            far,
            offscreen_step: offscreen_step.max(1),
            unseen_step: unseen_step.max(1),
            lazy_unseen,
            lod_bias,
        };
    }

    /// [method tune] from `GSHumanoidFigure`'s statics, read off the script when its `tuning_revision` moved.
    #[func]
    pub(crate) fn tune_from(&mut self, figure: Gd<Object>) {
        crate::calls::hit("GSSimFigureSteps.tune_from");
        TUNE_KEYS.with(|k| {
            let revision = read::<i64>(&figure, &k.tuning_revision);
            if self.tuned == Some(revision) {
                return;
            }
            self.tuned = Some(revision);
            self.tune = Tune {
                shadow_range: read(&figure, &k.shadow_range),
                draw_range: read(&figure, &k.draw_range),
                lift_range: read(&figure, &k.lift_range),
                near: read(&figure, &k.anim_near_range),
                far: read(&figure, &k.anim_far_range),
                offscreen_step: read::<i64>(&figure, &k.offscreen_step).max(1),
                unseen_step: read::<i64>(&figure, &k.unseen_step).max(1),
                lazy_unseen: read(&figure, &k.lazy_unseen),
                lod_bias: read(&figure, &k.lod_bias),
            };
        });
    }

    /// Forgets the frame's camera: it moved after a figure was stepped.
    #[func]
    fn forget_camera(&mut self) {
        crate::calls::hit("GSSimFigureSteps.forget_camera");
        self.view = None;
    }

    /// One counter of the figure in [param slot]: 0 frame, 1 anim step, 2 owed seconds, 3 drawn, 4 distance, 5 seen,
    /// 6 detail, 7 foregrip age, 8 foregrip stale.
    #[func]
    fn read(&mut self, slot: i32, field: i32) -> f64 {
        crate::calls::hit("GSSimFigureSteps.read");
        self.figure(slot).map_or(0.0, |f| get(&f.row, field))
    }

    /// Writes the counter [method read] reads.
    #[func]
    fn write(&mut self, slot: i32, field: i32, value: f64) {
        crate::calls::hit("GSSimFigureSteps.write");
        if let (Some(figure), Ok(field)) = (self.figure(slot), usize::try_from(field)) {
            set(&mut figure.row, field, value);
        }
    }

    /// The posed figure in [param slot] ended its step: its foregrip is a step older.
    #[func]
    fn shut(&mut self, slot: i32) {
        crate::calls::hit("GSSimFigureSteps.shut");
        self.shut_row(slot);
    }

    /// [method shut] from this library.
    pub(crate) fn shut_row(&mut self, slot: i32) {
        if let Some(figure) = self.figure(slot) {
            figure.row.shut();
        }
    }

    /// Whether the figure in [param slot] still holds the foregrip last handed over.
    #[func]
    pub(crate) fn grip_fresh(&mut self, slot: i32) -> bool {
        crate::calls::hit("GSSimFigureSteps.grip_fresh");
        self.figure(slot).is_some_and(|f| f.row.grip_fresh())
    }

    /// Counts the first [param count] of [param figures], each at its entry of [param speeds] over its entry of
    /// [param deltas]. [param lods] are the distances a body is swapped past, [param watchers] the instance ids of
    /// further cameras. Returns the numbers of due, lifted and swapped figures, then a row for each: due
    /// (entry, owed seconds, last speed, seen, distance), lifted (entry), swapped (entry, level). When some figures
    /// have no slot nothing is counted: it returns -1 and their entries, to [method join] and call again.
    #[func]
    pub(crate) fn run(
        &mut self,
        figures: AnyArray,
        speeds: PackedFloat64Array,
        deltas: PackedFloat64Array,
        count: i64,
        lods: PackedFloat32Array,
        watchers: PackedInt64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureSteps.run");
        let n = usize::try_from(count).unwrap_or(0);
        let n = n.min(figures.len()).min(speeds.len()).min(deltas.len());
        let mut nodes = Vec::with_capacity(n);
        self.out.clear();
        for entry in 0..n {
            let Ok(node) = figures.at(entry).try_to::<Gd<Node3D>>() else {
                nodes.push(None);
                continue;
            };
            let slot = self.slots.get(&node.instance_id()).copied();
            if slot.is_none() {
                self.out.push(entry as f64);
            }
            nodes.push(slot.map(|slot| (slot, node)));
        }
        if !self.out.is_empty() {
            self.out.insert(0, -1.0);
            return PackedFloat64Array::from(self.out.as_slice());
        }
        let others = watching(watchers.as_slice());
        let frame = Engine::singleton().get_process_frames();
        self.due.clear();
        self.lifts.clear();
        self.details.clear();
        for (entry, found) in nodes.iter().enumerate() {
            let Some((slot, node)) = found else {
                continue;
            };
            let slot = *slot;
            let place = node.is_inside_tree().then(|| {
                let t = node.get_global_transform();
                Place {
                    at: v3(t.origin),
                    up: v3(t.basis.col_b()),
                    shown: node.is_visible_in_tree(),
                }
            });
            let seen = self.look_at(slot, node, place.as_ref(), &others, frame);
            let told = self.figures[slot].row.count(
                Entry {
                    speed: speeds.as_slice()[entry],
                    delta: deltas.as_slice()[entry],
                },
                seen,
                place.map(|p| p.at),
                lods.as_slice(),
                self.tune.lift_range,
            );
            if told.due {
                self.due.push((slot, entry));
            }
            if told.lift {
                self.lifts.push((slot, entry));
            }
            if let Some(level) = told.detail {
                self.details.push((entry, level));
            }
        }
        self.rows()
    }
}

impl GSSimFigureSteps {
    /// One figure's fifteen numbers, as `mind_carry` answers them, or none without a live figure and its mind.
    pub(crate) fn think_one(
        &mut self,
        &[slot, delta, speed, bits]: &[f64; MIND_ARGS],
    ) -> Option<[f64; MIND_ROW]> {
        let figure = self.figure(slot as i32)?;
        let node = Gd::<Node3D>::try_from_instance_id(figure.id).ok()?;
        let own = figure.mind.as_mut()?;
        let at = if node.is_inside_tree() {
            node.get_global_transform()
        } else {
            node.get_transform()
        };
        let told = own
            .mind
            .bind_mut()
            .run(&own.motion, &at, delta, speed, bits as i64);
        let told = carry_on(told, own.carry.as_mut(), delta);
        figure.mood = Mood::of(&told);
        Some(told)
    }

    /// One figure's [method lower], or none without a live bound body.
    fn lower_one(&mut self, slot: i32, row: &[f64; LOWER_ROW]) -> Option<bool> {
        let figure = self.figure(slot)?;
        let node = Gd::<Node3D>::try_from_instance_id(figure.id).ok()?;
        let bones = figure.bones.as_mut()?;
        let skeleton = bones.skeleton()?;
        let model = Gd::<Node3D>::try_from_instance_id(bones.model).ok()?;
        // Multiplied as the engine does, so the frames are the script's to the bit.
        let to_figure = xf(&model.get_transform()).mul(&xf(&bones.to_model));
        let to_world = xf(&node.get_global_transform()).mul(&to_figure);
        let at = |i: usize| Vector3::new(row[i] as f32, row[i + 1] as f32, row[i + 2] as f32);
        let wall = Plane {
            normal: at(LOWER_ARGS),
            d: row[LOWER_ARGS + 3] as f32,
        };
        let (turn, stride) = (bones.turn.clone(), bones.stride.clone());
        let held = bones.legs.bind_mut().lower(
            Some(skeleton),
            wall,
            at(LOWER_ARGS + 4),
            Some(turn),
            Some(stride),
            gt(to_world),
            gt(to_figure),
            bones.floor_y.clone(),
            PackedFloat64Array::from(&row[..LOWER_ARGS]),
        );
        Some(held)
    }

    /// One figure's [method lower_plan], or none without a live bound body.
    pub(crate) fn plan_one(&mut self, slot: i32, row: &[f64; PLAN_ROW]) -> Option<[f64; PLAN_OUT]> {
        let bones = self.bones(slot)?;
        let base = bones.base?;
        let skeleton = bones.skeleton()?;
        let mut model = Gd::<Node3D>::try_from_instance_id(bones.model).ok()?;
        let flags = row[20] as u32;
        let (lift, lift_before, drop) = (row[9], row[21], row[24]);
        // A body tilted (swimming, prone) or set back under its own camera is drawn off the model as built: its base is then
        // the transform it is drawn with, less the lift in it.
        let now = model.get_transform();
        let base = if now.basis == base.basis && now.origin.z == base.origin.z {
            base
        } else {
            let mut at = now;
            at.origin.y -= (lift - drop) as f32;
            at
        };
        // The lift less the drop, rounded once, over the model.
        let stood = |lift: f64, drop: f64| {
            let mut at = base;
            at.origin.y += (lift - drop) as f32;
            at
        };
        let mut stand = Stand {
            delta: row[2],
            grounded: flags & 1 != 0,
            stride: flags & 2 != 0,
            in_tree: flags & 4 != 0,
            on_floor_before: flags & 8 != 0,
            landing: flags & 16 != 0,
            height: row[22],
            flight_floor: row[23],
            reach: row[25],
            land_plant: row[28],
            step_off: row[29],
        };
        let mut gap = f64::INFINITY;
        if flags & 32 != 0 {
            // Off the pose the clip left and the lift it was drawn with, as the script reads it before the floor's ray.
            let to_figure = xf(&stood(lift_before, drop)).mul(&xf(&bones.to_model));
            gap = bones.legs.bind_mut().lowest_ankle(
                Some(skeleton),
                gt(to_figure),
                bones.floor_y.clone(),
            ) + drop
                - lift_before;
        }
        if stand.lands() {
            bones.legs.bind_mut().arm();
            stand.landing = true;
        }
        let dropped = stand.drop(gap, drop);
        if dropped != drop {
            model.set_transform(stood(lift, dropped));
        }
        let holding = bones.legs.bind().holding();
        let (plan, landing) = stand.plan(holding);
        stand.landing = landing;
        let hold = plan & 3;
        let mut args = [0.0; LOWER_ROW];
        args.copy_from_slice(&row[..LOWER_ROW]);
        args[3] = f64::from(hold);
        args[4] = if plan & 4 != 0 { 1.0 } else { 0.0 };
        (args[6], args[7]) = if hold == HOLD {
            (row[26], stand.reach)
        } else {
            (stand.off_rate(), row[27])
        };
        let held = self.lower_one(slot, &args)?;
        let answer =
            f64::from(plan) + if held { 8.0 } else { 0.0 } + if landing { 16.0 } else { 0.0 };
        Some([answer, dropped])
    }

    /// What the cameras see of the figure in [param slot] (`step_for_distance`), its mesh told what follows from it.
    fn look_at(
        &mut self,
        slot: usize,
        node: &Gd<Node3D>,
        place: Option<&Place>,
        others: &[Watcher],
        frame: u64,
    ) -> Look {
        if !self.figures[slot].row.posed {
            return Look::BLIND;
        }
        if self.figures[slot].row.at_eye {
            return Look {
                seen: place.is_some_and(|p| p.shown),
                ..Look::BLIND
            };
        }
        let (Some(place), Some(viewport)) = (place, node.get_viewport()) else {
            return Look::BLIND;
        };
        let id = viewport.instance_id();
        if self
            .view
            .as_ref()
            .is_none_or(|v| v.frame != frame || v.viewport != id)
        {
            let camera = viewport.get_camera_3d();
            self.view = Some(View {
                frame,
                viewport: id,
                camera: camera.as_ref().map(|c| c.instance_id()),
                eye: camera.as_ref().map(eye_of),
            });
        }
        let Some((camera, eye)) = self.view.as_ref().and_then(|v| Some((v.camera?, v.eye?))) else {
            return Look::BLIND;
        };
        self.eyes.clear();
        self.eyes
            .extend(others.iter().filter(|w| w.id != camera).map(|w| w.eye));
        let figure = &self.figures[slot];
        let found = look(&self.tune, &eye, &self.eyes, place, figure.row.height);
        if let Some(mesh) = figure.mesh {
            draw(mesh, &self.tune, found.shadowed);
        }
        found
    }

    /// The lists of this run as [method run] returns them; every figure on them is off them again.
    fn rows(&mut self) -> PackedFloat64Array {
        self.out.push(self.due.len() as f64);
        self.out.push(self.lifts.len() as f64);
        self.out.push(self.details.len() as f64);
        for (slot, entry) in &self.due {
            let row = &mut self.figures[*slot].row;
            let owed = row.take();
            let seen = f64::from(u8::from(row.seen));
            self.out
                .extend([*entry as f64, owed, row.speed, seen, row.distance]);
        }
        for (slot, entry) in &self.lifts {
            self.figures[*slot].row.lifted();
            self.out.push(*entry as f64);
        }
        for (entry, level) in &self.details {
            self.out.extend([*entry as f64, *level as f64]);
        }
        PackedFloat64Array::from(self.out.as_slice())
    }
}

/// A camera besides the viewport's own that draws the figures.
struct Watcher {
    id: InstanceId,
    eye: Eye,
}

/// The live cameras among [param ids].
fn watching(ids: &[i64]) -> Vec<Watcher> {
    let live = |id: &i64| {
        let id = InstanceId::try_from_i64(*id)?;
        let camera = Gd::<Camera3D>::try_from_instance_id(id).ok()?;
        camera.is_inside_tree().then(|| Watcher {
            id,
            eye: eye_of(&camera),
        })
    };
    ids.iter().filter_map(live).collect()
}

/// Where [param camera] stands and how wide it sees.
fn eye_of(camera: &Gd<Camera3D>) -> Eye {
    let t = camera.get_global_transform();
    let size = camera
        .get_viewport()
        .map_or(Vector2::ONE, |v| v.get_visible_rect().size);
    let perspective = camera.get_projection() == ProjectionType::PERSPECTIVE;
    Eye::new(
        v3(t.origin),
        v3(t.basis.col_c()),
        perspective.then(|| f64::from(camera.get_fov())),
        (size.x, size.y),
        camera.get_keep_aspect_mode() == KeepAspect::HEIGHT,
    )
}

/// The shadow, draw range and level-of-detail bias of a figure's mesh, written only when they change.
fn draw(mesh: InstanceId, tune: &Tune, shadowed: bool) {
    let Ok(mut mesh) = Gd::<MeshInstance3D>::try_from_instance_id(mesh) else {
        return;
    };
    let shadow = if shadowed {
        ShadowCastingSetting::ON
    } else {
        ShadowCastingSetting::OFF
    };
    let now = mesh.get_cast_shadows_setting();
    if now != ShadowCastingSetting::SHADOWS_ONLY && now != shadow {
        mesh.set_cast_shadows_setting(shadow);
    }
    if mesh.get_visibility_range_end() != tune.draw_range as f32 {
        mesh.set_visibility_range_end(tune.draw_range as f32);
    }
    if mesh.get_lod_bias() != tune.lod_bias as f32 {
        mesh.set_lod_bias(tune.lod_bias as f32);
    }
}

/// The counters by [method GSSimFigureSteps.read]'s numbers.
fn get(row: &Row, field: i32) -> f64 {
    let flag = |on: bool| f64::from(u8::from(on));
    match field {
        0 => row.frame as f64,
        1 => row.step as f64,
        2 => row.owed,
        3 => flag(row.drawn),
        4 => row.distance,
        5 => flag(row.seen),
        6 => row.detail as f64,
        7 => row.grip_age as f64,
        8 => flag(row.grip_stale),
        _ => 0.0,
    }
}

fn set(row: &mut Row, field: usize, value: f64) {
    match field {
        0 => row.frame = value as i64,
        1 => row.step = (value as i64).max(1),
        2 => row.owed = value,
        3 => row.drawn = value != 0.0,
        4 => row.distance = value,
        5 => row.seen = value != 0.0,
        6 => row.detail = value as i64,
        7 => row.grip_age = value as i64,
        8 => row.grip_stale = value != 0.0,
        _ => {}
    }
}

fn v3(v: Vector3) -> V3 {
    V3::new(v.x, v.y, v.z)
}
