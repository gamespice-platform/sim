//! The view arms' hands: where each wrist goes on the held grip, the fists' guard and pump, the walk
//! sway, and each hand's size and frame on the solved wrist (`GSPlayerViewArms._wrist_targets`,
//! `_unarmed_right`, `_free_left_target`, `_advance_sway`, `_place_hands`, `GSViewHandPoses.frame`).

use std::f64::consts::TAU;

use gs_sim_math::{Vec3, Xform, clampf, determinant, lerp_f32, maxf, minf};

use crate::finite;

/// The distance from the eye a life-size hand is judged at (`HAND_LIFE_DEPTH`).
pub const HAND_LIFE_DEPTH: f64 = 0.4;
/// The support hand's size while it works an action (`CYCLE_HAND_SIZE`).
pub const CYCLE_HAND_SIZE: f64 = 0.55;
/// Where the free fist drops to as the sprint eases off (`RUN_LEFT_DROP`).
pub const RUN_LEFT_DROP: Vec3 = Vec3::new(0.0, -0.3, 0.1);
/// `Vector3.INF`: no target.
pub const NOWHERE: Vec3 = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);

/// One hand on a grip: the grip's axes in the world and the pose row's own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hold {
    pub forward: Vec3,
    pub up: Vec3,
    pub palm: Vec3,
    pub fingers: Vec3,
}

impl Hold {
    /// `GSViewHandPoses.frame`: a hand's basis with its fingers and palm along the grip's axes.
    pub fn frame(&self) -> Xform {
        let f = self.forward.normalized();
        let along = self.up.normalized();
        let mut u = along - f.scale(along.dot(f) as f64);
        if (u.length() as f64) < 0.1 {
            let other = if (f.y.abs() as f64) < 0.9 {
                Vec3::new(0.0, 1.0, 0.0)
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            };
            u = other - f.scale(f.dot(other) as f64);
        }
        u = u.normalized();
        if !f.is_normalized() || !u.is_normalized() {
            return Xform::IDENTITY;
        }
        let r = f.cross(u);
        let turned = |v: Vec3| r.scale(v.x as f64) + u.scale(v.y as f64) + f.scale(v.z as f64);
        let palm = turned(self.palm).normalized();
        let along = turned(self.fingers);
        let mut fingers = (along - palm.scale(along.dot(palm) as f64)).normalized();
        if !fingers.is_normalized() {
            fingers = (f - palm.scale(f.dot(palm) as f64)).normalized();
        }
        let (x, y, z) = (fingers.cross(palm), fingers, palm);
        Xform {
            rows: [
                Vec3::new(x.x, y.x, z.x),
                Vec3::new(x.y, y.y, z.y),
                Vec3::new(x.z, y.z, z.z),
            ],
            origin: Vec3::default(),
        }
    }
}

/// `Basis.get_scale().y`: the up column's length, with the determinant's sign.
pub fn scale_y(view: &Xform) -> f64 {
    let det = determinant(&view.rows);
    let sign = if det > 0.0 {
        1.0
    } else if det < 0.0 {
        -1.0
    } else {
        0.0f32
    };
    let up = Vec3::new(view.rows[0].y, view.rows[1].y, view.rows[2].y);
    (up.length() * sign) as f64
}

fn mirrored(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, v.y, v.z)
}

/// The wrist that puts a real hand's `centre` (its pose row's, the left's mirrored) on `grip`; `s` is
/// the hands' world size, `size` the row's own.
pub fn wrist(grip: Vec3, hold: &Hold, centre: Vec3, s: f64, size: f64, left: bool) -> Vec3 {
    let centre = if left { mirrored(centre) } else { centre };
    grip - hold.frame().basis_xform(centre.scale(s).scale(size))
}

/// The wrist of a mitt, `offset` (the left's mirrored) off `grip` in the view's space.
pub fn mitt_wrist(grip: Vec3, view: &Xform, offset: Vec3, left: bool) -> Vec3 {
    grip + view.basis_xform(if left { mirrored(offset) } else { offset })
}

/// `_kept_deep`: a finite target nearer the eye than `min` moved out along the view's forward to it.
pub fn kept_deep(targets: &mut [Vec3], view: &Xform, min: f64) {
    if min <= 0.0 {
        return;
    }
    let to_local = view.affine_inverse();
    let ahead = -Vec3::new(view.rows[0].z, view.rows[1].z, view.rows[2].z).normalized();
    for p in targets.iter_mut().filter(|p| finite(**p)) {
        let depth = -to_local.xform(*p).z as f64;
        if depth < min {
            *p = *p + ahead.scale(min - depth);
        }
    }
}

/// The stride as the fists pump with it: `run` 0 to 1, `phase` the step cycle's share.
#[derive(Clone, Copy, Debug)]
pub struct Stride {
    pub run: f64,
    pub phase: f64,
}

impl Stride {
    fn swing(&self) -> f64 {
        if self.phase.is_finite() {
            -(TAU * self.phase).sin()
        } else {
            0.0
        }
    }
}

/// `_unarmed_right`'s reading and answer: the right fist's resting place moves toward this frame's.
#[derive(Clone, Copy, Debug)]
pub struct Guard {
    /// The left's resting place mirrors it; not finite on a new grip. View space.
    pub rest: Vec3,
    /// `unarmed_follow_rate` and the frame's time.
    pub follow: f64,
    pub delta: f64,
    pub pump: Vec3,
    pub sway: Vec3,
}

impl Guard {
    /// Both fists' targets (world) for the right wrist at `right`.
    pub fn fists(&mut self, view: &Xform, right: Vec3, stride: Stride) -> [Vec3; 2] {
        let local = view.affine_inverse().xform(right);
        self.rest = if finite(self.rest) {
            let w = (1.0 - (-maxf(self.follow, 0.0) * self.delta).exp()) as f32;
            Vec3::new(
                lerp_f32(self.rest.x, local.x, w),
                lerp_f32(self.rest.y, local.y, w),
                lerp_f32(self.rest.z, local.z, w),
            )
        } else {
            local
        };
        let r = if stride.run.is_finite() {
            clampf(stride.run, 0.0, 1.0)
        } else {
            0.0
        };
        let pump = self.pump.scale(stride.swing() * r);
        let breath = self.sway.scale(0.5);
        [
            view.xform(local - pump + breath),
            view.xform(mirrored(self.rest) + pump + breath),
        ]
    }
}

/// `_free_left_target` for the one-hand sprint: the free fist pumping at `rest`, dropping toward the
/// hip as the run eases off.
pub fn free_left(view: &Xform, rest: Vec3, pump: Vec3, stride: Stride) -> Vec3 {
    let r = clampf(stride.run, 0.0, 1.0);
    let pumped = rest + pump.scale(stride.swing()).scale(r);
    view.xform(pumped + RUN_LEFT_DROP.scale(1.0 - r))
}

/// `_advance_sway`'s offset at `phase` for a body running at share `run`.
pub fn sway(phase: f64, run: f64, breath: f64, bob: f64) -> Vec3 {
    let breath = (phase * 0.5).sin() * breath;
    let step = run * bob;
    Vec3::new(
        (phase.cos() * step * 0.5) as f32,
        (breath + phase.sin().abs() * step) as f32,
        0.0,
    )
}

/// The support hand's share of its size: folded away with the arm, smaller while it works an action.
pub fn support_size(s: f64, fold: f64, cycle: f64) -> f64 {
    let t = clampf(fold, 0.0, 1.0);
    let folded = maxf(1.0 - t * t * (3.0 - 2.0 * t), 0.001);
    s * folded * (1.0 + (CYCLE_HAND_SIZE - 1.0) * clampf(cycle, 0.0, 1.0))
}

/// `_seat`: a hand of `size` with its wrist at `at`, drawn no larger than `max_life` life-size hands at
/// that distance (0: any size). Also the life size it would have had when that shrank it, else 0.
pub fn seat(hold: &Hold, at: Vec3, size: f64, max_life: f64, view: &Xform) -> (Xform, f64) {
    let most = if max_life <= 0.0 {
        f64::INFINITY
    } else {
        let off = maxf(view.affine_inverse().xform(at).length() as f64, 0.001);
        max_life * off / HAND_LIFE_DEPTH * scale_y(view)
    };
    let drawn = minf(size, most);
    let mut out = hold.frame();
    out.rows = out.rows.map(|r| r.scale(drawn));
    out.origin = at;
    (
        out,
        if size > most {
            size / most * max_life
        } else {
            0.0
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLD: Hold = Hold {
        forward: Vec3::new(0.0, 0.0, -1.0),
        up: Vec3::new(0.0, 1.0, 0.0),
        palm: Vec3::new(-1.0, 0.0, 0.0),
        fingers: Vec3::new(0.0, 0.0, 1.0),
    };

    #[test]
    fn a_frame_turns_the_palm_and_fingers_with_the_grip() {
        let f = HOLD.frame();
        // Right of a grip facing -z is +x: the palm faces -x, the fingers run ahead.
        assert!(
            f.basis_xform(Vec3::new(0.0, 0.0, 1.0))
                .is_equal_approx(Vec3::new(-1.0, 0.0, 0.0))
        );
        assert!(
            f.basis_xform(Vec3::new(0.0, 1.0, 0.0))
                .is_equal_approx(Vec3::new(0.0, 0.0, -1.0))
        );
        let none = Hold {
            forward: Vec3::default(),
            ..HOLD
        };
        assert_eq!(none.frame(), Xform::IDENTITY);
        let along = Hold {
            up: HOLD.forward,
            ..HOLD
        };
        assert!((determinant(&along.frame().rows) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_near_wrist_is_moved_out_and_a_missing_one_left() {
        let mut t = [
            Vec3::new(0.1, 0.0, -0.1),
            NOWHERE,
            Vec3::new(0.0, 0.0, -0.5),
        ];
        kept_deep(&mut t, &Xform::IDENTITY, 0.3);
        assert!(t[0].is_equal_approx(Vec3::new(0.1, 0.0, -0.3)));
        assert_eq!(t[1], NOWHERE);
        assert_eq!(t[2], Vec3::new(0.0, 0.0, -0.5));
    }

    #[test]
    fn a_hand_at_the_eye_is_drawn_smaller() {
        let at = Vec3::new(0.0, 0.0, -0.2);
        let (small, life) = seat(&HOLD, at, 1.0, 1.0, &Xform::IDENTITY);
        assert!((scale_y(&small) - 0.5).abs() < 1e-6 && (life - 2.0).abs() < 1e-5);
        let (whole, life) = seat(&HOLD, at, 1.0, 0.0, &Xform::IDENTITY);
        assert!((scale_y(&whole) - 1.0).abs() < 1e-6 && life == 0.0);
    }

    #[test]
    fn the_left_fist_mirrors_the_rights_rest() {
        let mut guard = Guard {
            rest: NOWHERE,
            follow: 1.5,
            delta: 0.016,
            pump: Vec3::new(0.0, 0.08, -0.14),
            sway: Vec3::default(),
        };
        let still = Stride {
            run: 0.0,
            phase: 0.25,
        };
        let right = Vec3::new(0.2, -0.1, -0.4);
        let [r, l] = guard.fists(&Xform::IDENTITY, right, still);
        assert!(r.is_equal_approx(right) && l.is_equal_approx(Vec3::new(-0.2, -0.1, -0.4)));
        let [r, l] = guard.fists(
            &Xform::IDENTITY,
            right,
            Stride {
                run: 1.0,
                phase: 0.25,
            },
        );
        assert!(
            r.z < right.z || l.z < right.z,
            "one fist goes ahead in a sprint"
        );
        assert!((r.z + l.z - 2.0 * right.z).abs() < 1e-5);
    }
}
