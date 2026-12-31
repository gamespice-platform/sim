//! `GSSimFigureRig`: one drawn figure's arms for a frame, from its aim to its eased fingers.
//!
//! gs-player-char binds a figure's own objects once per body and hands over a clip's bones, plan and
//! chain when they change. After that a frame is one row of numbers a figure
//! (`GSSimFigureBatch.rigs`): this decides whether the other hand holds the gun, where it goes and how
//! far (`GSHumanoidFigure._apply_upper`, `_fill_hold`, `_wrap_weight`), then runs
//! `GSSimFigurePose.upper`, `GSSimSupportHand` and `GSSimFingerEase` on it. Drawing only.

use godot::classes::Skeleton3D;
use godot::prelude::*;

use crate::carry_state::GSSimCarryState;
use crate::figure::{GSSimFigurePose, GSSimLegs};
use crate::finger_ease::GSSimFingerEase;
use crate::support_hand::{
    AT_GRIP, GSSimSupportHand, HELD as DREW, REACH_ON_GRIP, SEAT_ON_GRIP, VALUES,
};

/// Doubles in a figure's row: bits; pitch, drop, twist; up (3); the game's grip (3); the last solved
/// grip (3); the support weight; the carry's weight, sprint, phase, pitch, size and speed; and the
/// bone the game's grip is given in ([constant ON_BONE]).
pub(crate) const ROW: usize = 21;
/// Doubles a figure answers with: the grip (3), the bits and the wrap's weight.
pub(crate) const OUT: usize = 5;

/// The row's bits: the clip's aim plan applies, the legs turn, the carry draws the arm, the figure is
/// near enough for a support hand, and downed.
pub(crate) const AIM: i64 = 1;
pub(crate) const TWIST: i64 = 2;
pub(crate) const HELD: i64 = 4;
pub(crate) const RANGE: i64 = 8;
pub(crate) const DOWNED: i64 = 16;
/// The game gave the grip this tick, gave it by hand, or gave one at all.
pub(crate) const GAME_GRIP: i64 = 32;
pub(crate) const HANDED: i64 = 64;
pub(crate) const GIVEN: i64 = 128;
/// The style: two hands, set by the game, and a grip close enough to the gun hand to cup it.
pub(crate) const TWO_HANDED: i64 = 256;
pub(crate) const EXPLICIT: i64 = 512;
pub(crate) const SHORT: i64 = 1024;
/// The game's grip is a point on a bone, read before and after the arms move.
pub(crate) const ON_BONE: i64 = 2048;

/// The answer's bits.
pub(crate) const EASED: i64 = 1;
pub(crate) const SUPPORTED: i64 = 2;
/// The support arm was solved again after the ease moved the gun arm.
pub(crate) const RESOLVED: i64 = 4;

/// The swap share the other hand lets go at (`GSHumanoidCarryPose.FREE_FROM`).
const FREE_FROM: f64 = 0.3;
/// Where the support elbow points (`GSHumanoidFigure.SUPPORT_POLE`).
const SUPPORT_POLE: Vector3 = Vector3::new(-0.5, -1.0, 0.4);
pub(crate) const NONE: Vector3 = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);

/// The support elbow's pull in the skeleton's space, [param swing] of the stride further back.
fn support_pole(to_figure: &Transform3D, swing: f64) -> Vector3 {
    to_figure.basis.inverse() * (SUPPORT_POLE + Vector3::new(0.0, 0.0, swing as f32))
}

fn at(row: &[f64; ROW], i: usize) -> Vector3 {
    Vector3::new(row[i] as f32, row[i + 1] as f32, row[i + 2] as f32)
}

pub(crate) fn put(row: &mut [f64], i: usize, v: Vector3) {
    row[i] = f64::from(v.x);
    row[i + 1] = f64::from(v.y);
    row[i + 2] = f64::from(v.z);
}

/// How far the support hand goes to the gun, how far it closes round it and how far its palm seats.
#[derive(Clone, Copy, Default)]
struct Weights {
    reach: f64,
    wrap: f64,
    seat: f64,
}

/// [param support] is the figure's support weight and [param eases] the carry's weight, aim, reload
/// and swap.
fn weights(bits: i64, support: f64, eases: [f64; 4]) -> Weights {
    if bits & DOWNED != 0 || bits & TWO_HANDED == 0 {
        return Weights::default();
    }
    let given = bits & GIVEN != 0;
    let share = support.clamp(0.0, 1.0) * eases[0].clamp(0.0, 1.0);
    let loading = 1.0 - eases[2].clamp(0.0, 1.0);
    let swap = 1.0 - eases[3].clamp(0.0, 1.0);
    let reach = if bits & HANDED != 0 { 1.0 } else { loading };
    Weights {
        reach: share * reach * swap,
        wrap: if given { share * loading * swap } else { 0.0 },
        seat: if given || bits & SHORT != 0 {
            share * swap
        } else {
            0.0
        },
    }
}

/// What a clip brings: its arm, plan and support bones.
#[derive(Default)]
struct Clip {
    id: i64,
    arm: PackedInt32Array,
    keyed: PackedByteArray,
    plan: PackedFloat64Array,
    support: PackedInt32Array,
    chain: PackedInt32Array,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureRig {
    skeleton: Option<Gd<Skeleton3D>>,
    pub(crate) pose: Option<Gd<GSSimFigurePose>>,
    legs: Option<Gd<GSSimLegs>>,
    hand: Option<Gd<GSSimSupportHand>>,
    ease: Option<Gd<GSSimFingerEase>>,
    pub(crate) carry: Option<Gd<GSSimCarryState>>,
    clip: Clip,
}

impl GSSimFigureRig {
    pub(crate) fn run(&mut self, to_figure: Transform3D, row: &[f64; ROW]) -> [f64; OUT] {
        let bits = row[0] as i64;
        let mut out = [0.0; OUT];
        put(&mut out, 0, at(row, 10));
        let (Some(skeleton), Some(pose), Some(carry)) =
            (self.skeleton.clone(), &mut self.pose, &self.carry)
        else {
            return out;
        };
        if !skeleton.is_instance_valid() {
            return out;
        }
        let eases = carry.bind().eases();
        let held = bits & HELD != 0;
        let game = bits & GAME_GRIP != 0;
        let two = bits & TWO_HANDED != 0 && bits & EXPLICIT != 0;
        let holds = two && eases[3] < FREE_FROM;
        let grip_now = |skeleton: &Gd<Skeleton3D>| {
            let point = at(row, 7);
            if bits & ON_BONE != 0 {
                skeleton.get_bone_global_pose(row[20] as i32) * point
            } else {
                point
            }
        };

        // Where the support hand aims: the game's grip, the one the carry is about to solve, or nowhere.
        let letting_go = if two && eases[3] > 0.0 { eases[0] } else { 0.0 };
        let mut weight = row[13].max(letting_go);
        let mut target = NONE;
        let mut from_carry = false;
        if bits & RANGE != 0 {
            if held && !game && !holds {
                weight = 0.0;
            } else if weight > 0.0 {
                from_carry = held && !game;
                if game {
                    target = grip_now(&skeleton);
                }
            }
        }
        let supported = bits & RANGE != 0 && weight > 0.0 && (from_carry || target.is_finite());
        let supported = supported && !self.clip.support.is_empty();

        let swing = {
            let mut carry = carry.clone();
            let mut carry = carry.bind_mut();
            carry.swing_in(&to_figure);
            carry.swing()
        };
        let pole = support_pole(&to_figure, swing);
        let mut values = [0.0; 14];
        values[..6].copy_from_slice(&row[1..7]);
        put(&mut values, 6, target);
        put(&mut values, 9, pole);
        values[12] = weight;
        values[13] = f64::from(u8::from(from_carry));
        let frame = [
            row[14],
            row[15],
            row[16],
            row[17],
            row[18],
            row[19],
            f64::from(u8::from(holds)),
        ];
        let when = |on: bool, bones: &PackedInt32Array| {
            if on {
                bones.clone()
            } else {
                PackedInt32Array::new()
            }
        };
        let clip = &self.clip;
        let solved = pose.bind_mut().upper_on(
            Some(skeleton.clone()),
            self.legs.clone().filter(|_| bits & TWIST != 0),
            to_figure,
            if bits & AIM != 0 {
                clip.plan.clone()
            } else {
                PackedFloat64Array::new()
            },
            PackedFloat64Array::from(values),
            when(held, &clip.arm),
            if held {
                clip.keyed.clone()
            } else {
                PackedByteArray::new()
            },
            if held {
                PackedFloat64Array::from(frame)
            } else {
                PackedFloat64Array::new()
            },
            when(supported, &clip.support),
            when(supported, &clip.chain),
            (game && bits & ON_BONE != 0).then(|| (row[20] as i32, at(row, 7))),
        );

        let mut grip = at(row, 10);
        if held {
            grip = solved;
            let mut w = weights(bits, row[13], eases);
            if !supported {
                w.wrap = 0.0;
            }
            out[4] = w.wrap;
            let aim = if game { grip_now(&skeleton) } else { NONE };
            self.close(&skeleton, bits, w, aim, pole, grip);
        }

        let mut told = if supported { SUPPORTED } else { 0 };
        if let Some(ease) = &mut self.ease {
            let id = if held { self.clip.id } else { 0 };
            let eased = ease.bind_mut().ease(Some(skeleton.clone()), held, id, grip);
            if eased.w > 0.0 {
                told |= EASED;
                if grip.is_finite() {
                    grip = Vector3::new(eased.x, eased.y, eased.z);
                }
                let target = if game { grip_now(&skeleton) } else { grip };
                if held
                    && supported
                    && target.is_finite()
                    && let Some(wrap) =
                        self.again(&skeleton, row, eases, target, pole, weight, grip)
                {
                    out[4] = wrap;
                    told |= RESOLVED;
                }
            }
        }
        put(&mut out, 0, grip);
        out[3] = told as f64;
        out
    }

    /// The support hand stretched to [param aim] (the game's grip, not finite for the carry's own
    /// [param grip]) and closed round it.
    fn close(
        &mut self,
        skeleton: &Gd<Skeleton3D>,
        bits: i64,
        w: Weights,
        aim: Vector3,
        pole: Vector3,
        grip: Vector3,
    ) {
        let mut hold = [0.0; VALUES];
        let mut how = DREW;
        if bits & TWO_HANDED != 0 && bits & (DOWNED | GIVEN) == 0 {
            how |= REACH_ON_GRIP | SEAT_ON_GRIP;
        }
        if w.reach > 0.0 || w.seat > 0.0 || w.wrap > 0.0 {
            if bits & GAME_GRIP != 0 {
                put(&mut hold, 0, aim);
            } else {
                how |= AT_GRIP;
            }
            put(&mut hold, 3, pole);
            let up = skeleton.get_global_transform().basis.inverse() * Vector3::UP;
            put(&mut hold, 6, up);
        }
        hold[9] = w.reach;
        hold[10] = w.wrap;
        hold[11] = w.seat;
        hold[12] = how as f64;
        if let Some(hand) = &mut self.hand {
            hand.bind_mut().run(
                &mut skeleton.clone(),
                self.clip.support.as_slice(),
                self.clip.chain.as_slice(),
                &hold,
                grip,
            );
        }
    }

    /// `GSHumanoidFigure._apply_support` once the ease has moved the gun arm: the arm solved to
    /// [param target] and the hand closed again. The wrap's weight, or none for a cupped grip whose
    /// hand is not measured yet, which the script measures and draws.
    #[allow(clippy::too_many_arguments)]
    fn again(
        &mut self,
        skeleton: &Gd<Skeleton3D>,
        row: &[f64; ROW],
        eases: [f64; 4],
        target: Vector3,
        pole: Vector3,
        weight: f64,
        grip: Vector3,
    ) -> Option<f64> {
        let bits = row[0] as i64;
        let mut w = weights(bits, row[13], eases);
        if bits & GIVEN == 0 && bits & SHORT != 0 && grip.is_finite() {
            // A cupped grip closes at the weight a given one would.
            w.wrap = weights(bits | GIVEN, row[13], eases).wrap;
        }
        if w.wrap > 0.0 && !self.hand.as_ref()?.bind().knows(skeleton) {
            return None;
        }
        self.pose.as_mut()?.bind_mut().support_on(
            Some(skeleton.clone()),
            &self.clip.support,
            &self.clip.chain,
            target,
            pole,
            weight,
        );
        self.close(skeleton, bits, w, target, pole, grip);
        Some(w.wrap)
    }
}

/// What solves a replayed pose's support arm again when its hands were off the gun (`_solve_unheld`): the figure's
/// native parts, its clip's support bones and chain, the row's bits and the carry's eases.
pub(crate) struct Regrip {
    pub pose: Gd<GSSimFigurePose>,
    pub hand: Gd<GSSimSupportHand>,
    pub support: PackedInt32Array,
    pub chain: PackedInt32Array,
    pub bits: i64,
    pub eases: [f64; 4],
}

impl Regrip {
    /// The arm solved to [param target] with the hand closed on [param grip], and the wrap's weight.
    pub(crate) fn solve(
        self,
        skeleton: &Gd<Skeleton3D>,
        space: Transform3D,
        target: Vector3,
        grip: Vector3,
    ) -> Option<f64> {
        let pole = support_pole(&space, self.pose.bind().elbow_swing());
        let mut rig = GSSimFigureRig {
            skeleton: None,
            pose: Some(self.pose),
            legs: None,
            hand: Some(self.hand),
            ease: None,
            carry: None,
            clip: Clip {
                support: self.support,
                chain: self.chain,
                ..Clip::default()
            },
        };
        let mut row = [0.0; ROW];
        row[0] = self.bits as f64;
        row[13] = 1.0;
        rig.again(skeleton, &row, self.eases, target, pole, 1.0, grip)
    }
}

#[godot_api]
impl GSSimFigureRig {
    /// Doubles a figure's row holds, and doubles it answers with.
    #[constant]
    const ROW: i64 = ROW as i64;
    #[constant]
    const OUT: i64 = OUT as i64;

    /// The figure's own objects, once per body. Drops the clip handed over before.
    #[func]
    pub(crate) fn bind_to(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        pose: Option<Gd<GSSimFigurePose>>,
        legs: Option<Gd<GSSimLegs>>,
        hand: Option<Gd<GSSimSupportHand>>,
        ease: Option<Gd<GSSimFingerEase>>,
        carry: Option<Gd<GSSimCarryState>>,
    ) {
        crate::calls::hit("GSSimFigureRig.bind_to");
        self.skeleton = skeleton;
        self.pose = pose;
        self.legs = legs;
        self.hand = hand;
        self.ease = ease;
        self.carry = carry;
        self.clip = Clip::default();
    }

    /// The clip drawn from now on: its instance id, the carry's arm bones and which fingers it keys, its
    /// aim plan, the support arm's bones and the bones above them. Told again only when one changes.
    #[func]
    pub(crate) fn clip(
        &mut self,
        id: i64,
        arm: PackedInt32Array,
        keyed: PackedByteArray,
        plan: PackedFloat64Array,
        support: PackedInt32Array,
        chain: PackedInt32Array,
    ) {
        crate::calls::hit("GSSimFigureRig.clip");
        self.clip = Clip {
            id,
            arm,
            keyed,
            plan,
            support,
            chain,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reload_frees_the_hand_unless_the_game_hands_it_a_grip() {
        let eases = [1.0, 0.0, 1.0, 0.0];
        let own = weights(TWO_HANDED, 1.0, eases);
        assert_eq!((own.reach, own.wrap, own.seat), (0.0, 0.0, 0.0));
        let handed = weights(TWO_HANDED | GIVEN | HANDED, 1.0, eases);
        assert_eq!((handed.reach, handed.wrap, handed.seat), (1.0, 0.0, 1.0));
    }

    #[test]
    fn a_downed_or_one_handed_figure_has_no_support_hand() {
        let eases = [1.0, 0.0, 0.0, 0.0];
        for bits in [GIVEN | HANDED, TWO_HANDED | DOWNED | GIVEN] {
            let w = weights(bits, 1.0, eases);
            assert_eq!((w.reach, w.wrap, w.seat), (0.0, 0.0, 0.0));
        }
    }
}
