//! A wall run as a figure is drawn: the hips carried in to where the legs reach the wall, the body
//! leant onto it with the gun arms riding the chest, the soles turned to it and a free wall-side
//! hand on it. Laid over the run clip at the run's eased weight; the ankles are [`crate::on_wall`]'s,
//! after this. Drawn only.

use crate::body::Wall;
use crate::moves::{Bones, Frame, feet_on_shins, keep_feet, length, turn, v};
use crate::{Pose, global_pose, two_bone_to};
use gs_sim_math::{Vec3, Xform, clampf};

/// The part of the bend the hips take; the chest takes the rest.
const HIPS_SHARE: f64 = 0.3;
/// The part of the chest's lean the head is held back from.
const HEAD_BACK: f64 = 0.6;
/// The furthest the hips and legs are carried, in leg lengths.
const CARRY_MOST: f64 = 1.0;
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

/// `d` (figure frame) turned by `degrees` toward the wall on `side`, its top to the wall.
fn tip(d: Vec3, side: f64, degrees: f64) -> Vec3 {
    let (s, c) = degrees.to_radians().sin_cos();
    let (x, y) = (f64::from(d.x), f64::from(d.y));
    v(x * c + side * y * s, y * c - side * x * s, f64::from(d.z))
}

/// The most of `bend` degrees, shared between hips and chest, that leaves a shoulder `room` off the
/// hips toward the wall; `trunk` goes from the hips to the chest and `out` from there to the shoulder.
fn most_bend(r: &WallRun, room: f64, trunk: Vec3, out: Vec3, bend: f64) -> f64 {
    let fits = |deg: f64| {
        let at = tip(trunk, r.side, deg * HIPS_SHARE) + tip(out, r.side, deg);
        -f64::from(at.dot(r.wall.normal)) <= room
    };
    if fits(bend) {
        return bend;
    }
    let (mut low, mut high) = (0.0, bend);
    for _ in 0..10 {
        let mid = (low + high) * 0.5;
        if fits(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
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
    let feet = feet_on_shins(p, &b.legs);
    if r.hips > 0.0 {
        let middle = (off(at(p, b.legs[0].upper)) + off(at(p, b.legs[1].upper))) * 0.5;
        let carry = clampf(middle - r.hips * leg, -CARRY_MOST * leg, CARRY_MOST * leg) * w;
        // A body rolled about its feet has let its hips down: given back along the wall's upright, or
        // the legs reach out at the wall more than they hang under the hips.
        let tall =
            (f64::from(at(p, b.legs[0].upper).y) + f64::from(at(p, b.legs[1].upper).y)) * 0.5;
        let lift = tall.max(0.0) * (1.0 - roll.to_radians().cos()) * w;
        let up = v(0.0, 1.0, 0.0) - r.wall.normal.scale(f64::from(r.wall.normal.y));
        let to = at(p, b.body) - r.wall.normal.scale(carry) + up.normalized().scale(lift);
        let to = f.into.xform(to);
        let parent = global_pose(p, p.parent(b.body));
        p.set_pos(b.body, parent.affine_inverse().xform(to));
    }
    let toward = f.dir(v(0.0, 0.0, -r.side));
    if r.lean != 0.0 {
        let near = f.limb_toward(p, &b.arms, r.side);
        let pivot = at(p, b.hips);
        let chest = at(p, b.torso);
        let shoulder = at(p, b.arms[near].upper);
        let room = off(pivot) - SHOULDER_CLEAR * leg;
        let bend = (r.lean + roll).clamp(0.0, BEND_MOST);
        let bend = most_bend(r, room, chest - pivot, shoulder - chest, bend) * w;
        turn(p, b.hips, toward, bend * HIPS_SHARE);
        turn(p, b.torso, toward, bend * (1.0 - HIPS_SHARE));
        // Both arms ride the chest: the gun and the support hand on it stay one piece. The head
        // comes back toward level.
        turn(p, b.neck, toward, -(bend - roll * w).max(0.0) * HEAD_BACK);
        if !r.free_right {
            // A muzzle held across the body dips by the chest's roll: the gun hand takes it back.
            let arm = &b.arms[1];
            let wrist = p.parent(arm.end);
            let hand = if wrist == arm.lower { arm.end } else { wrist };
            turn(p, hand, toward, -(bend - roll * w));
        }
    }
    if r.hips > 0.0 || r.lean != 0.0 {
        keep_feet(p, &b.legs, &feet);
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
    use crate::moves::carrier;
    use crate::traverse::Limb;
    use gs_sim_math::Quat;

    /// As the shared rig hangs: hips and both thighs side by side under a body bone, feet under the root.
    struct Body {
        parent: Vec<i32>,
        rot: Vec<Quat>,
        pos: Vec<Vec3>,
    }

    impl Pose for Body {
        fn parent(&self, bone: i32) -> i32 {
            if bone < 0 {
                -1
            } else {
                self.parent[bone as usize]
            }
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

    /// 1.8 tall with the shared rig's proportions, facing -z with its feet on the origin.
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
        let trunk = bone(root, [0.0, 0.6, 0.0]);
        let hips = bone(trunk, [0.0; 3]);
        let torso = bone(hips, [0.0, 0.33, 0.0]);
        let neck = bone(torso, [0.0, 0.18, 0.0]);
        let [mut arms, mut legs] = [[Limb::default(); 2]; 2];
        for (i, x) in [-1.0, 1.0].into_iter().enumerate() {
            let upper = bone(torso, [x * 0.22, 0.11, 0.0]);
            let lower = bone(upper, [0.0, -0.28, 0.0]);
            let end = bone(lower, [0.0, 0.0, -0.3]);
            arms[i] = Limb {
                upper,
                lower,
                end,
                ..Limb::default()
            };
            let upper = bone(trunk, [x * 0.143, 0.01, 0.0]);
            let lower = bone(upper, [0.0, -0.29, 0.0]);
            let end = bone(root, [x * 0.143, 0.03, 0.0]);
            legs[i] = Limb {
                upper,
                lower,
                end,
                end_local: Vec3::new(0.0, -0.29, 0.0),
                ..Limb::default()
            };
        }
        let parent = |i: i32| b.parent.get(i as usize).copied().unwrap_or(-1);
        let bones = Bones {
            body: carrier(parent, hips, [legs[0].upper, legs[1].upper]),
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
            lean: 22.0,
            hips: 0.66,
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
    fn hips_and_legs_come_in_to_the_wall_and_the_chest_leans_on_it() {
        for side in [-1.0, 1.0] {
            for (off, roll) in [(0.35, 25.0), (0.4, 25.0), (0.45, 0.0)] {
                let (mut p, b) = body();
                let r = run(side, off, roll);
                apply(&mut p, &b, &id(), &r);
                let from = |bone: i32| r.wall.distance_to(global_pose(&p, bone).origin);
                let stand = f64::from(r.wall.distance_to(middle(&p, &b)));
                assert!((stand - 0.66 * 0.58).abs() < 0.03, "{side} {roll}: {stand}");
                assert!(
                    (from(b.hips) - stand as f32).abs() < 0.02,
                    "the pelvis stays on its thighs"
                );
                for l in &b.legs {
                    let thigh = from(l.upper);
                    assert!(
                        thigh < 0.58 * 0.95,
                        "{side} {roll}: a leg reaches from {thigh}"
                    );
                }
                let lean = lean(&p, &b, &r);
                assert!(lean > 10.0 && lean < 22.1, "{side} {roll}: {lean}");
                for a in &b.arms {
                    let clear = from(a.upper);
                    assert!(clear > 0.11, "{side} {roll}: shoulder {clear}");
                }
            }
        }
    }

    #[test]
    fn the_feet_stay_on_the_shins() {
        for side in [-1.0, 1.0] {
            let (mut p, b) = body();
            apply(&mut p, &b, &id(), &run(side, 0.4, 25.0));
            for l in &b.legs {
                let shin = global_pose(&p, l.lower).xform(l.end_local);
                let gap = (global_pose(&p, l.end).origin - shin).length();
                assert!(gap < 0.001, "{side}: {gap}");
            }
        }
    }

    #[test]
    fn the_height_a_roll_takes_from_the_hips_is_given_back() {
        for (side, roll) in [(-1.0, 25.0), (1.0, 25.0), (1.0, 0.0)] {
            let (mut p, b) = body();
            let r = run(side, 0.4, roll);
            let normal = r.wall.normal;
            let up = (v(0.0, 1.0, 0.0) - normal.scale(f64::from(normal.y))).normalized();
            let was = middle(&p, &b).dot(up);
            apply(&mut p, &b, &id(), &r);
            let rose = f64::from(middle(&p, &b).dot(up) - was);
            let took = 0.61 * (1.0 - roll.to_radians().cos());
            assert!(
                (rose - took).abs() < 0.002,
                "{side} {roll}: {rose} of {took}"
            );
        }
    }

    #[test]
    fn the_carrier_holds_the_hips_and_both_thighs() {
        // Root, body, hips, then thighs under the body, and thighs under the hips.
        let parents = [-1, 0, 1, 1, 1, 2, 2];
        let parent = |i: i32| parents[i as usize];
        assert_eq!(carrier(parent, 2, [3, 4]), 1);
        assert_eq!(carrier(parent, 2, [5, 6]), 2);
    }

    #[test]
    fn a_gun_and_its_support_hand_stay_one_piece() {
        let (mut p, b) = body();
        let between = |p: &Body| {
            let end = |i: usize| global_pose(p, b.arms[i].end).origin;
            end(0).distance_to(end(1))
        };
        let was = between(&p);
        apply(&mut p, &b, &id(), &run(1.0, 0.35, 25.0));
        assert!((was - between(&p)).abs() < 1e-4);
    }

    #[test]
    fn a_muzzle_held_across_the_body_does_not_dip_with_the_lean() {
        for side in [-1.0, 1.0] {
            let (mut p, b) = body();
            apply(&mut p, &b, &id(), &run(side, 0.45, 0.0));
            let across = Vec3::new(-0.7, 0.0, -0.7);
            let held = global_pose(&p, b.arms[1].end).basis_xform(across);
            assert!(held.distance_to(across) < 1e-4, "{side}: {held:?}");
        }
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
