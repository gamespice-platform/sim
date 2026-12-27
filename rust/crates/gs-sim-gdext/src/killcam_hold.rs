//! The hands of a replayed body put back on its gun: gs-player-char's `GSHumanoidFigure._solve_unheld`, which is the
//! specification, for [`crate::killcam_draw`]. A pose recorded with a hand off the gun (a body posed at a distance, or
//! unseen) is blended first, then the gun arm and the support hand are solved on it. Whatever the script still has to
//! measure or draws itself is refused before anything is written.

use godot::builtin::AnyDictionary;
use godot::classes::{AnimationPlayer, Node3D, Skeleton3D};
use godot::prelude::*;

use crate::clips::GSSimClipPlayer;
use crate::figure::GSSimFigurePose;
use crate::figure_crowd::{num, on, part};
use crate::figure_held::{carry_pitch, fore_end, space};
use crate::figure_rig::{GAME_GRIP, GIVEN, HANDED, NONE, Regrip, SHORT, TWO_HANDED};
use crate::figure_steps::GSSimFigureSteps;
use crate::killview_roster::names;
use crate::roster_tick::{field, put};
use crate::support_hand::GSSimSupportHand;

/// `GSHumanoidOwnView.THIRD`.
const THIRD: i64 = 0;
/// `GSHumanoidFigure.GRIP_FRESH_STEPS` and `CUP_REACH`, `GSHumanoidCarryPose.FREE_FROM`.
const FRESH_STEPS: i64 = 3;
const CUP_REACH: f32 = 0.15;
const FREE_FROM: f64 = 0.3;
/// The least weight a carry is drawn at.
const DRAWN: f64 = 0.001;
/// `GSHumanoidFigure.STRIDE_CLIPS`: the plain gaits, and the side steps' after their `left_` or `right_`.
const STRIDES: [&str; 6] = [
    "walk",
    "walk_gun",
    "run",
    "run_gun",
    "crouch_walk",
    "ual_sprint",
];
const SIDE_STRIDES: [&str; 6] = [
    "walk",
    "walk_gun",
    "run",
    "run_gun",
    "crouch_walk",
    "sprint",
];

names! {
    // The figure.
    carry, _own, _anim, _clips, _pose_n, _hold_n, _carry_n, clip, _overlay_weight, _support_packed, _support_chains,
    _strides, support_point, _support_local, support_node, support_node_offset, _step_native, _step_slot, _grip_stale,
    _grip_age, aim_pitch, _fold, _climb, _sprint, _speed, height, _model_basis, _model_origin, _frame_tf, _frame_tf_ok,
    _frame_tf_on, _wrap_w,
    // Its own view.
    mode, _shrunk,
    // Its carry and that one's style.
    _state, style, scripted, wall_pull, _native, _native_stale, _skeleton_id, _turns, aim, reload, swap, explicit,
    _chest, _bones_packed, _finger_keyed, _fingers, support_grip, _ease_due, defer_ease, two_handed, support,
    crouch_lift, pitch_up,
}

thread_local! {
    static NAMES: std::rc::Rc<Names> = std::rc::Rc::new(Names::new());
}

/// The gun arm's solve: its bones, the fingers its clip keys and `GSSimFigurePose.carry`'s short frame.
struct Arm {
    bones: PackedInt32Array,
    keyed: PackedByteArray,
    frame: PackedFloat64Array,
}

/// One body's hands, checked and ready to be solved.
pub(crate) struct Hold {
    figure: Gd<Object>,
    carry: Gd<Object>,
    pose: Gd<GSSimFigurePose>,
    /// None where an overlay has the arms.
    arm: Option<Arm>,
    regrip: Regrip,
    /// The drawn fore-end and the point on it.
    node: Option<(InstanceId, Vector3)>,
}

/// What the body of [param figure] needs once its unheld pose is blended: nothing inside for a death clip, none at
/// all when the script must draw it.
pub(crate) fn gather(figure: &Gd<Object>, skeleton: &Gd<Skeleton3D>) -> Option<Option<Hold>> {
    let n = NAMES.with(std::rc::Rc::clone);
    let clip: StringName = field(figure, &n.clip)?;
    if clip == "death" {
        return Some(None);
    }
    if clip == "swim" {
        return None;
    }
    Hold::of(&n, figure, skeleton, &clip).map(Some)
}

/// The entry of dictionary [param name] at [param key], a typed dictionary's too: read as a plain one it is none.
fn kept<T: FromGodot>(obj: &Gd<Object>, name: &StringName, key: &Variant) -> Option<T> {
    field::<AnyDictionary>(obj, name)?
        .get(key)?
        .try_to::<T>()
        .ok()
}

/// How far through its stride the clip plays, -1 for a clip with none.
fn phase(n: &Names, f: &Gd<Object>, clip: &StringName) -> Option<f64> {
    let named = clip.to_string();
    let side = named
        .strip_prefix("left_")
        .or_else(|| named.strip_prefix("right_"));
    let strides = side.map_or_else(
        || STRIDES.contains(&named.as_str()),
        |gait| SIDE_STRIDES.contains(&gait),
    );
    if !strides {
        return Some(-1.0);
    }
    let table: PackedFloat32Array = kept(f, &n._strides, &clip.to_variant())?;
    let clips: Gd<GSSimClipPlayer> = field(f, &n._clips)?;
    let at = clips.bind().stride_fraction(clip.clone(), table);
    Some(at)
}

/// Whether the foregrip handed over last still counts (`_handed`, for a finite one).
fn fresh(n: &Names, f: &Gd<Object>) -> Option<bool> {
    let slot: i32 = field(f, &n._step_slot)?;
    if slot >= 0 {
        let mut steps: Gd<GSSimFigureSteps> = field(f, &n._step_native)?;
        return Some(
            steps
                .bind_mut()
                .figure(slot)
                .is_some_and(|figure| figure.row.grip_fresh()),
        );
    }
    Some(!on(f, &n._grip_stale)? && field::<i64>(f, &n._grip_age)? <= FRESH_STEPS)
}

/// The arm of [param carry] drawn as `native_args` packs it.
fn arm(
    n: &Names,
    f: &Gd<Object>,
    carry: &Gd<Object>,
    style: &Gd<Object>,
    clip: &StringName,
    w: f64,
) -> Option<Arm> {
    let player: Gd<AnimationPlayer> = field(f, &n._anim)?;
    if !player.has_animation(clip) {
        return None;
    }
    let animation = player.get_animation(clip)?.to_variant();
    let bones: PackedInt32Array = kept(carry, &n._bones_packed, &animation)?;
    if bones.len() != 3 {
        return None;
    }
    let keyed = if carry.get(&n._fingers).booleanize() {
        kept(carry, &n._finger_keyed, &animation)?
    } else {
        PackedByteArray::new()
    };
    let climb = num(f, &n._climb)?;
    let pitch = carry_pitch(
        num(f, &n.aim_pitch)?,
        num(style, &n.crouch_lift)?,
        num(style, &n.pitch_up)?,
        num(f, &n._fold)?,
        climb,
    );
    let two = on(style, &n.two_handed)? && on(carry, &n.explicit)?;
    let two = two && num(carry, &n.swap)? < FREE_FROM;
    let frame = [
        w,
        num(f, &n._sprint)?.max(climb),
        phase(n, f, clip)?,
        pitch,
        num(f, &n.height)? / 1.8,
        num(f, &n._speed)?,
        f64::from(u8::from(two)),
    ];
    Some(Arm {
        bones,
        keyed,
        frame: PackedFloat64Array::from(&frame),
    })
}

/// Whether the native arm of [param carry] is told all it draws from, on this skeleton, and nothing else has a hand.
fn told(
    n: &Names,
    f: &Gd<Object>,
    carry: &Gd<Object>,
    pose: &Gd<GSSimFigurePose>,
    skeleton: &Gd<Skeleton3D>,
) -> Option<bool> {
    let own = part(f, &n._own)?;
    let arm = pose.instance_id();
    let ours = |obj: &Gd<Object>, name: &StringName| {
        part(obj, name).is_some_and(|native| native.instance_id() == arm)
    };
    Some(
        field::<i64>(&own, &n.mode)? == THIRD
            && !own.get(&n._shrunk).booleanize()
            && !on(carry, &n.scripted)?
            && num(carry, &n.wall_pull)? <= 0.0
            && part(carry, &n._state).is_some()
            && !on(carry, &n._native_stale)?
            && ours(carry, &n._native)
            && ours(f, &n._carry_n)
            && field::<i64>(carry, &n._skeleton_id)? == skeleton.instance_id().to_i64()
            && carry.get(&n._turns).booleanize()
            && field::<i64>(carry, &n._chest)? >= 0
            && num(carry, &n.swap)? == 0.0,
    )
}

impl Hold {
    fn of(n: &Names, f: &Gd<Object>, skeleton: &Gd<Skeleton3D>, clip: &StringName) -> Option<Self> {
        let carry = part(f, &n.carry)?;
        let style = part(&carry, &n.style)?;
        let pose: Gd<GSSimFigurePose> = field(f, &n._pose_n)?;
        let hand: Gd<GSSimSupportHand> = field(f, &n._hold_n)?;
        if !told(n, f, &carry, &pose, skeleton)? {
            return None;
        }
        let w = 1.0 - num(f, &n._overlay_weight)?.clamp(0.0, 1.0);
        let arm = if w > DRAWN {
            Some(arm(n, f, &carry, &style, clip, w)?)
        } else {
            None
        };
        let support: PackedInt32Array = kept(f, &n._support_packed, &clip.to_variant())?;
        let first = i64::from(support.get(0)?);
        let chain = kept(f, &n._support_chains, &first.to_variant())?;
        let two = on(&style, &n.two_handed)?;
        let reload = num(&carry, &n.reload)?;
        let given = field::<Vector3>(f, &n.support_point)?.is_finite();
        let short = two && field::<Vector3>(&style, &n.support)?.length() < CUP_REACH;
        if two && (given || short) && reload < 1.0 && !hand.bind().knows(skeleton) {
            return None;
        }
        let mut bits = 0;
        for (when, bit) in [
            (two, TWO_HANDED),
            (short, SHORT),
            (given, GIVEN),
            (given && fresh(n, f)?, HANDED),
        ] {
            bits |= if when { bit } else { 0 };
        }
        let drawn = if two && reload <= 0.0 {
            field::<Gd<Node3D>>(f, &n.support_node).map(|node| node.instance_id())
        } else {
            None
        };
        Some(Self {
            node: drawn.zip(field(f, &n.support_node_offset)),
            regrip: Regrip {
                pose: pose.clone(),
                hand,
                support,
                chain,
                bits,
                eases: [1.0, num(&carry, &n.aim)?, reload, 0.0],
            },
            figure: f.clone(),
            carry,
            pose,
            arm,
        })
    }

    /// Solves the hands on the pose just blended.
    pub(crate) fn draw(mut self, model: &Gd<Node3D>, skeleton: &Gd<Skeleton3D>) {
        let n = NAMES.with(std::rc::Rc::clone);
        let space = self.space(&n, model, skeleton);
        let due = if self.arm.is_some() { 2_i64 } else { 1 };
        let grip = self.arm.take().map_or(NONE, |arm| {
            self.pose.bind_mut().carry(
                Some(skeleton.clone()),
                arm.bones,
                arm.keyed,
                space,
                arm.frame,
            )
        });
        put(&mut self.carry, &n.defer_ease, true);
        put(&mut self.carry, &n.support_grip, grip);
        put(&mut self.carry, &n._ease_due, due);
        let target = match self.game_grip(&n, skeleton, grip) {
            Some(point) => {
                self.regrip.bits |= if point.is_finite() { GAME_GRIP } else { 0 };
                point
            }
            None => grip,
        };
        if target.is_finite()
            && let Some(wrap) = self.regrip.solve(skeleton, space, target, grip)
        {
            put(&mut self.figure, &n._wrap_w, wrap);
        }
    }

    /// Where the game has the other hand, none where it has it nowhere (`_support_target`).
    fn game_grip(&self, n: &Names, skeleton: &Gd<Skeleton3D>, grip: Vector3) -> Option<Vector3> {
        let end = self
            .node
            .and_then(|(node, offset)| fore_end(node, offset, skeleton))
            .map(|(point, bone)| match bone {
                Some(bone) => skeleton.get_bone_global_pose(bone) * point,
                None => point,
            })
            .filter(|point| point.is_finite());
        if end.is_some() || self.regrip.bits & HANDED == 0 {
            return end;
        }
        let local: Vector3 = field(&self.figure, &n._support_local)?;
        if local.is_finite() {
            return Some(local);
        }
        if !skeleton.is_inside_tree() {
            return Some(grip);
        }
        let point: Vector3 = field(&self.figure, &n.support_point)?;
        Some(skeleton.get_global_transform().affine_inverse() * point)
    }

    /// `_to_figure`, kept for the frame as the script keeps it.
    fn space(&mut self, n: &Names, model: &Gd<Node3D>, skeleton: &Gd<Skeleton3D>) -> Transform3D {
        let f = &mut self.figure;
        if on(f, &n._frame_tf_ok) == Some(true) {
            return field(f, &n._frame_tf).unwrap_or_default();
        }
        let base = Transform3D::new(
            field(f, &n._model_basis).unwrap_or_default(),
            field(f, &n._model_origin).unwrap_or_default(),
        );
        let out = space(base, model, skeleton);
        if on(f, &n._frame_tf_on) == Some(true) {
            put(f, &n._frame_tf, out);
            put(f, &n._frame_tf_ok, true);
        }
        out
    }
}
