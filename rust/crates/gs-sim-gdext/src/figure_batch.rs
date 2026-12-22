//! `GSSimFigureBatch`: one call per frame for a step's native bone work across every figure drawn.
//!
//! gs-player-char's `GSHumanoidFigure.animate_all` runs each figure's script up to a native call,
//! queues that call's arguments here, and makes the whole queue one call: [method mind] for what each
//! figure decides first (`GSSimFigureMind.step`), [method restore] for the
//! `GSSimLegs.restore_with` calls, [method upper] for the `GSSimFigurePose.upper` calls and
//! [method lower] for the `GSSimLegs.lower` calls. Each runs the same functions the single calls run,
//! one figure after another on this thread (a `Gd` cannot cross threads and the web build has none),
//! so the pose is the same; what it saves is the engine's dispatch of one call per figure.
//! Drawing only.

use godot::classes::Skeleton3D;
use godot::prelude::*;

use crate::figure::{GSSimFigurePose, GSSimLegs, GSSimTurnLimit};
use crate::figure_mind::{GSSimFigureMind, OUT_STRIDE};

/// Arguments per `restore_with` call in [method GSSimFigureBatch.restore]: legs, skeleton, turn, stride.
const RESTORE_STRIDE: usize = 4;
/// Arguments per `upper` call: the pose object, then `upper`'s ten.
const UPPER_STRIDE: usize = 11;
/// Arguments per `lower` call: the legs object, then `lower`'s nine.
const LOWER_STRIDE: usize = 10;
/// Entries per `mind` call: the mind, the motion dictionary, the transform; and its numbers: delta,
/// speed, bits.
const MIND_STRIDE: usize = 3;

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
    v.and_then(|v| v.try_to::<T>().ok()).unwrap_or_default()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureBatch {}

#[godot_api]
impl GSSimFigureBatch {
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
                Some(mut mind) => mind.bind_mut().run(
                    &val::<VarDictionary>(f.get(1)),
                    &val::<Transform3D>(f.get(2)),
                    delta,
                    speed,
                    bits as i64,
                ),
                None => [0.0; OUT_STRIDE],
            };
            out.extend_from_slice(&told);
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
