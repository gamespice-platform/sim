//! The standing foot planter: with [`StandTune`] on, a grounded body out of its stride keeps each foot where
//! it stands in the world, heading and all, and steps one foot at a time when the pose has moved or turned far
//! enough from it (turning on the spot, the stop after a run, a landing).

use crate::{FloorLeg, LEGS, Legs, Pose, UP, chain_pose, chain_rotation, finite, quat_inverse};
use gs_sim_math::{Quat, Vec3, Xform, quat_mul, quat_normalized};

/// How the standing feet step. A `distance` of 0 turns the planter off.
#[derive(Clone, Copy, Debug, Default)]
pub struct StandTune {
    /// A planted foot this far (m, across the ground) from the pose's steps to it.
    pub distance: f64,
    /// A planted foot turned this far (radians) from the pose's steps to it.
    pub angle: f64,
    /// One step's length (s).
    pub seconds: f64,
    /// A full step's height (m).
    pub lift: f64,
}

/// The farthest a planted foot's heading trails the body before it is dragged round (radians).
const MOST_TURN: f64 = 1.25;
/// A planted foot this far from the pose's is a teleport: it goes there.
const TELEPORT: f64 = 0.9;
/// A heading that changes this much (radians) in one step was set, not turned: planted feet go with it.
const SNAP_TURN: f64 = 1.5;
/// How fast a standing heading left on a foot unwinds once the body strides off (radians per second).
const UNWIND: f64 = 8.0;
/// A stopping foot this near where the stride last had it (m) stands there.
const STOP_REACH: f64 = 0.15;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct StandFoot {
    set: bool,
    /// The world point and body heading the foot came down at.
    at: Vec3,
    yaw: f64,
    from: Vec3,
    from_yaw: f64,
    /// 0 to 1 through a step, under 0 planted.
    t: f64,
    /// The drawn offset and heading this frame.
    shift: Vec3,
    turn: f64,
}

fn wrap(a: f64) -> f64 {
    (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

fn flat(a: Vec3, b: Vec3) -> f64 {
    let (x, z) = ((a.x - b.x) as f64, (a.z - b.z) as f64);
    (x * x + z * z).sqrt()
}

impl Legs {
    /// Sets the standing planter's steps; a `distance` of 0 (the start) turns it off.
    pub fn set_stand(&mut self, tune: StandTune) {
        self.stand = tune;
        if tune.distance <= 0.0 {
            self.feet = Default::default();
        }
    }

    /// Whether the standing planter is on.
    pub fn stands(&self) -> bool {
        self.stand.distance > 0.0
    }

    /// Whether a standing foot is drawn off the pose this frame (stepping, or held from it).
    pub fn standing_off(&self) -> bool {
        self.feet.iter().any(|f| {
            f.set && (f.t >= 0.0 || f.shift.length_squared() > 1e-6 || f.turn.abs() > 0.01)
        })
    }

    /// Turns a leg's foot control by `turn` about the world's up.
    fn turn_foot<P: Pose>(&mut self, p: &mut P, leg: &FloorLeg, to_world: &Xform, turn: f64) {
        if leg.foot < 0 || turn.abs() < 1e-4 {
            return;
        }
        let up = to_world.affine_inverse().basis_xform(UP).normalized();
        let q: Quat = crate::quat_axis_angle(up, turn as f32);
        let above = chain_rotation(p, p.parent(leg.foot));
        let r = p.rot(leg.foot);
        self.save_once(leg.foot, r);
        let local = quat_mul(quat_mul(quat_mul(quat_inverse(above), q), above), r);
        p.set_rot(leg.foot, quat_normalized(local));
    }

    /// Whether foot `k` stands planted under a standing body.
    pub(crate) fn stands_on(&self, k: usize) -> bool {
        self.feet[k].set && self.feet[k].t < 0.0
    }

    /// The stride taking over from the stand: each standing foot's offset and heading ease out from where
    /// they are drawn, not at once.
    pub(crate) fn leave_stand(&mut self, release: f64) {
        for k in 0..LEGS {
            let f = self.feet[k];
            if !f.set {
                continue;
            }
            self.feet[k].set = false;
            self.held[k] = f.shift;
            self.letting[k] = f.shift.length() as f64 / release.max(0.001);
            // A foot still on the floor is the stride's first plant: it stands on where it stood.
            self.holds[k] = (self.step.keep && f.t < 0.0).then_some(f.at);
            self.unwind[k] = f.turn;
        }
    }

    /// Draws what is left of a standing heading under the stride.
    pub(crate) fn unwind_stand<P: Pose>(&mut self, p: &mut P, to_world: &Xform, dt: f64) {
        for k in 0..self.floor_legs.len().min(LEGS) {
            let turn = self.unwind[k];
            if turn == 0.0 {
                continue;
            }
            let next = (turn.abs() - UNWIND * dt).max(0.0).copysign(turn);
            self.unwind[k] = next;
            let leg = self.floor_legs[k].clone();
            self.turn_foot(p, &leg, to_world, next);
        }
    }

    /// One frame of the standing planter, in place of the step off.
    pub(crate) fn stand_step<P: Pose>(
        &mut self,
        p: &mut P,
        to_world: &Xform,
        to_figure: &Xform,
        floor_y: &[f32],
        height: f64,
        dt: f64,
    ) {
        let tune = self.stand;
        let ahead = to_world.basis_xform(crate::FORWARD);
        let body = (-ahead.x as f64).atan2(-ahead.z as f64);
        let to_skel = to_world.affine_inverse();
        let snapped = self
            .stood_yaw
            .replace(body)
            .is_some_and(|last| wrap(body - last).abs() > SNAP_TURN);
        let n = self.floor_legs.len().min(LEGS);
        self.unwind = [0.0; 2];
        let mut knees = [Xform::IDENTITY; 2];
        let mut ankles = [Vec3::default(); 2];
        let mut score = [0.0f64; 2];
        for k in 0..n {
            let leg = &self.floor_legs[k];
            knees[k] = chain_pose(p, &leg.chain_lower);
            let ankle_s = knees[k].xform(leg.end_local);
            ankles[k] = to_world.xform(ankle_s);
            let low = to_figure.xform(ankle_s).y as f64 - floor_y[k] as f64;
            let hold = self.holds[k].take();
            let f = &mut self.feet[k];
            if f.set && (snapped || flat(f.at, ankles[k]) > TELEPORT) {
                f.set = false;
            }
            if !f.set {
                // A stride's hold is where the foot is; else it comes down where the pose puts it.
                if hold.is_none() && low > height {
                    continue;
                }
                // The stopped pose has begun to draw the foot back; it stands where the stride last had it.
                let was = self.was[k] + self.held[k];
                let near = self.step.keep
                    && finite(was)
                    && flat(was, ankles[k]) <= tune.distance.max(STOP_REACH);
                let down = if near { was } else { ankles[k] };
                *f = StandFoot {
                    set: true,
                    at: hold.unwrap_or(down),
                    yaw: body,
                    t: -1.0,
                    ..Default::default()
                };
                self.held[k] = Vec3::default();
            }
            let off = flat(f.at, ankles[k]) / tune.distance;
            let turned = wrap(body - f.yaw).abs() / tune.angle.max(0.01);
            score[k] = off.max(turned);
            // A pose that lifts the foot takes it along.
            if low > height + 0.06 {
                score[k] = score[k].max(1.0);
            }
        }
        // One foot steps at a time, the farther one first; the other may start once the first is half down,
        // when it is far off.
        let stepping = (0..n)
            .filter(|&k| self.feet[k].set && self.feet[k].t >= 0.0)
            .map(|k| self.feet[k].t)
            .fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.min(t))));
        let next = (0..n)
            .filter(|&k| self.feet[k].set && self.feet[k].t < 0.0 && score[k] >= 1.0)
            .max_by(|&a, &b| score[a].total_cmp(&score[b]));
        if let Some(k) = next
            && stepping.is_none_or(|t| t >= 0.5 && score[k] >= 1.8)
        {
            let f = &mut self.feet[k];
            (f.t, f.from, f.from_yaw) = (0.0, f.at, f.yaw);
        }
        for k in 0..n {
            let leg = self.floor_legs[k].clone();
            let ankle = ankles[k];
            let mut f = self.feet[k];
            if !f.set {
                continue;
            }
            let mut lift = 0.0;
            let mut point = f.at;
            let mut yaw = f.yaw;
            if f.t >= 0.0 {
                f.t = (f.t + dt / tune.seconds.max(0.001)).min(1.0);
                let along = crate::smoothstep(0.0, 1.0, f.t);
                point = f.from + (ankle - f.from).scale(along);
                yaw = f.from_yaw + wrap(body - f.from_yaw) * along;
                let size = (flat(f.from, ankle) / 0.25)
                    .max(wrap(body - f.from_yaw).abs() / 0.8)
                    .clamp(0.4, 1.0);
                lift = tune.lift * size * (std::f64::consts::PI * f.t).sin();
                if f.t >= 1.0 {
                    (f.t, f.at, f.yaw) = (-1.0, ankle, body);
                    (point, yaw, lift) = (ankle, body, 0.0);
                }
            } else {
                let lag = wrap(body - f.yaw);
                if lag.abs() > MOST_TURN {
                    f.yaw = wrap(body - MOST_TURN.copysign(lag));
                    yaw = f.yaw;
                }
            }
            f.turn = wrap(yaw - body);
            f.shift = Vec3::new(point.x - ankle.x, 0.0, point.z - ankle.z);
            self.feet[k] = f;
            let shift = Vec3::new(f.shift.x, lift as f32, f.shift.z);
            if (shift.length_squared() as f64) >= 1e-10 {
                let knee = knees[k];
                let ankle_s = knee.xform(leg.end_local);
                let ahead = to_figure.affine_inverse().basis_xform(crate::FORWARD);
                self.pin(p, &leg, &knee, ankle_s, to_world, &to_skel, shift, ahead);
            }
            self.turn_foot(p, &leg, to_world, f.turn);
        }
    }
}
