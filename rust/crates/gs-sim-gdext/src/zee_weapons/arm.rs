//! `GSSimZeeArm`: one rigged first-person arm of the Zee pack, measured once at its rest pose and posed whole each
//! frame: two-bone reach from the shoulder to the wrist, the hand turned onto its grip, every finger curled round it.
//!
//! The flex axis is derived, not read from the file: a finger bends about its direction across the palm's normal in the
//! rest pose, because a bone's own axes depend on how the exporter rolled it.

use std::f32::consts::{PI, TAU};

use godot::classes::{Node3D, RefCounted, Skeleton3D};
use godot::prelude::*;

/// The palm's thickness past the grip's surface, how far it sits toward the wrist, and a finger's half thickness.
const PALM_DEPTH: f32 = 0.022;
const PALM_BACK: f32 = 0.012;
const FINGER_THICKNESS: f32 = 0.011;
/// Each finger segment past the first is drawn this much thinner than the file's.
const TAPER: f32 = 0.88;
/// The most a joint folds, in radians, and each joint's share of it: fingers, then thumb.
const MAX_CURL: f32 = 1.65;
const FINGER_SHARE: [f32; 3] = [1.0, 0.95, 0.8];
const THUMB_SHARE: [f32; 3] = [0.55, 0.8, 0.8];
/// The forearm is drawn this much larger than the file's, and the hand put back to its size.
const FOREARM_SCALE: f32 = 1.3;
/// How far the shoulder-to-wrist span may use of the arm's length before the arm is scaled up.
const MAX_STRETCH: f32 = 0.96;
const FINGERS: [&str; 4] = ["index", "middle", "ring", "pinky"];

/// A bone at its rest: global turn and place, local turn, the direction toward its child and the length to it.
#[derive(Clone, Copy)]
struct Rest {
    global: Basis,
    origin: Vector3,
    local: Quaternion,
    along: Vector3,
    length: f32,
}

struct Measured {
    skeleton: Gd<Skeleton3D>,
    bones: Vec<Rest>,
    upper: usize,
    fore: usize,
    hand: usize,
    fingers: [[usize; 3]; 4],
    thumb: [usize; 3],
    upper_length: f32,
    fore_length: f32,
    /// Columns: finger direction, palm normal, little-finger side.
    hand_frame: Basis,
    /// The palm's centre from the wrist, at rest.
    palm: Vector3,
}

/// Where and how an arm holds something, in its parent's space.
pub(super) struct Hold {
    /// Y along what is held, Z the way the forearm leaves, X the back of the hand (negated for a left hand).
    pub frame: Basis,
    pub hand: Vector3,
    pub shoulder: Vector3,
    /// The grip's radius, the hand's scale, and how far open the fingers stay (0 closed round the grip, 1 flat).
    pub radius: f32,
    pub size: f32,
    pub open: f32,
    /// Which side the elbow goes to: 1 right, -1 left.
    pub outward: f32,
}

/// The engine's `get_rotation_quaternion`: the turn alone, a mirrored basis put the right way round first.
fn turn_of(basis: Basis) -> Quaternion {
    let turn = basis.orthonormalized();
    if turn.determinant() < 0.0 {
        Basis::from_cols(-turn.col_a(), -turn.col_b(), -turn.col_c()).get_quaternion()
    } else {
        turn.get_quaternion()
    }
}

/// The shortest rotation taking one direction onto another.
fn swing(from: Vector3, to: Vector3) -> Quaternion {
    let dot = from.dot(to).clamp(-1.0, 1.0);
    if dot > 0.99999 || from == Vector3::ZERO || to == Vector3::ZERO {
        return Quaternion::new(0.0, 0.0, 0.0, 1.0);
    }
    if dot < -0.99999 {
        let mut any = from.cross(Vector3::UP);
        if any.length() < 0.01 {
            any = from.cross(Vector3::RIGHT);
        }
        return Quaternion::from_axis_angle(any.normalized(), PI);
    }
    Quaternion::from_axis_angle(from.cross(to).normalized(), dot.acos())
}

/// The elbow of a two-bone reach of `span` metres along `toward`, bent to `pole`'s side.
fn elbow_offset(upper: f32, fore: f32, span: f32, toward: Vector3, pole: Vector3) -> Vector3 {
    let cos = ((upper * upper + span * span - fore * fore) / (2.0 * upper * span)).clamp(-1.0, 1.0);
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    toward * (upper * cos) + pole * (upper * sin)
}

fn bone(skeleton: &Gd<Skeleton3D>, name: &str) -> Option<usize> {
    usize::try_from(skeleton.find_bone(name)).ok()
}

/// The bone a chain's direction points to. The hand has the palm bones and the thumb as children; its own direction is
/// toward the middle finger's palm bone.
fn child_of(skeleton: &Gd<Skeleton3D>, at: usize, hand: usize, palm: usize) -> Option<usize> {
    let first = *skeleton.get_bone_children(at as i32).as_slice().first()?;
    if at == hand {
        return Some(palm);
    }
    usize::try_from(first).ok()
}

impl Measured {
    fn of(skeleton: Gd<Skeleton3D>) -> Option<Self> {
        let upper = bone(&skeleton, "upper_arm")?;
        let fore = bone(&skeleton, "forearm")?;
        let hand = bone(&skeleton, "hand")?;
        let mut fingers = [[0; 3]; 4];
        for (finger, chain) in FINGERS.iter().zip(&mut fingers) {
            for (j, joint) in chain.iter_mut().enumerate() {
                *joint = bone(&skeleton, &format!("f_{finger}_{}", j + 1))?;
            }
        }
        let mut thumb = [0; 3];
        for (j, joint) in thumb.iter_mut().enumerate() {
            *joint = bone(&skeleton, &format!("thumb_{}", j + 1))?;
        }
        let palm_middle = bone(&skeleton, "palm_middle")?;
        let palm_index = bone(&skeleton, "palm_index")?;
        let palm_pinky = bone(&skeleton, "palm_pinky")?;

        let count = usize::try_from(skeleton.get_bone_count()).ok()?;
        let origins: Vec<Vector3> = (0..count)
            .map(|i| skeleton.get_bone_global_rest(i as i32).origin)
            .collect();
        let mut bones: Vec<Rest> = Vec::with_capacity(count);
        for i in 0..count {
            // Bones are listed parents first.
            let parent = usize::try_from(skeleton.get_bone_parent(i as i32))
                .ok()
                .and_then(|p| bones.get(p))
                .copied();
            let (along, length) = match child_of(&skeleton, i, hand, palm_middle) {
                Some(next) => {
                    let to = origins[next] - origins[i];
                    (to.normalized_or_zero(), to.length())
                }
                None => (
                    parent.map_or(Vector3::UP, |p| p.along),
                    parent.map_or(0.03, |p| p.length) * 0.8,
                ),
            };
            bones.push(Rest {
                global: skeleton.get_bone_global_rest(i as i32).basis.orthonormalized(),
                origin: origins[i],
                local: turn_of(skeleton.get_bone_rest(i as i32).basis),
                along,
                length,
            });
        }

        let at = |i: usize| bones[i].origin;
        let ahead = (at(fingers[1][2]) - at(hand)).normalized_or_zero();
        let across = at(palm_pinky) - at(palm_index);
        let side = (across - ahead * across.dot(ahead)).normalized_or_zero();
        let normal = ahead.cross(side).normalized_or_zero();
        Some(Self {
            upper_length: at(fore).distance_to(at(upper)),
            fore_length: at(hand).distance_to(at(fore)) * FOREARM_SCALE,
            hand_frame: Basis::from_cols(ahead, normal, side),
            palm: (at(hand) + at(palm_middle)) * 0.5 - at(hand),
            skeleton,
            bones,
            upper,
            fore,
            hand,
            fingers,
            thumb,
        })
    }

    fn pose(&mut self, arm: &mut Gd<Node3D>, hold: &Hold) {
        let reach = self.upper_length + self.fore_length;
        let s = hold
            .size
            .max(hold.hand.distance_to(hold.shoulder) / (MAX_STRETCH * reach * 0.94))
            .max(0.05);
        let placed = Transform3D::new(
            Basis::from_cols(hold.frame.col_a() * s, hold.frame.col_b() * s, hold.frame.col_c() * s),
            hold.hand,
        );
        arm.set_transform(placed);

        // Everything below is in the arm's own frame: metres in the file, the grip frame scaled.
        let inverse = placed.affine_inverse();
        let palm_at = Vector3::new(hold.radius + PALM_DEPTH, 0.0, PALM_BACK) / s;
        // Fingers away from the shoulder, the palm facing the grip, the little finger toward -Y.
        let target = Basis::from_cols(Vector3::FORWARD, Vector3::LEFT, Vector3::DOWN);
        let turn = target * self.hand_frame.inverse();
        let wrist = palm_at - turn * self.palm;
        let shoulder = inverse * hold.shoulder;

        // The elbow bent down and out.
        let to_wrist = wrist - shoulder;
        let span = to_wrist.length().clamp(0.001, reach * MAX_STRETCH);
        let toward = if to_wrist.length() > 0.0001 {
            to_wrist.normalized()
        } else {
            Vector3::FORWARD
        };
        let pole = inverse.basis * Vector3::new(0.45 * hold.outward, -1.0, 0.45);
        let pole = pole - toward * pole.dot(toward);
        let pole = if pole.length() > 0.0001 {
            pole.normalized()
        } else {
            toward.cross(Vector3::RIGHT).normalized_or_zero()
        };
        let elbow = shoulder + elbow_offset(self.upper_length, self.fore_length, span, toward, pole);
        let along = (shoulder + toward * span - elbow).normalized_or_zero();

        let (upper, fore, hand) = (self.bones[self.upper], self.bones[self.fore], self.bones[self.hand]);
        let upper_turn =
            Basis::from_quaternion(swing(upper.along, (elbow - shoulder).normalized_or_zero())) * upper.global;
        let mut fore_turn = Basis::from_quaternion(swing(fore.along, along)) * fore.global;
        let hand_turn = turn * hand.global;

        // Carry the hand's roll up the forearm, so the wrist does not wring the skin.
        let rest = fore.global.inverse() * hand.global;
        let deviation = turn_of(fore_turn.inverse() * hand_turn * rest.inverse());
        let axis = fore.global.inverse() * fore.along;
        let mut twist = 2.0
            * Vector3::new(deviation.x, deviation.y, deviation.z)
                .dot(axis)
                .atan2(deviation.w);
        if twist > PI {
            twist -= TAU;
        } else if twist < -PI {
            twist += TAU;
        }
        if along != Vector3::ZERO {
            fore_turn = Basis::from_axis_angle(along, twist * 0.7) * fore_turn;
        }

        let (upper, fore, hand) = (self.upper as i32, self.fore as i32, self.hand as i32);
        let skeleton = &mut self.skeleton;
        skeleton.set_bone_pose_position(upper, shoulder);
        skeleton.set_bone_pose_rotation(upper, turn_of(upper_turn));
        skeleton.set_bone_pose_rotation(fore, turn_of(upper_turn.inverse() * fore_turn));
        skeleton.set_bone_pose_rotation(hand, turn_of(fore_turn.inverse() * hand_turn));
        skeleton.set_bone_pose_scale(fore, Vector3::splat(FOREARM_SCALE));
        skeleton.set_bone_pose_scale(hand, Vector3::splat(1.0 / FOREARM_SCALE));
        self.curl(((hold.radius + FINGER_THICKNESS) / s).clamp(0.004, 0.2), hold.open);
    }

    /// The fingers' and the thumb's joints for a wrap radius, in the file's units. A segment bends by its own length over
    /// the radius; the knuckle takes the most and the tip the least, as a real finger round a handle does.
    fn curl(&mut self, radius: f32, open: f32) {
        let closed = 1.0 - open.clamp(0.0, 1.0);
        let normal = self.hand_frame.col_b();
        let flex = self.hand_frame.col_a().cross(normal).normalized_or_zero();
        for chain in self.fingers {
            for (j, joint) in chain.into_iter().enumerate() {
                self.bend(joint, j, flex, radius, FINGER_SHARE[j] * closed);
            }
        }
        // The thumb closes across: toward the palm and a little over the fingers.
        let over = (normal + self.hand_frame.col_c() * 0.35).normalized_or_zero();
        for (j, joint) in self.thumb.into_iter().enumerate() {
            let flex = self.bones[joint].along.cross(over).normalized_or_zero();
            self.bend(joint, j, flex, radius, THUMB_SHARE[j] * closed);
        }
    }

    /// Bends joint `j` of a finger about a rest axis, and thins it while its child stays where it was, so the finger
    /// narrows toward the tip without shortening.
    fn bend(&mut self, at: usize, j: usize, flex: Vector3, radius: f32, share: f32) {
        let rest = self.bones[at];
        let axis = (rest.global.inverse() * flex).normalized_or_zero();
        let bent = if axis == Vector3::ZERO {
            rest.local
        } else {
            let angle = (rest.length / radius).clamp(0.0, MAX_CURL) * share;
            rest.local * Quaternion::from_axis_angle(axis, angle)
        };
        let bone = at as i32;
        self.skeleton.set_bone_pose_rotation(bone, bent);
        self.skeleton
            .set_bone_pose_scale(bone, Vector3::splat(if j == 0 { 1.0 } else { TAPER }));
        if j > 0 {
            let home = self.skeleton.get_bone_rest(bone).origin;
            self.skeleton
                .set_bone_pose_position(bone, home / if j == 2 { TAPER } else { 1.0 });
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZeeArm {
    measured: Option<Measured>,
}

#[godot_api]
impl GSSimZeeArm {
    /// Measures the arm at its rest pose. False when a bone the arm needs is missing.
    #[func]
    fn measure(&mut self, skeleton: Gd<Skeleton3D>) -> bool {
        crate::calls::hit("GSSimZeeArm.measure");
        self.measured = Measured::of(skeleton);
        self.measured.is_some()
    }

    /// The arm's length from shoulder to wrist, in the file's metres.
    #[func]
    fn reach_length(&self) -> f64 {
        crate::calls::hit("GSSimZeeArm.reach_length");
        self.measured
            .as_ref()
            .map_or(0.0, |m| f64::from(m.upper_length + m.fore_length))
    }
}

impl GSSimZeeArm {
    pub(super) fn pose(&mut self, arm: &mut Gd<Node3D>, hold: &Hold) {
        if let Some(measured) = self.measured.as_mut().filter(|m| m.skeleton.is_instance_valid()) {
            measured.pose(arm, hold);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_elbow_keeps_both_bones_their_length() {
        let elbow = elbow_offset(0.3, 0.25, 0.4, Vector3::FORWARD, Vector3::DOWN);
        assert!((elbow.length() - 0.3).abs() < 1e-5);
        assert!(((Vector3::FORWARD * 0.4 - elbow).length() - 0.25).abs() < 1e-5);
        assert!(elbow.y < 0.0);
    }

    #[test]
    fn a_reach_at_full_length_has_a_straight_elbow() {
        let elbow = elbow_offset(0.3, 0.2, 0.5, Vector3::FORWARD, Vector3::DOWN);
        assert!(elbow.y.abs() < 1e-3);
    }
}
