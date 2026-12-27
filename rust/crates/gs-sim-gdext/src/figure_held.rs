//! What a figure holds, kept in its slot: the arm rig's own binding, the carry style's numbers and the
//! drawn fore-end, told when they change. [`GSSimFigureSteps::rigs`] then works out each figure's rig
//! row from what the mind decided this frame, the carry's clocks and fifteen numbers from the script.

use godot::classes::{BoneAttachment3D, Skeleton3D};
use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_math::Xform;

use crate::clips::GSSimClipPlayer;
use crate::figure::xf;
use crate::figure_batch::MIND_ROW;
use crate::figure_rig::{self as rig, GSSimFigureRig, NONE, OUT, ROW, put};
use crate::figure_steps::{Bones, Figure, GSSimFigureSteps};
use crate::world_hold::{gt, xf as world};

/// A figure's numbers in one frame: slot, flags, aim pitch, legs twist, up, overlay weight, speed,
/// the grip solved last and the game's grip in the skeleton's space.
pub(crate) const FRAME: usize = 15;
/// The rig's own answer, then whether the carry was drawn.
pub(crate) const TOLD: usize = OUT + 1;
/// The answer of a figure with no live body or hold.
pub(crate) const UNDRAWN: [f64; TOLD] =
    [f64::INFINITY, f64::INFINITY, f64::INFINITY, 0.0, 0.0, 0.0];

/// What the script told of the hold.
const TWO_HANDED: i64 = 1;
const SHORT: i64 = 2;
const HAS_PLAN: i64 = 4;
const HAS_ARM: i64 = 8;

/// What the script says of this frame.
pub(crate) const SEEN: i64 = 1;
pub(crate) const NEAR: i64 = 2;
pub(crate) const IN_RANGE: i64 = 4;
const DOWNED: i64 = 8;
pub(crate) const AIMS: i64 = 16;
pub(crate) const EXPLICIT: i64 = 32;
pub(crate) const GIVEN: i64 = 64;
pub(crate) const TWISTED: i64 = 128;

/// The weight a carry is drawn from, and the engine's own `is_zero_approx`.
const DRAWN: f64 = 0.001;
const EPSILON: f64 = 0.00001;
/// Radians the chest drops at a full sprint with nothing carried.
const SPRINT_DROP: f64 = 0.6;

/// What the mind eased this frame, for the rows made from it.
#[derive(Default, Clone, Copy)]
pub(crate) struct Mood {
    fold: f64,
    sprint: f64,
    climb: f64,
    support: f64,
}

impl Mood {
    pub(crate) fn of(told: &[f64; MIND_ROW]) -> Self {
        Self {
            fold: told[3],
            sprint: told[4],
            climb: told[5],
            support: told[6],
        }
    }
}

pub(crate) struct Held {
    pub(crate) rig: Gd<GSSimFigureRig>,
    flags: i64,
    lift: f64,
    pitch_up: f64,
    size: f64,
    pub(crate) base: Transform3D,
    clips: Option<Gd<GSSimClipPlayer>>,
    clip: StringName,
    stride: PackedFloat32Array,
    node: Option<InstanceId>,
    offset: Vector3,
}

impl Held {
    /// Whether the script told the arm a carry is drawn with.
    pub(crate) fn has_arm(&self) -> bool {
        self.flags & HAS_ARM != 0
    }
}

impl Held {
    /// How far the carried gun looks up, as the script's `_carry_pitch`.
    fn pitch(&self, aim: f64, mood: &Mood) -> f64 {
        carry_pitch(aim, self.lift, self.pitch_up, mood.fold, mood.climb)
    }

    fn phase(&self) -> f64 {
        self.clips.as_ref().map_or(-1.0, |clips| {
            clips
                .bind()
                .stride_fraction(self.clip.clone(), self.stride.clone())
        })
    }

    /// [`fore_end`] of the node this figure's gun was told.
    fn fore_end(&self, skeleton: &Gd<Skeleton3D>) -> Option<(Vector3, Option<i32>)> {
        fore_end(self.node?, self.offset, skeleton)
    }
}

fn place(by: &Xform, v: Vector3) -> Vector3 {
    let out = by.xform(crate::figure::v3(v));
    Vector3::new(out.x, out.y, out.z)
}

/// The drawn fore-end in the skeleton's space, or on the bone it hangs from.
pub(crate) fn fore_end(
    node: InstanceId,
    offset: Vector3,
    skeleton: &Gd<Skeleton3D>,
) -> Option<(Vector3, Option<i32>)> {
    let node = Gd::<Node3D>::try_from_instance_id(node).ok()?;
    if !node.is_visible_in_tree() {
        return None;
    }
    let bones = skeleton.instance_id();
    let mut rel = Xform::IDENTITY;
    let mut walk = Some(node.clone().upcast::<Node>());
    while let Some(step) = walk {
        if step.instance_id() == bones {
            break;
        }
        let parent = step.get_parent();
        let step = match step.try_cast::<BoneAttachment3D>() {
            Ok(hung) => {
                let bone = hung.get_bone_idx();
                let ours = parent.as_ref().is_some_and(|p| p.instance_id() == bones);
                if bone >= 0 && ours {
                    return Some((place(&rel, offset), Some(bone)));
                }
                break;
            }
            Err(step) => step,
        };
        if let Ok(step) = step.try_cast::<Node3D>() {
            rel = xf(&step.get_transform()).mul(&rel);
        }
        walk = parent;
    }
    if !skeleton.is_inside_tree() || !node.is_inside_tree() {
        return None;
    }
    let at = place(&xf(&node.get_global_transform()), offset);
    let from = xf(&skeleton.get_global_transform()).affine_inverse();
    Some((place(&from, at), None))
}

/// `_carry_pitch`: the look up to the style's cap, raised by a crouch's lift, none of it on a ladder.
pub(crate) fn carry_pitch(aim: f64, lift: f64, pitch_up: f64, fold: f64, climb: f64) -> f64 {
    let look = if pitch_up <= 0.0 {
        aim
    } else {
        aim.min(pitch_up.to_radians())
    };
    let raised = if lift <= 0.0 {
        look
    } else {
        look + lift.to_radians() * fold.clamp(-1.0, 1.0)
    };
    raised * (1.0 - climb)
}

/// The skeleton's space in the figure's, as the script's `_to_figure`.
pub(crate) fn to_figure(
    base: Transform3D,
    bones: &Bones,
    skeleton: &Gd<Skeleton3D>,
) -> Option<Transform3D> {
    let model = Gd::<Node3D>::try_from_instance_id(bones.model).ok()?;
    Some(space(base, &model, skeleton))
}

/// [`to_figure`] of a model at hand.
pub(crate) fn space(
    base: Transform3D,
    model: &Gd<Node3D>,
    skeleton: &Gd<Skeleton3D>,
) -> Transform3D {
    let mut inner = Xform::IDENTITY;
    if model.is_inside_tree() {
        let stands = xf(&model.get_global_transform());
        if f64::from(gs_sim_math::determinant(&stands.rows)).abs() > 1e-9 {
            inner = stands
                .affine_inverse()
                .mul(&xf(&skeleton.get_global_transform()));
        }
    }
    gt(world(base).mul(&inner))
}

/// One figure's arms from its frame, or none without a live body and hold.
pub(crate) fn draw(figure: &mut Figure, frame: &[f64; FRAME]) -> Option<[f64; TOLD]> {
    let mood = figure.mood;
    let fresh = figure.row.grip_fresh();
    let bones = figure.bones.as_ref()?;
    let skeleton = bones.skeleton()?;
    let held = figure.held.as_mut()?;
    let now = frame[1] as i64;
    let on = |bit: i64| now & bit != 0;
    let is = |bit: i64| held.flags & bit != 0;
    let [weight, _, reload, _] = held
        .rig
        .bind()
        .carry
        .as_ref()
        .map_or([0.0; 4], |carry| carry.bind().eases());
    let drawn = weight * (1.0 - frame[7].clamp(0.0, 1.0));
    let near = on(SEEN) && on(NEAR);
    let carried = near && is(HAS_ARM) && drawn > DRAWN;
    let blend = mood.sprint * (1.0 - weight);
    let aim = frame[2];

    let mut bits = 0;
    let mut put_bit = |when: bool, bit: i64| {
        if when {
            bits |= bit;
        }
    };
    let still = aim.abs() < EPSILON && blend <= 0.0;
    put_bit(
        on(SEEN) && is(HAS_PLAN) && on(AIMS) && !on(DOWNED) && !still,
        rig::AIM,
    );
    put_bit(on(TWISTED), rig::TWIST);
    put_bit(carried, rig::HELD);
    put_bit(on(DOWNED), rig::DOWNED);
    let ranged = !on(DOWNED) && on(SEEN) && on(IN_RANGE);
    put_bit(ranged, rig::RANGE);
    put_bit(is(TWO_HANDED), rig::TWO_HANDED);
    put_bit(is(TWO_HANDED) && is(SHORT), rig::SHORT);
    put_bit(on(EXPLICIT), rig::EXPLICIT);

    let mut row = [0.0; ROW];
    if carried || ranged {
        let handed = on(GIVEN) && fresh;
        put_bit(on(GIVEN), rig::GIVEN);
        put_bit(handed, rig::HANDED);
        let mut point = NONE;
        if reload <= 0.0
            && is(TWO_HANDED)
            && let Some((end, bone)) = held.fore_end(&skeleton)
            && end.is_finite()
        {
            point = end;
            if let Some(bone) = bone {
                put_bit(true, rig::ON_BONE);
                row[20] = f64::from(bone);
            }
        }
        if !point.is_finite() && handed {
            point = Vector3::new(frame[12] as f32, frame[13] as f32, frame[14] as f32);
        }
        put_bit(point.is_finite(), rig::GAME_GRIP);
        put(&mut row, 7, point);
    }
    row[0] = bits as f64;
    row[1] = aim;
    row[2] = -SPRINT_DROP * blend;
    row[3..7].copy_from_slice(&frame[3..7]);
    if near {
        put(&mut row, 10, NONE);
    } else {
        row[10..13].copy_from_slice(&frame[9..12]);
    }
    row[13] = mood.support;
    if carried {
        row[14] = drawn;
        row[15] = mood.sprint.max(mood.climb);
        row[16] = held.phase();
        row[17] = held.pitch(aim, &mood);
        row[18] = held.size;
        row[19] = frame[8];
    }
    let space = to_figure(held.base, bones, &skeleton)?;
    let mut out = [0.0; TOLD];
    out[..OUT].copy_from_slice(&held.rig.bind_mut().run(space, &row));
    out[OUT] = f64::from(u8::from(carried));
    Some(out)
}

impl GSSimFigureSteps {
    /// A slot's figure, or none for a slot never handed out.
    pub(crate) fn figure(&mut self, slot: i32) -> Option<&mut Figure> {
        self.figures.get_mut(usize::try_from(slot).ok()?)
    }

    /// The body bound to a slot.
    pub(crate) fn bones(&mut self, slot: i32) -> Option<&mut Bones> {
        self.figure(slot)?.bones.as_mut()
    }
}

#[godot_api(secondary)]
impl GSSimFigureSteps {
    /// Leaves a slot what its figure holds until something of it changes: its bound [param rig] (null
    /// lets go), the hold's flags, [param values] (`crouch_lift` and `pitch_up` in degrees, the size),
    /// the model's own transform, the clip player with the clip and its stride table (no player for a
    /// clip without strides), and the drawn fore-end. False when the slot has no body to hold it.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn hold_rig(
        &mut self,
        slot: i32,
        rig: Option<Gd<GSSimFigureRig>>,
        flags: i64,
        values: PackedFloat64Array,
        base: Transform3D,
        clips: Option<Gd<GSSimClipPlayer>>,
        clip: StringName,
        stride: PackedFloat32Array,
        node: Option<Gd<Node3D>>,
        offset: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimFigureSteps.hold_rig");
        let Some(figure) = self.figure(slot) else {
            return false;
        };
        figure.held = None;
        let (Some(rig), &[lift, pitch_up, size]) = (rig, values.as_slice()) else {
            return false;
        };
        if figure.bones.is_none() {
            return false;
        }
        figure.held = Some(Held {
            rig,
            flags,
            lift,
            pitch_up,
            size,
            base,
            clips,
            clip,
            stride,
            node: node.map(|n| n.instance_id()),
            offset,
        });
        true
    }

    /// Draws the arms of every figure in [param rows] (`FRAME` numbers each) from what its slot keeps,
    /// and answers `TOLD` numbers each: the rig's own answer, then whether the carry was drawn.
    #[func]
    fn rigs(&mut self, rows: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureSteps.rigs");
        let frames = rows.as_slice().as_chunks::<FRAME>().0;
        let mut out = Vec::with_capacity(frames.len() * TOLD);
        for frame in frames {
            let told = self
                .figure(frame[0] as i32)
                .and_then(|figure| draw(figure, frame));
            out.extend_from_slice(&told.unwrap_or(UNDRAWN));
        }
        PackedFloat64Array::from(out)
    }
}
