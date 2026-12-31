//! `GSSimZeeArms`: the Zee pack's own first-person arms reach the weapon each frame, whatever they were built as: two
//! rigged arms (`super::arm`), two code-built gloved hands with a sleeve, or a model's two boxes stretched to the hands.
//!
//! The shoulders are below the bottom of the screen and in front of the near plane (a shoulder behind it is sliced, and
//! the cut face draws as a pale slab), so an arm enters from the bottom edge and only its forearm is seen.

use godot::classes::{MeshInstance3D, Node, Node3D};
use godot::prelude::*;

use super::arm::{GSSimZeeArm, Hold};
use crate::names::{held, names, read, write};

names!(ArmNames {
    left = "_left",
    right = "_right",
    style = "_style_built",
    native = "_native",
    last_hands,
    support_free,
    support_blend,
    forearm_width,
    arm_offset,
    rigged,
    gloves,
    pistol,
    melee,
    thrown,
    fists,
});

thread_local! {
    static KEYS: ArmNames = ArmNames::default();
}

/// The grip radius the hands are drawn for at scale 1 (`GRIP_RADIUS` of the glove mesh).
const GRIP_RADIUS: f32 = 0.017;
/// The rigged arm's scale against its file: the weapons are drawn at about half size.
const RIGGED_SCALE: f32 = 0.82;
/// What an empty hand closes on: small enough that every joint folds to its limit, a real fist.
const FIST_RADIUS: f32 = 0.004;
/// How open the fingers stay on a ball.
const BALL_OPEN: f32 = 0.1;
/// Nothing of an arm goes behind this, or the near plane slices it.
const NEAREST: f32 = -0.09;

/// How a weapon is held, as far as the arms care.
#[derive(Clone, Copy, PartialEq)]
enum Pose {
    Pistol,
    Melee,
    Thrown,
    Fists,
    TwoHanded,
}

impl Pose {
    fn of(name: &StringName, k: &ArmNames) -> Self {
        if *name == k.pistol {
            Self::Pistol
        } else if *name == k.melee {
            Self::Melee
        } else if *name == k.thrown {
            Self::Thrown
        } else if *name == k.fists {
            Self::Fists
        } else {
            Self::TwoHanded
        }
    }

    /// One hand on a knife or a grenade: the other has nothing to hold, and a forearm raised at nothing reads as a
    /// loose box.
    fn one_handed(self) -> bool {
        matches!(self, Self::Melee | Self::Thrown)
    }

    /// Held with the forearm square to it, a hammer grip: bent to a fixed shoulder, the wrist kinks at a right angle.
    fn square(self) -> bool {
        matches!(self, Self::Thrown | Self::Fists)
    }
}

#[derive(Clone, Copy)]
struct Hands {
    right: Vector3,
    right_shoulder: Vector3,
    left: Vector3,
    left_shoulder: Vector3,
}

fn left_shoulder(left: Vector3) -> Vector3 {
    Vector3::new(
        (left.x - 0.05).min(-0.05),
        -0.46,
        (left.z + 0.26).min(NEAREST),
    )
}

/// Where each hand and its shoulder go for a weapon held at `grip`. Two-handed poses put the left hand on the fore-end,
/// a pistol's cups the right one. `fetching` is how far a pistol's support hand has left it for `fore`: through a
/// magazine change it goes to the well, or the magazine travels alone.
fn hands_for(pose: Pose, grip: Vector3, fore: Vector3, fetching: f32) -> Hands {
    let left = match pose {
        Pose::Pistol => (grip + Vector3::new(-0.03, -0.035, -0.01)).lerp(fore, fetching),
        Pose::Melee | Pose::Thrown => Vector3::new(-0.17, -0.23, -0.36),
        Pose::Fists => Vector3::new(-grip.x * 0.85, grip.y, grip.z - 0.04),
        Pose::TwoHanded => fore,
    };
    Hands {
        right: grip,
        right_shoulder: Vector3::new(grip.x + 0.08, -0.44, (grip.z + 0.24).min(NEAREST)),
        left,
        left_shoulder: left_shoulder(left),
    }
}

/// The grip frame of a hand, Y along what it holds and Z the way the forearm leaves, and where its shoulder is.
fn grip_frame(
    hand: Vector3,
    shoulder: Vector3,
    axis: Vector3,
    left: bool,
    square: bool,
) -> (Basis, Vector3) {
    let y = if axis.length() > 0.001 {
        axis.normalized()
    } else {
        Vector3::UP
    };
    let mut toward = shoulder - hand;
    if toward.length() < 0.001 {
        toward = Vector3::BACK;
    }
    let mut z = toward - y * toward.dot(y);
    if z.length() < 0.001 {
        z = y.cross(Vector3::RIGHT);
    }
    let z = z.normalized_or_zero();
    let x = y.cross(z);
    let mut from = shoulder;
    if square {
        from = hand + z * toward.length();
        from.z = from.z.min(NEAREST);
    }
    // A mirror image of a right hand is a left hand; the renderer flips the faces it culls.
    (Basis::from_cols(if left { -x } else { x }, y, z), from)
}

/// What stretches a cylinder of unit height and width from `from` to `to`, its top at `to`; `None` when they meet.
fn tube_between(from: Vector3, to: Vector3, width: f32) -> Option<Transform3D> {
    let along = to - from;
    let length = along.length();
    if length < 0.001 {
        return None;
    }
    let (y, side, depth) = across(along / length);
    Some(Transform3D::new(
        Basis::from_cols(side * width, y * length, depth * width),
        (from + to) * 0.5,
    ))
}

/// A direction with the two across it, squared off against the camera's back axis, or its right for one pointing back.
fn across(axis: Vector3) -> (Vector3, Vector3, Vector3) {
    let mut side = axis.cross(Vector3::BACK);
    if side.length() < 0.01 {
        side = axis.cross(Vector3::RIGHT);
    }
    let side = side.normalized_or_zero();
    (axis, side, side.cross(axis).normalized_or_zero())
}

fn put_tube(arm: &Gd<Node3D>, name: &str, at: Option<Transform3D>) {
    let Some(mut node) = arm.try_get_node_as::<Node3D>(name) else {
        return;
    };
    node.set_visible(at.is_some());
    if let Some(at) = at {
        node.set_transform(at);
    }
}

/// Every corner of the meshes under `node`, in `arm`'s space, folded into `bounds` (lowest, highest).
fn grow_bounds(arm: &Gd<Node3D>, node: Gd<Node>, bounds: &mut Option<(Vector3, Vector3)>) {
    for child in node.get_children().iter_shared() {
        grow_bounds(arm, child, bounds);
    }
    let Ok(drawn) = node.try_cast::<MeshInstance3D>() else {
        return;
    };
    let Some(mesh) = drawn.get_mesh() else {
        return;
    };
    let to_arm = if drawn.instance_id() == arm.instance_id() {
        Transform3D::IDENTITY
    } else if arm.is_inside_tree() {
        arm.get_global_transform().affine_inverse() * drawn.get_global_transform()
    } else {
        drawn.get_transform()
    };
    let local = mesh.get_aabb();
    for i in 0..8 {
        let pick = |bit: i32, size: f32| if i & bit == 0 { 0.0 } else { size };
        let corner = to_arm
            * (local.position
                + Vector3::new(
                    pick(1, local.size.x),
                    pick(2, local.size.y),
                    pick(4, local.size.z),
                ));
        let (low, high) = bounds.unwrap_or((corner, corner));
        *bounds = Some((low.coord_min(corner), high.coord_max(corner)));
    }
}

/// What stretches an arm model from its shoulder to its hand, measured from its own mesh: its top end is the shoulder,
/// its bottom end the hand. `None` when the two meet.
fn stretched(
    low: Vector3,
    high: Vector3,
    shoulder: Vector3,
    hand: Vector3,
    width: f32,
) -> Option<Transform3D> {
    let down = shoulder - hand;
    if down.length() < 0.001 {
        return None;
    }
    let size = high - low;
    let (_, side, depth) = across(down.normalized());
    let basis = Basis::from_cols(
        side * (width / size.x.max(0.001)),
        down / size.y.max(0.001),
        depth * (width / size.z.max(0.001)),
    );
    let top = Vector3::new((low.x + high.x) * 0.5, high.y, (low.z + high.z) * 0.5);
    Some(Transform3D::new(basis, shoulder - basis * top))
}

/// One arm's part of a reach, before its own offset.
struct Reach {
    shoulder: Vector3,
    hand: Vector3,
    axis: Vector3,
    left: bool,
}

/// What both arms share this frame.
struct Grip {
    pose: Pose,
    /// The hand's scale, so its grip is what it holds, within what still reads as a hand next to the others.
    size: f32,
    /// The radius of what is held; 0 when it was not measured.
    radius: f32,
    offset: Vector3,
    width: f32,
}

impl Reach {
    fn rigged(&self, arm: &mut Gd<Node3D>, grip: &Grip, k: &ArmNames) {
        let Some(mut native) = held::<GSSimZeeArm>(arm, &k.native) else {
            return;
        };
        let (frame, shoulder) = grip_frame(
            self.hand,
            self.shoulder,
            self.axis,
            self.left,
            grip.pose.square(),
        );
        native.bind_mut().pose(
            arm,
            &Hold {
                frame,
                hand: self.hand + grip.offset,
                shoulder: shoulder + grip.offset,
                radius: if grip.radius > 0.0 && grip.pose != Pose::Fists {
                    grip.radius
                } else {
                    FIST_RADIUS
                },
                size: RIGGED_SCALE * grip.size,
                open: if grip.pose == Pose::Thrown {
                    BALL_OPEN
                } else {
                    0.0
                },
                outward: if self.left { -1.0 } else { 1.0 },
            },
        );
    }

    /// The gloved hand closed round what it holds, never stretched, and the sleeve from its wrist to the shoulder. The
    /// wrist leaves the heel of the palm toward the shoulder itself, so the bend is at the wrist, under the cuff.
    fn gloved(&self, arm: &mut Gd<Node3D>, grip: &Grip) {
        let (frame, shoulder) = grip_frame(
            self.hand,
            self.shoulder,
            self.axis,
            self.left,
            grip.pose.square(),
        );
        let size = grip.size;
        let frame = Basis::from_cols(
            frame.col_a() * size,
            frame.col_b() * size,
            frame.col_c() * size,
        );
        let hand = self.hand + grip.offset;
        let shoulder = shoulder + grip.offset;
        arm.set_transform(Transform3D::IDENTITY);
        if let Some(mut node) = arm.try_get_node_as::<Node3D>("Hand") {
            node.set_transform(Transform3D::new(frame, hand));
        }
        let heel = hand + frame * Vector3::new(GRIP_RADIUS * 0.4, 0.0, GRIP_RADIUS + 0.03);
        let out = (shoulder - heel).normalized_or_zero();
        let cuff_end = heel + out * 0.05 * size;
        put_tube(
            arm,
            "Cuff",
            tube_between(
                heel - out * 0.012 * size,
                cuff_end,
                grip.width * 0.85 * size,
            ),
        );
        put_tube(
            arm,
            "Sleeve",
            tube_between(cuff_end - out * 0.005, shoulder, grip.width),
        );
    }

    fn model(&self, arm: &mut Gd<Node3D>, grip: &Grip) {
        let mut bounds = None;
        grow_bounds(arm, arm.clone().upcast(), &mut bounds);
        let (low, high) =
            bounds.unwrap_or((Vector3::new(-0.2, -1.0, -0.2), Vector3::new(0.2, 0.0, 0.2)));
        if let Some(mut at) = stretched(low, high, self.shoulder, self.hand, grip.width) {
            at.origin += grip.offset;
            arm.set_transform(at);
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZeeArms {}

#[godot_api]
impl GSSimZeeArms {
    /// Points each arm of a built `ZeeViewArms` from a shoulder below the screen to its hand on the weapon: the right
    /// one on `grip`, the left on `fore`, both in the arms' space, and writes its `last_hands`.
    #[func]
    pub(crate) fn reach(
        mut arms: Gd<Node3D>,
        grip: Vector3,
        fore: Vector3,
        pose: StringName,
        grip_axis: Vector3,
        fore_axis: Vector3,
        grip_radius: f64,
    ) {
        crate::calls::hit("GSSimZeeArms.reach");
        for (key, value) in [
            ("_pose", pose.to_variant()),
            ("_reach_grip", grip.to_variant()),
            ("_reach_muzzle", fore.to_variant()),
            ("_reach_grip_axis", grip_axis.to_variant()),
            ("_reach_fore_axis", fore_axis.to_variant()),
            ("_reach_radius", grip_radius.to_variant()),
            ("_reaching", true.to_variant()),
        ] {
            arms.set(key, &value);
        }
        if !arms.get("_built").booleanize() {
            return;
        }
        KEYS.with(|k| {
            let pose = Pose::of(&pose, k);
            let fetching = if read::<bool>(&arms, &k.support_free) {
                read::<f64>(&arms, &k.support_blend).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            let hands = hands_for(pose, grip, fore, fetching);
            let mut kept = VarDictionary::new();
            kept.set("right", hands.right);
            kept.set("right_shoulder", hands.right_shoulder);
            kept.set("left", hands.left);
            kept.set("left_shoulder", hands.left_shoulder);
            write(&mut arms, &k.last_hands, kept);

            let radius = grip_radius as f32;
            let held_as = Grip {
                pose,
                size: if radius > 0.0 {
                    (radius / GRIP_RADIUS).clamp(0.6, 1.2)
                } else {
                    1.0
                },
                radius,
                offset: read(&arms, &k.arm_offset),
                width: read::<f64>(&arms, &k.forearm_width) as f32,
            };
            let style: StringName = read(&arms, &k.style);
            let right = Reach {
                shoulder: hands.right_shoulder,
                hand: hands.right,
                axis: grip_axis,
                left: false,
            };
            let left = Reach {
                shoulder: hands.left_shoulder,
                hand: hands.left,
                // The left hand on a pistol cups the right one, holding what it holds.
                axis: if pose == Pose::Pistol {
                    grip_axis
                } else {
                    fore_axis
                },
                left: true,
            };
            for (reach, name) in [(right, &k.right), (left, &k.left)] {
                let Some(mut arm) = held::<Node3D>(&arms, name) else {
                    continue;
                };
                if style == k.rigged {
                    reach.rigged(&mut arm, &held_as, k);
                } else if style == k.gloves {
                    reach.gloved(&mut arm, &held_as);
                } else {
                    reach.model(&mut arm, &held_as);
                }
                if reach.left {
                    arm.set_visible(!pose.one_handed());
                } else if style == k.rigged {
                    // Hidden until there was a grip to reach for.
                    arm.set_visible(true);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRIP: Vector3 = Vector3::new(0.1, -0.12, -0.3);
    const FORE: Vector3 = Vector3::new(0.02, -0.1, -0.5);

    #[test]
    fn a_pistols_support_hand_cups_the_grip_until_it_fetches_a_magazine() {
        let cupped = hands_for(Pose::Pistol, GRIP, FORE, 0.0);
        assert!(cupped.left.distance_to(GRIP) < 0.05);
        let fetching = hands_for(Pose::Pistol, GRIP, FORE, 1.0);
        assert!(fetching.left.distance_to(FORE) < 1e-6);
        assert!(fetching.left_shoulder.x <= -0.05);
    }

    #[test]
    fn no_shoulder_is_behind_the_near_plane() {
        let near = Vector3::new(0.1, -0.1, 0.4);
        for pose in [Pose::Pistol, Pose::Melee, Pose::Fists, Pose::TwoHanded] {
            let hands = hands_for(pose, near, near, 0.0);
            assert!(hands.right_shoulder.z <= NEAREST && hands.left_shoulder.z <= NEAREST);
        }
        let (_, from) = grip_frame(
            near,
            Vector3::new(0.1, -0.44, 0.9),
            Vector3::UP,
            false,
            true,
        );
        assert!(from.z <= NEAREST);
    }

    #[test]
    fn a_left_hands_frame_mirrors_the_right_ones() {
        let shoulder = Vector3::new(0.2, -0.44, -0.1);
        let (right, _) = grip_frame(GRIP, shoulder, Vector3::UP, false, false);
        let (left, _) = grip_frame(GRIP, shoulder, Vector3::UP, true, false);
        assert!((right.col_a() + left.col_a()).length() < 1e-6);
        assert!((right.col_a().cross(right.col_b()) - right.col_c()).length() < 1e-5);
    }

    #[test]
    fn a_stretched_model_ends_on_the_shoulder_and_the_hand() {
        let (low, high) = (Vector3::new(-0.2, -1.0, -0.2), Vector3::new(0.2, 0.0, 0.2));
        let shoulder = Vector3::new(0.2, -0.44, -0.1);
        let at = stretched(low, high, shoulder, GRIP, 0.05).expect("apart");
        assert!((at * Vector3::ZERO).distance_to(shoulder) < 1e-5);
        assert!((at * Vector3::new(0.0, -1.0, 0.0)).distance_to(GRIP) < 1e-5);
    }

    #[test]
    fn a_tube_runs_from_one_end_to_the_other() {
        let at = tube_between(GRIP, FORE, 0.05).expect("apart");
        assert!((at * Vector3::new(0.0, 0.5, 0.0)).distance_to(FORE) < 1e-5);
        assert!((at * Vector3::new(0.0, -0.5, 0.0)).distance_to(GRIP) < 1e-5);
        assert!(tube_between(GRIP, GRIP, 0.05).is_none());
    }
}
