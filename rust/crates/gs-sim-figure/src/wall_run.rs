//! A wall run as a figure is drawn: the hips carried in to where the legs reach the wall, the body
//! leant onto it with the gun arms riding the chest, the soles turned to it and a free wall-side
//! hand on it. Laid over the run clip at the run's eased weight; the ankles are [`crate::on_wall`]'s,
//! after this. Drawn only.

use crate::body::Wall;
use crate::moves::{Bones, Frame, length, turn, v};
use crate::{Pose, global_pose, two_bone_to};
use gs_sim_math::{Vec3, Xform, clampf};

/// The part of the bend the hips take; the chest takes the rest.
const HIPS_SHARE: f64 = 0.4;
/// The part of the chest's lean the head is held back from.
const HEAD_BACK: f64 = 0.6;
/// The furthest the hips are carried, in leg lengths.
const CARRY_MOST: f64 = 0.5;
/// How far the wall-side shoulder stays off the wall, in leg lengths.
const SHOULDER_CLEAR: f64 = 0.2;
/// The most the chest and hips bend together, in degrees: a body rolled further off stays off.
const BEND_MOST: f64 = 50.0;
/// How far the free hand's end stays off the wall (figure metres).
const PALM: f32 = 0.04;

#[derive(Clone, Copy, Debug)]
pub struct WallRun {
    /// The wall in the figure's frame, its normal of length 1 and facing the figure.
    pub wall: Wall,
    /// 1 with the wall on the figure's right, -1 on its left; kept when the wall is ahead or behind.
    pub side: f64,
    pub weight: f64,
    /// Degrees the chest leans to the wall off the wall's own upright, whatever the body's roll.
    pub lean: f64,
    /// How far the hips' middle is carried to stand off the wall, in leg lengths; 0 leaves it.
    pub hips: f64,
    /// Degrees each sole turns to the wall off the wall's own upright; 0 leaves the feet to the clip.
    pub sole: f64,
    /// How far out the free wall-side hand reaches, in arm lengths; 0 leaves it to the clip.
    pub reach: f64,
    pub free_right: bool,
    pub free_left: bool,
}

/// `wall` (in any frame) seen through `xform`, its normal of length 1 again.
pub fn wall_through(xform: &Xform, wall: &Wall) -> Wall {
    let on = wall.normal.scale(f64::from(wall.d));
    let at = xform.xform(on);
    let normal = (xform.xform(on + wall.normal) - at).normalized();
    Wall {
        normal,
        d: normal.dot(at),
    }
}

/// The wall's side after `wall` (figure frame): `was` while it stands ahead or behind.
pub fn side_of(wall: &Wall, was: f64) -> f64 {
    if wall.normal.x.abs() > 0.05 {
        -f64::from(wall.normal.x.signum())
    } else {
        was
    }
}

/// The bend (degrees) that takes a shoulder `up` over and `out` toward the wall from its pivot to
/// `room` off the pivot, toward the wall.
fn bend_to(room: f64, up: f64, out: f64) -> f64 {
    let arm = up.hypot(out).max(1e-6);
    (clampf(room / arm, -1.0, 1.0).asin() - out.atan2(up)).to_degrees()
}

/// Poses the figure `to_figure` (skeleton space to the figure's frame) running on the wall of `r`.
pub fn apply<P: Pose>(p: &mut P, b: &Bones, to_figure: &Xform, r: &WallRun) {
    let w = clampf(r.weight, 0.0, 1.0);
    if w <= 0.0 || r.side == 0.0 {
        return;
    }
    let f = Frame {
        to_figure: *to_figure,
        into: to_figure.affine_inverse(),
    };
    let at = |p: &P, bone: i32| f.to_figure.xform(global_pose(p, bone).origin);
    let off = |x: Vec3| f64::from(r.wall.distance_to(x));
    let unit = f.to_figure.xform(f.dir(v(0.0, 1.0, 0.0))) - f.to_figure.xform(Vec3::default());
    let leg = length(p, &b.legs[0], b.legs[0].end_local) * f64::from(unit.length());
    // How far the body's own roll already tips it off the wall: made up for before any lean shows.
    let roll = f64::from(r.wall.normal.y.clamp(-1.0, 1.0))
        .asin()
        .to_degrees();
    if r.hips > 0.0 {
        let middle = (off(at(p, b.legs[0].upper)) + off(at(p, b.legs[1].upper))) * 0.5;
        let carry = clampf(middle - r.hips * leg, -CARRY_MOST * leg, CARRY_MOST * leg) * w;
        let to = f.into.xform(at(p, b.hips) - r.wall.normal.scale(carry));
        let parent = global_pose(p, p.parent(b.hips));
        p.set_pos(b.hips, parent.affine_inverse().xform(to));
    }
    let toward = f.dir(v(0.0, 0.0, -r.side));
    if r.lean != 0.0 {
        let near = f.limb_toward(p, &b.arms, r.side);
        let pivot = at(p, b.hips);
        let arm = at(p, b.arms[near].upper) - pivot;
        let room = off(pivot) - SHOULDER_CLEAR * leg;
        let out = -f64::from(arm.dot(r.wall.normal));
        let flat = arm + r.wall.normal.scale(out);
        let most = bend_to(room, f64::from(flat.y), out).max(0.0);
        let bend = (r.lean + roll).min(most).min(BEND_MOST) * w;
        turn(p, b.hips, toward, bend * HIPS_SHARE);
        turn(p, b.torso, toward, bend * (1.0 - HIPS_SHARE));
        // Both arms ride the chest: the gun and the support hand on it stay one piece. The head
        // comes back toward level.
        turn(p, b.neck, toward, -(bend - roll * w).max(0.0) * HEAD_BACK);
    }
    if r.sole != 0.0 {
        for l in &b.legs {
            turn(p, l.end, toward, -(r.sole - roll).max(0.0) * w);
        }
    }
    let free = if r.side > 0.0 {
        r.free_right
    } else {
        r.free_left
    };
    if r.reach > 0.0 && free {
        let arm = &b.arms[f.limb_toward(p, &b.arms, r.side)];
        let end = p.pose(arm.end).origin;
        let long = length(p, arm, end) * f64::from(unit.length());
        // Out to the side at shoulder height and a little ahead, stopped a palm short of the wall.
        let mut goal = at(p, arm.upper)
            + v(r.side * 0.85, -0.15, -0.35)
                .normalized()
                .scale(long * r.reach);
        let gap = r.wall.distance_to(goal);
        if gap < PALM {
            goal = goal + r.wall.normal.scale(f64::from(PALM - gap));
        }
        let pole = f.dir(v(r.side * 0.2, -1.0, 0.5));
        let goal = f.into.xform(goal);
        two_bone_to(p, arm.upper, arm.lower, end, goal, pole, w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traverse::Limb;
    use gs_sim_math::Quat;

    /// Hips, torso, neck, then per side (left first) an arm and a leg, its foot under the root.
    struct Body {
        parent: Vec<i32>,
        rot: Vec<Quat>,
        pos: Vec<Vec3>,
    }

    impl Pose for Body {
        fn parent(&self, bone: i32) -> i32 {
            if bone < 0 { -1 } else { self.parent[bone as usize] }
        }
        fn pose(&self, bone: i32) -> Xform {
            let q = self.rot[bone as usize];
            let x = |v| crate::quat_xform(q, v);
            let (i, j, k) = (
                x(Vec3::new(1.0, 0.0, 0.0)),
                x(Vec3::new(0.0, 1.0, 0.0)),
                x(Vec3::new(0.0, 0.0, 1.0)),
            );
            Xform {
                rows: [
                    Vec3::new(i.x, j.x, k.x),
                    Vec3::new(i.y, j.y, k.y),
                    Vec3::new(i.z, j.z, k.z),
                ],
                origin: self.pos[bone as usize],
            }
        }
        fn rot(&self, bone: i32) -> Quat {
            self.rot[bone as usize]
        }
        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.rot[bone as usize] = q;
        }
        fn set_pos(&mut self, bone: i32, at: Vec3) {
            self.pos[bone as usize] = at;
        }
    }

    /// 1.8 tall, facing -z with its feet on the origin.
    fn body() -> (Body, Bones) {
        let mut b = Body {
            parent: vec![],
            rot: vec![],
            pos: vec![],
        };
        let mut bone = |parent: i32, at: [f32; 3]| {
            b.parent.push(parent);
            b.rot.push(crate::IDENTITY_Q);
            b.pos.push(Vec3::new(at[0], at[1], at[2]));
            b.parent.len() as i32 - 1
        };
        let root = bone(-1, [0.0; 3]);
        let hips = bone(root, [0.0, 0.95, 0.0]);
        let torso = bone(hips, [0.0, 0.2, 0.0]);
        let neck = bone(torso, [0.0, 0.35, 0.0]);
        let [mut arms, mut legs] = [[Limb::default(); 2]; 2];
        for (i, x) in [-1.0, 1.0].into_iter().enumerate() {
            let upper = bone(torso, [x * 0.18, 0.28, 0.0]);
            let lower = bone(upper, [0.0, -0.28, 0.0]);
            let end = bone(lower, [0.0, 0.0, -0.3]);
            arms[i] = Limb {
                upper,
                lower,
                end,
                ..Limb::default()
            };
            let upper = bone(hips, [x * 0.1, -0.03, 0.0]);
            let lower = bone(upper, [0.0, -0.42, 0.0]);
            let end = bone(root, [x * 0.1, 0.08, 0.0]);
            legs[i] = Limb {
                upper,
                lower,
                end,
                end_local: Vec3::new(0.0, -0.42, 0.0),
                ..Limb::default()
            };
        }
        let bones = Bones {
            hips,
            torso,
            neck,
            arms,
            legs,
            ..Bones::default()
        };
        (b, bones)
    }

    /// A wall `off` metres to `side`, the body rolled `roll` degrees about its feet, head off it.
    fn run(side: f64, off: f64, roll: f64) -> WallRun {
        let (s, c) = roll.to_radians().sin_cos();
        let normal = v(-side * c, s, 0.0);
        WallRun {
            wall: Wall {
                normal,
                d: -off as f32,
            },
            side,
            weight: 1.0,
            lean: 15.0,
            hips: 0.52,
            sole: 50.0,
            reach: 0.9,
            free_right: false,
            free_left: false,
        }
    }

    fn middle(p: &Body, b: &Bones) -> Vec3 {
        (global_pose(p, b.legs[0].upper).origin + global_pose(p, b.legs[1].upper).origin).scale(0.5)
    }

    /// Degrees the chest leans to the wall off the wall's own upright.
    fn lean(p: &Body, b: &Bones, r: &WallRun) -> f64 {
        let up = global_pose(p, b.torso).basis_xform(Vec3::new(0.0, 1.0, 0.0));
        -f64::from(up.dot(r.wall.normal)).asin().to_degrees()
    }

    fn id() -> Xform {
        Xform {
            rows: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
            origin: Vec3::default(),
        }
    }

    #[test]
    fn hips_come_in_to_the_wall_and_the_chest_leans_on_it() {
        for side in [-1.0, 1.0] {
            for (off, roll) in [(0.35, 25.0), (0.45, 0.0)] {
                let (mut p, b) = body();
                let r = run(side, off, roll);
                apply(&mut p, &b, &id(), &r);
                let stand = f64::from(r.wall.distance_to(middle(&p, &b)));
                assert!((stand - 0.52 * 0.84).abs() < 0.03, "{side} {roll}: {stand}");
                let lean = lean(&p, &b, &r);
                assert!(lean > 8.0 && lean < 15.1, "{side} {roll}: {lean}");
                for a in &b.arms {
                    let clear = r.wall.distance_to(global_pose(&p, a.upper).origin);
                    assert!(clear > 0.12, "{side} {roll}: shoulder {clear}");
                }
            }
        }
    }

    #[test]
    fn a_gun_and_its_support_hand_stay_one_piece() {
        let (mut p, b) = body();
        let between = |p: &Body| {
            global_pose(p, b.arms[1].end)
                .affine_inverse()
                .xform(global_pose(p, b.arms[0].end).origin)
        };
        let was = between(&p);
        apply(&mut p, &b, &id(), &run(1.0, 0.35, 25.0));
        assert!(was.distance_to(between(&p)) < 1e-4);
    }

    #[test]
    fn soles_turn_to_the_wall() {
        for side in [-1.0, 1.0] {
            let (mut p, b) = body();
            let r = run(side, 0.45, 0.0);
            apply(&mut p, &b, &id(), &r);
            let sole = global_pose(&p, b.legs[0].end).basis_xform(Vec3::new(0.0, -1.0, 0.0));
            assert!(f64::from(-sole.dot(r.wall.normal)) > 0.7);
        }
    }

    #[test]
    fn a_free_hand_stops_on_the_wall() {
        let (mut p, b) = body();
        let mut r = run(-1.0, 0.45, 0.0);
        r.free_left = true;
        apply(&mut p, &b, &id(), &r);
        let gap = r.wall.distance_to(global_pose(&p, b.arms[0].end).origin);
        assert!((0.0..0.12).contains(&gap), "{gap}");
    }

    #[test]
    fn nothing_is_drawn_at_no_weight_or_with_all_off() {
        let (mut p, b) = body();
        let was = (p.rot.clone(), p.pos.clone());
        let mut r = run(1.0, 0.35, 25.0);
        r.weight = 0.0;
        apply(&mut p, &b, &id(), &r);
        r.weight = 1.0;
        (r.lean, r.hips, r.sole, r.reach) = (0.0, 0.0, 0.0, 0.0);
        apply(&mut p, &b, &id(), &r);
        assert_eq!(was, (p.rot.clone(), p.pos.clone()));
    }
}
