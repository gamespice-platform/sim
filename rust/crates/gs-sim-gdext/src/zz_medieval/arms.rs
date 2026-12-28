//! The held weapon's own two arms: a two-bone solve from shoulder to hand, each part a unit-length mesh laid between two
//! points.

use godot::builtin::VarDictionary;
use godot::classes::{Mesh, MeshInstance3D, Node3D};
use godot::prelude::*;

/// From the hand back to the wrist, metres (`ZzMedievalHeld.WRIST`).
const WRIST: f32 = 0.075;
const PARTS: [&str; 5] = ["upper", "fore", "elbow", "cuff", "hand"];

/// A basis looking along `dir` (its -Z), as `Basis.looking_at`.
pub(super) fn facing(dir: Vector3, up: Vector3) -> Basis {
    let z = -dir.normalized_or_zero();
    let x = up.cross(z).normalized_or_zero();
    Basis::from_cols(x, z.cross(x), z)
}

/// Lays a unit-length box line (its axis Z) between two points.
pub(super) fn line(a: Vector3, b: Vector3) -> Transform3D {
    let (dir, length) = along(a, b);
    let up = if dir.y.abs() < 0.99 {
        Vector3::UP
    } else {
        Vector3::RIGHT
    };
    let turned = facing(dir, up);
    Transform3D::new(
        Basis::from_cols(turned.col_a(), turned.col_b(), turned.col_c() * length),
        (a + b) * 0.5,
    )
}

/// Lays a unit-length limb (its axis Y) between two points.
fn limb(a: Vector3, b: Vector3) -> Transform3D {
    let (dir, length) = along(a, b);
    let aside = if dir.x.abs() < 0.9 {
        Vector3::RIGHT
    } else {
        Vector3::FORWARD
    };
    let x = aside.cross(dir).normalized_or_zero();
    Transform3D::new(
        Basis::from_cols(x, dir * length, x.cross(dir)),
        (a + b) * 0.5,
    )
}

fn along(a: Vector3, b: Vector3) -> (Vector3, f32) {
    let d = b - a;
    let length = d.length().max(0.001);
    (d / length, length)
}

/// Where one arm's joints are.
struct Solved {
    elbow: Vector3,
    hand: Transform3D,
    /// Out of the hand towards the elbow.
    back: Vector3,
}

/// What one arm reaches for.
#[derive(Clone, Copy)]
pub(super) struct Reach {
    pub(super) shoulder: Vector3,
    pub(super) hand: Vector3,
    /// 1 for a right arm, -1 for a left.
    pub(super) side: f32,
    /// The held thing's up; the fist closes round it.
    pub(super) up: Vector3,
    /// 0..1: lifts the elbow from below the arm to level and behind it, as a drawing arm's is.
    pub(super) draw: f32,
    /// One bone's length.
    pub(super) bone: f32,
}

/// The elbow falls below and outside the line from shoulder to hand.
fn solve(to: Reach) -> Solved {
    let d = to.hand - to.shoulder;
    // Stretchy past full reach: a hand that cannot reach its grip leaves the weapon floating beside the arm, which reads
    // far worse than a forearm a few centimetres long.
    let bone = to.bone.max(d.length() * 0.5 + 0.01);
    let dist = d.length().clamp(0.05, bone * 2.0 - 0.01);
    let dir = d.normalized_or_zero();
    let hanging = Vector3::new(0.55 * to.side, -1.0, 0.25).normalized();
    let drawing = Vector3::new(0.45 * to.side, -0.9, 1.0).normalized();
    let pole = hanging.lerp(drawing, to.draw).normalized_or_zero();
    let out = (pole - dir * pole.dot(dir)).normalized_or_zero();
    let half = dist * 0.5;
    let rise = (bone * bone - half * half).max(0.0).sqrt();
    let elbow = to.shoulder + dir * half + out * rise;
    let hand = to.shoulder + dir * dist;
    // The fist closes round the grip axis; the wrist sits back toward the elbow.
    let back = (elbow - hand).normalized_or_zero();
    let mut up = to.up - back * to.up.dot(back);
    if up.length() < 0.05 {
        up = Vector3::UP - back * back.y;
    }
    let up = up.normalized_or_zero();
    Solved {
        elbow,
        hand: Transform3D::new(Basis::from_cols(up.cross(back), up, back), hand),
        back,
    }
}

fn part(arm: &VarDictionary, name: &str) -> Option<Gd<Node3D>> {
    arm.get(name)?.try_to().ok()
}

/// Lays one arm's parts. `glove` is the script's `glove_mesh`, asked only when the hand changes sides.
pub(super) fn place(
    arm: &mut VarDictionary,
    to: Reach,
    glove: impl FnOnce(bool) -> Option<Gd<Mesh>>,
) {
    let at = solve(to);
    let hand = at.hand.origin;
    let wrist = hand + at.back * WRIST;
    let laid = [
        ("upper", limb(to.shoulder, at.elbow)),
        ("fore", limb(at.elbow, wrist)),
        (
            "cuff",
            limb(wrist + at.back * 0.07, wrist - at.back * 0.005),
        ),
        ("hand", at.hand),
    ];
    for (name, xf) in laid {
        if let Some(mut node) = part(arm, name) {
            node.set_transform(xf);
        }
    }
    if let Some(mut node) = part(arm, "elbow") {
        node.set_position(at.elbow);
    }
    let left = to.side < 0.0;
    if arm.get("left").and_then(|v| v.try_to::<bool>().ok()) != Some(left) {
        arm.set("left", left);
        if let Some(mut mesh) = part(arm, "hand").and_then(|h| h.try_cast::<MeshInstance3D>().ok())
        {
            mesh.set_mesh(glove(left).as_ref());
        }
    }
}

pub(super) fn show(arm: &VarDictionary, on: bool) {
    for name in PARTS {
        if let Some(mut node) = part(arm, name) {
            node.set_visible(on);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(hand: Vector3) -> Reach {
        Reach {
            shoulder: Vector3::new(0.2, -0.3, 0.1),
            hand,
            side: 1.0,
            up: Vector3::UP,
            draw: 0.0,
            bone: 0.4,
        }
    }

    #[test]
    fn the_hand_is_on_its_grip_and_both_bones_keep_their_length() {
        let to = reach(Vector3::new(0.3, -0.3, -0.5));
        let at = solve(to);
        assert!((at.hand.origin - to.hand).length() < 1e-5);
        assert!(((at.elbow - to.shoulder).length() - 0.4).abs() < 1e-5);
        assert!(((at.elbow - to.hand).length() - 0.4).abs() < 1e-5);
        assert!(at.elbow.y < to.hand.y);
    }

    #[test]
    fn a_far_grip_stretches_the_arm() {
        let to = reach(Vector3::new(0.3, -0.3, -2.0));
        assert!((solve(to).hand.origin - to.hand).length() < 1e-4);
    }

    #[test]
    fn a_line_runs_from_end_to_end() {
        let (a, b) = (Vector3::new(0.1, 0.2, 0.3), Vector3::new(0.1, 1.2, 0.3));
        let xf = line(a, b);
        assert!((xf * Vector3::new(0.0, 0.0, -0.5) - b).length() < 1e-5);
        assert!((xf * Vector3::new(0.0, 0.0, 0.5) - a).length() < 1e-5);
    }
}
