//! `GSSimFigureBatch`: one call per frame for a step's native bone work across every figure drawn.
//!
//! gs-player-char's `GSHumanoidFigure.animate_all` runs each figure's script up to a native call,
//! queues that call's arguments here, and makes the whole queue one call: [method mind] for what each
//! figure decides first (`GSSimFigureMind.step`), [method restore] for the
//! `GSSimLegs.restore_with` calls, [method upper] for the `GSSimFigurePose.upper` calls,
//! [method hold] for the support hands and finger eases after them ([method rigs] is both, for figures
//! that own a `GSSimFigureRig`) and
//! [method lower] for the `GSSimLegs.lower` calls. Each runs the same functions the single calls run,
//! one figure after another on this thread (a `Gd` cannot cross threads and the web build has none),
//! so the pose is the same; what it saves is the engine's dispatch of one call per figure.
//! Drawing only.

use godot::classes::Skeleton3D;
use godot::prelude::*;

use crate::carry_state::GSSimCarryState;
use crate::figure::{GSSimFigurePose, GSSimLegs, GSSimTurnLimit};
use crate::figure_mind::{GSSimFigureMind, OUT_STRIDE};
use crate::figure_rig::{GSSimFigureRig, OUT, ROW};
use crate::finger_ease::GSSimFingerEase;
use crate::support_hand::{GSSimSupportHand, HELD, VALUES};

/// Arguments per `restore_with` call in [method GSSimFigureBatch.restore]: legs, skeleton, turn, stride.
const RESTORE_STRIDE: usize = 4;
/// Arguments per `upper` call: the pose object, then `upper`'s ten.
const UPPER_STRIDE: usize = 11;
/// Arguments per `lower` call: the legs object, then `lower`'s nine.
const LOWER_STRIDE: usize = 10;
/// Entries per `mind` call: the mind, the motion dictionary, the transform; and its numbers: delta,
/// speed, bits.
const MIND_STRIDE: usize = 3;
/// Entries per `mind_carry` call: `mind`'s three, then the carry's state or null.
const CARRY_STRIDE: usize = 4;
/// `figure_mind`'s bit for a figure that carries, and the two `mind_carry` adds: the carry was stepped,
/// and its eases differ from before.
const CARRYING: i64 = 2;
pub(crate) const CARRY_STEPPED: i64 = 64;
pub(crate) const CARRY_CHANGED: i64 = 128;
/// Where `mind` returns its bits.
const BITS: usize = 1;
/// Entries per figure in [method GSSimFigureBatch.hold]: the support hand, the finger ease, the
/// skeleton, the clip, the arm's bones and the bones above it.
const HOLD_STRIDE: usize = 6;
/// Entries per figure in [method GSSimFigureBatch.rigs]: its rig and its skeleton-to-figure transform.
const RIG_STRIDE: usize = 2;

fn obj<T: GodotClass>(v: Option<&Variant>) -> Option<Gd<T>> {
    v.and_then(|v| v.try_to::<Gd<T>>().ok())
}

fn plane(v: Option<&Variant>) -> Plane {
    v.and_then(|v| v.try_to::<Plane>().ok()).unwrap_or(Plane {
        normal: Vector3::ZERO,
        d: 0.0,
    })
}

fn val<T: FromGodot + Default>(v: Option<&Variant>) -> T {
    v.and_then(|v| v.try_to_relaxed::<T>().ok())
        .unwrap_or_default()
}

/// One figure's row of [method GSSimFigureBatch.mind_carry]: what its mind decided, with the carry's bits, then the eases.
pub(crate) const MIND_ROW: usize = OUT_STRIDE + 4;

/// Steps the carry with what the mind decided in [param told] and returns both as one row.
pub(crate) fn carry_on(
    mut told: [f64; OUT_STRIDE],
    carry: Option<&mut Gd<GSSimCarryState>>,
    delta: f64,
) -> [f64; MIND_ROW] {
    let mut eases = [0.0; 4];
    if let Some(carry) = carry {
        let mut said = told[BITS] as i64;
        let mut carry = carry.bind_mut();
        let before = carry.eases();
        if let Some(now) = carry.run(delta, said & CARRYING != 0) {
            eases = now;
            said |= CARRY_STEPPED;
            if now != before {
                said |= CARRY_CHANGED;
            }
        }
        told[BITS] = said as f64;
    }
    let mut row = [0.0; MIND_ROW];
    row[..OUT_STRIDE].copy_from_slice(&told);
    row[OUT_STRIDE..].copy_from_slice(&eases);
    row
}

fn think(
    mut mind: Gd<GSSimFigureMind>,
    f: &[Variant],
    delta: f64,
    speed: f64,
    bits: f64,
) -> [f64; OUT_STRIDE] {
    // Any dictionary, typed or not: a typed one read as a `VarDictionary` would come out empty.
    let motion = f
        .get(1)
        .and_then(|v| v.try_to::<AnyDictionary>().ok())
        .unwrap_or_else(|| VarDictionary::new().upcast_any_dictionary());
    mind.bind_mut().run(
        &motion,
        &val::<Transform3D>(f.get(2)),
        delta,
        speed,
        bits as i64,
    )
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureBatch {
    driver: Option<Driver>,
}

#[derive(Clone)]
struct Driver {
    steps: Gd<crate::figure_steps::GSSimFigureSteps>,
    tuning: Gd<Object>,
    assets: Gd<Object>,
    frames: Gd<Object>,
    settle: Gd<Object>,
    clips: Gd<Object>,
    states: godot::builtin::AnyArray,
    hit: StringName,
    blend: f64,
}

#[godot_api]
impl GSSimFigureBatch {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn configure(
        &mut self,
        steps: Gd<crate::figure_steps::GSSimFigureSteps>,
        tuning: Gd<Object>,
        assets: Gd<Object>,
        frames: Gd<Object>,
        settle: Gd<Object>,
        clips: Gd<Object>,
        _rigs: Gd<Object>,
        states: godot::builtin::AnyArray,
        hit: StringName,
        blend: f64,
    ) {
        crate::calls::hit("GSSimFigureBatch.configure");
        self.driver = Some(Driver {
            steps,
            tuning,
            assets,
            frames,
            settle,
            clips,
            states,
            hit,
            blend,
        });
    }

    #[func(gd_self)]
    pub(crate) fn animate(
        this: Gd<Self>,
        figures: godot::builtin::AnyArray,
        speeds: PackedFloat64Array,
        deltas: PackedFloat64Array,
        count: i64,
    ) {
        use crate::figure_steps::GSSimFigureSteps;
        let Some(mut driver) = this.bind().driver.clone() else {
            return;
        };
        let size = figures.len() as i64;
        let count = if count < 0 { size } else { count.min(size) };
        driver.steps.bind_mut().tune_from(driver.tuning);
        let live = GSSimFigureSteps::open(
            driver.steps.clone(),
            figures,
            speeds,
            deltas,
            count,
            driver.assets.get("lod_distances").to(),
            driver.frames.get("watchers").to(),
            driver.settle,
            driver.hit,
            driver.blend,
            driver.clips.get("threads").to(),
            driver.states.clone(),
        );
        if live.is_empty() {
            return;
        }
        let live = live.upcast_any_array();
        GSSimFigureSteps::upper_all(driver.steps.clone(), live.clone(), driver.states.clone());
        GSSimFigureSteps::lower_all(driver.steps, live, driver.states);
    }

    /// `GSSimFigureMind.step` for each figure in [param calls], three entries a figure (the mind, the
    /// motion dictionary, the transform) and three in [param values] (delta, speed, bits), in order.
    /// Returns each call's eleven values one after another, zeros for a figure with no mind.
    #[func]
    fn mind(&self, calls: VarArray, values: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureBatch.mind");
        let c: Vec<Variant> = calls.iter_shared().collect();
        let rows = c.as_chunks::<MIND_STRIDE>().0;
        let mut out = Vec::with_capacity(rows.len() * OUT_STRIDE);
        for (f, &[delta, speed, bits]) in rows
            .iter()
            .zip(values.as_slice().as_chunks::<MIND_STRIDE>().0)
        {
            let told = match obj::<GSSimFigureMind>(f.first()) {
                Some(mind) => think(mind, f, delta, speed, bits),
                None => [0.0; OUT_STRIDE],
            };
            out.extend_from_slice(&told);
        }
        PackedFloat64Array::from(out)
    }

    /// [method mind], then each figure's carry with what its mind decided (`GSSimCarryState.step`):
    /// [param calls] has a fourth entry a figure, its carry state or null. Returns fifteen values a
    /// figure: `mind`'s eleven, with 64 added to the bits when the carry was stepped here and 128 when
    /// that changed an ease, then the carry's weight, aim, reload and swap.
    #[func]
    fn mind_carry(&self, calls: VarArray, values: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureBatch.mind_carry");
        let c: Vec<Variant> = calls.iter_shared().collect();
        let rows = c.as_chunks::<CARRY_STRIDE>().0;
        let mut out = Vec::with_capacity(rows.len() * MIND_ROW);
        for (f, &[delta, speed, bits]) in rows
            .iter()
            .zip(values.as_slice().as_chunks::<MIND_STRIDE>().0)
        {
            out.extend_from_slice(&match obj::<GSSimFigureMind>(f.first()) {
                Some(mind) => carry_on(
                    think(mind, f, delta, speed, bits),
                    obj::<GSSimCarryState>(f.get(3)).as_mut(),
                    delta,
                ),
                None => [0.0; MIND_ROW],
            });
        }
        PackedFloat64Array::from(out)
    }

    /// `GSSimLegs.restore_with` for each figure in [param calls], four entries a figure (legs,
    /// skeleton, turn limit, stride limit), in order. A figure with null legs is skipped.
    #[func]
    fn restore(&self, calls: VarArray) {
        crate::calls::hit("GSSimFigureBatch.restore");
        let c: Vec<Variant> = calls.iter_shared().collect();
        for f in c.as_chunks::<RESTORE_STRIDE>().0 {
            let Some(mut legs) = obj::<GSSimLegs>(f.first()) else {
                continue;
            };
            legs.bind_mut().restore_with(
                obj::<Skeleton3D>(f.get(1)),
                obj::<GSSimTurnLimit>(f.get(2)),
                obj::<GSSimTurnLimit>(f.get(3)),
            );
        }
    }

    /// `GSSimFigurePose.upper` for each figure in [param calls], eleven entries a figure (the pose
    /// object, then `upper`'s arguments), in order. Returns each call's grip (`Vector3.INF` for a
    /// figure with no pose object).
    #[func]
    fn upper(&self, calls: VarArray) -> PackedVector3Array {
        crate::calls::hit("GSSimFigureBatch.upper");
        let c: Vec<Variant> = calls.iter_shared().collect();
        let none = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut grips = PackedVector3Array::new();
        for f in c.as_chunks::<UPPER_STRIDE>().0 {
            let grip = match obj::<GSSimFigurePose>(f.first()) {
                Some(mut pose) => pose.bind_mut().upper(
                    obj::<Skeleton3D>(f.get(1)),
                    obj::<GSSimLegs>(f.get(2)),
                    val::<Transform3D>(f.get(3)),
                    val::<PackedFloat64Array>(f.get(4)),
                    val::<PackedFloat64Array>(f.get(5)),
                    val::<PackedInt32Array>(f.get(6)),
                    val::<PackedByteArray>(f.get(7)),
                    val::<PackedFloat64Array>(f.get(8)),
                    val::<PackedInt32Array>(f.get(9)),
                    val::<PackedInt32Array>(f.get(10)),
                ),
                None => none,
            };
            grips.push(grip);
        }
        grips
    }

    /// What follows [method upper] for each figure in [param calls], six entries a figure: its
    /// `GSSimSupportHand`, its `GSSimFingerEase`, the skeleton, the instance id of the carry's clip,
    /// the support arm's bones and the bones above it. [param values] has thirteen doubles a figure
    /// (the target, the pole and up in skeleton space; the reach, wrap and seat weights; bits: 1 the
    /// target is the grip, 2 no reach and 4 no seat without a finite grip, 8 the carry drew the arm)
    /// and [param grips] what [method upper] returned. Returns each grip after the ease and, in `w`,
    /// 1.0 if the ease turned the gun arm.
    #[func]
    fn hold(
        &self,
        calls: VarArray,
        values: PackedFloat64Array,
        grips: PackedVector3Array,
    ) -> PackedVector4Array {
        crate::calls::hit("GSSimFigureBatch.hold");
        let c: Vec<Variant> = calls.iter_shared().collect();
        let rows = values.as_slice().as_chunks::<VALUES>().0;
        let mut out = PackedVector4Array::new();
        for ((f, row), &grip) in c
            .as_chunks::<HOLD_STRIDE>()
            .0
            .iter()
            .zip(rows)
            .zip(grips.as_slice())
        {
            let held = row[VALUES - 1] as i64 & HELD != 0;
            // A figure that drew no arm has no answer from `upper`: its row carries its own grip.
            let grip = if held {
                grip
            } else {
                Vector3::new(row[0] as f32, row[1] as f32, row[2] as f32)
            };
            let mut skeleton = obj::<Skeleton3D>(f.get(2));
            if let (true, Some(mut hand), Some(skeleton)) =
                (held, obj::<GSSimSupportHand>(f.first()), &mut skeleton)
            {
                let bones = val::<PackedInt32Array>(f.get(4));
                let chain = val::<PackedInt32Array>(f.get(5));
                hand.bind_mut()
                    .run_swung(skeleton, bones.as_slice(), chain.as_slice(), row, grip);
            }
            out.push(match obj::<GSSimFingerEase>(f.get(1)) {
                Some(mut ease) => ease.bind_mut().ease(skeleton, held, val(f.get(3)), grip),
                None => Vector4::new(grip.x, grip.y, grip.z, 0.0),
            });
        }
        out
    }

    /// [method upper] and [method hold] at once for figures with a `GSSimFigureRig`: [param calls] is
    /// each one's rig and its skeleton-to-figure transform, [param rows] its `GSSimFigureRig.ROW`
    /// doubles. Returns `GSSimFigureRig.OUT` doubles a figure: the grip, the bits (1 the ease turned
    /// the gun arm, 2 the support hand was aimed) and the wrap's weight.
    #[func]
    pub(crate) fn rigs(&self, calls: VarArray, rows: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureBatch.rigs");
        let c: Vec<Variant> = calls.iter_shared().collect();
        let mut out: Vec<f64> = Vec::new();
        for (f, row) in c
            .as_chunks::<RIG_STRIDE>()
            .0
            .iter()
            .zip(rows.as_slice().as_chunks::<ROW>().0)
        {
            out.extend(match obj::<GSSimFigureRig>(f.first()) {
                Some(mut rig) => rig.bind_mut().run(val(f.get(1)), row),
                None => [0.0; OUT],
            });
        }
        PackedFloat64Array::from(out)
    }

    /// `GSSimLegs.lower` for each figure in [param calls], ten entries a figure (the legs object, then
    /// `lower`'s arguments), in order. Returns each call's `holding` as 1 or 0 (0 for no legs object).
    #[func]
    fn lower(&self, calls: VarArray) -> PackedByteArray {
        crate::calls::hit("GSSimFigureBatch.lower");
        let c: Vec<Variant> = calls.iter_shared().collect();
        let mut held = PackedByteArray::new();
        for f in c.as_chunks::<LOWER_STRIDE>().0 {
            let holding = match obj::<GSSimLegs>(f.first()) {
                Some(mut legs) => legs.bind_mut().lower(
                    obj::<Skeleton3D>(f.get(1)),
                    plane(f.get(2)),
                    val::<Vector3>(f.get(3)),
                    obj::<GSSimTurnLimit>(f.get(4)),
                    obj::<GSSimTurnLimit>(f.get(5)),
                    val::<Transform3D>(f.get(6)),
                    val::<Transform3D>(f.get(7)),
                    val::<PackedFloat32Array>(f.get(8)),
                    val::<PackedFloat64Array>(f.get(9)),
                ),
                None => false,
            };
            held.push(u8::from(holding));
        }
        held
    }
}

/// The figures a game poses one at a time this frame, kept for one [method GSSimFigureBatch.animate]. The script class
/// `GSHumanoidFigureBatch` extends it and names the driver.
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFigureQueue {
    figures: VarArray,
    speeds: Vec<f64>,
    deltas: Vec<f64>,
}

#[godot_api]
impl GSSimFigureQueue {
    /// Adds [param figure] to this frame's call.
    #[func]
    pub(crate) fn add(&mut self, figure: Variant, speed: f64, delta: f64) {
        crate::calls::hit("GSSimFigureQueue.add");
        self.figures.push(&figure);
        self.speeds.push(speed);
        self.deltas.push(delta);
    }

    /// How many figures wait for [method flush].
    #[func]
    fn queued(&self) -> i64 {
        crate::calls::hit("GSSimFigureQueue.queued");
        self.speeds.len() as i64
    }

    /// Animates every figure added since the last call and returns how many there were.
    #[func(gd_self)]
    pub(crate) fn flush(mut this: Gd<Self>) -> i64 {
        // Taken out first: a figure's own script may add to the queue again while it is drawn.
        let (figures, speeds, deltas) = {
            let mut queue = this.bind_mut();
            (
                std::mem::replace(&mut queue.figures, VarArray::new()),
                std::mem::take(&mut queue.speeds),
                std::mem::take(&mut queue.deltas),
            )
        };
        let count = speeds.len() as i64;
        if count == 0 {
            return 0;
        }
        if let Ok(driver) = this
            .upcast::<Object>()
            .get("_queue_driver")
            .try_to::<Gd<GSSimFigureBatch>>()
        {
            GSSimFigureBatch::animate(
                driver,
                figures.upcast_any_array(),
                PackedFloat64Array::from(speeds.as_slice()),
                PackedFloat64Array::from(deltas.as_slice()),
                count,
            );
        }
        count
    }
}
