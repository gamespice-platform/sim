//! The foot hold's last word: after the legs were smoothed, a planted foot is drawn where it came down.
//!
//! [`Legs::hold_feet`] pins the clip's foot, but smoothing the joints afterwards ([`crate::TurnLimit::follow`])
//! moves the drawn foot off that pin and under the floor. [`Legs::last_word`] puts it back on the drawn legs.

use crate::track::{Track, TrackTune};
use crate::{
    FORWARD, FloorLeg, LEGS, Legs, Pose, UP, chain_pose, flat_length, limit_length, move_toward,
};
use gs_sim_math::{Vec3, Xform};

/// A drawn foot's own hold: where it stands in the world, how far it is drawn off the smoothed leg, how fast that
/// is let out, and the seconds since the pose let go of it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DrawnFoot {
    at: Option<Vec3>,
    /// Sideways, and down onto the floor the smoothing carried it off.
    off: Vec3,
    letting: f64,
    since: f64,
    /// The ankle as posed, before the smoothing, in the skeleton's space.
    posed: Vec3,
    /// The upper and lower bone as last drawn; none before the first call and after [`Legs::drop_word`].
    tracks: Option<[Track; 2]>,
}

/// How [`Legs::last_word`] holds a drawn foot.
#[derive(Clone, Copy, Debug, Default)]
pub struct LastWord {
    /// A drawn ankle over this height is not on the floor, metres.
    pub height: f64,
    /// The farthest a foot is drawn off its smoothed leg, metres.
    pub reach: f64,
    /// Seconds a foot takes back onto its leg once it is let go.
    pub release: f64,
    /// Seconds a foot still low is held on after the pose let go: how far the drawn legs run behind it.
    pub behind: f64,
    /// How fast the corrected leg may speed up: near a straight leg a centimetre at the ankle is tens of degrees at
    /// the knee. `accel` 0 draws the correction at once.
    pub track: TrackTune,
    /// How fast the body moves along the ground, for [`TrackTune::at_speed`].
    pub speed: f64,
}

/// A foot this far off its hold was moved, not walked, metres.
const JUMPED: f64 = 1.0;

/// An ankle coming down is slowed within about this height of the floor, metres; stopped dead it kinks the knee.
const SOFT: f64 = 0.012;

/// A leg that cannot speed up fast enough to stay out of the floor is lifted at once when this far in it, metres.
const SUNK: f64 = 0.004;

/// How fast a held foot is drawn down onto the floor, metres a second.
const DOWN: f64 = 0.9;

/// How far an ankle `under` its height is lifted: all of it well under, none well over, [`SOFT`] metres of blend.
fn lifted(under: f64) -> f64 {
    if under > 20.0 * SOFT {
        return under;
    }
    SOFT * (under / SOFT).exp().ln_1p()
}

impl Legs {
    /// Notes the legs' rotations as they are, for [`Legs::restore`], before something else draws them.
    pub fn save_legs<P: Pose>(&mut self, p: &P) {
        for k in 0..self.floor_legs.len() {
            for bone in [self.floor_legs[k].upper, self.floor_legs[k].lower] {
                self.save_once(bone, p.rot(bone));
            }
            if k < LEGS {
                let leg = &self.floor_legs[k];
                self.drawn_feet[k].posed = chain_pose(p, &leg.chain_lower).xform(leg.end_local);
            }
        }
    }

    /// Forgets the drawn feet: the legs are not smoothed this frame.
    pub fn drop_word(&mut self) {
        self.drawn_feet = Default::default();
    }

    /// Draws each foot the pose has planted where the drawn foot came down, and no ankle under the floor. Without
    /// `floor_y` (off the floor) every foot is let go. Call it last, after [`Legs::save_legs`].
    #[allow(clippy::too_many_arguments)]
    pub fn last_word<P: Pose>(
        &mut self,
        p: &mut P,
        to_world: &Xform,
        to_figure: &Xform,
        floor_y: &[f32],
        raised: f64,
        tune: &LastWord,
        dt: f64,
    ) {
        let to_skel = to_world.affine_inverse();
        for k in 0..self.floor_legs.len().min(LEGS) {
            let leg: FloorLeg = self.floor_legs[k].clone();
            let bones = [leg.upper, leg.lower];
            if dt <= 0.0 && tune.track.accel > 0.0 {
                // No time went by: the legs as last drawn, or as posed.
                for (track, bone) in self.drawn_feet[k].tracks.iter().flatten().zip(bones) {
                    p.set_rot(bone, track.drawn());
                }
                continue;
            }
            let smoothed = bones.map(|b| p.rot(b));
            let knee = chain_pose(p, &leg.chain_lower);
            let ankle_s = knee.xform(leg.end_local);
            let ankle = to_world.xform(ankle_s);
            let low = floor_y.get(k).map_or(f64::INFINITY, |floor| {
                to_figure.xform(ankle_s).y as f64 - *floor as f64
            });
            let mut foot = self.drawn_feet[k];
            if dt > 0.0 {
                let wanted = self.holds[k].is_some() || self.stands_on(k);
                foot.since = if wanted { 0.0 } else { foot.since + dt };
                let stays = foot.at.is_some() && foot.since <= tune.behind;
                if low <= tune.height && (wanted || stays) {
                    let at = foot.at.unwrap_or(ankle + foot.off);
                    let mut off = Vec3::new(at.x - ankle.x, 0.0, at.z - ankle.z);
                    if off.length() as f64 > JUMPED {
                        off = Vec3::default();
                    }
                    off = limit_length(off, tune.reach as f32);
                    foot.at = Some(ankle + off);
                    // As low as posed: a leg drawn as its mean is bent where the pose's is straight.
                    let posed = floor_y.get(k).map_or(low, |floor| {
                        to_figure.xform(foot.posed).y as f64 - *floor as f64
                    });
                    let down = low.min(posed).max(raised) - low - lifted(raised - low);
                    let step = DOWN * dt;
                    let was = foot.off.y as f64;
                    off.y = down.clamp(was - step, was + step) as f32;
                    foot.off = off;
                    foot.letting = off.length() as f64 / tune.release.max(0.001);
                } else {
                    foot.at = None;
                    foot.off = move_toward(foot.off, Vec3::default(), (foot.letting * dt) as f32);
                }
            }
            self.drawn_feet[k] = foot;
            let up = foot.off.y as f64 + lifted(raised - low);
            let shift = Vec3::new(foot.off.x, 0.0, foot.off.z) + UP.scale(up);
            if flat_length(shift.x as f64, shift.z as f64) as f64 + up.abs() >= 1e-5 {
                let ahead = to_figure.affine_inverse().basis_xform(FORWARD);
                self.pin(p, &leg, &knee, ankle_s, to_world, &to_skel, shift, ahead);
            }
            if tune.track.accel <= 0.0 {
                continue;
            }
            let track_tune = tune.track.at_speed(foot.at.is_some(), tune.speed);
            let mut tracks = foot.tracks.unwrap_or(smoothed.map(Track::at));
            for (track, bone) in tracks.iter_mut().zip(bones) {
                let q = track.step(p.rot(bone), &track_tune, dt);
                p.set_rot(bone, q);
            }
            // The floor comes before the smoothing.
            if let Some(floor) = floor_y.get(k) {
                let knee = chain_pose(p, &leg.chain_lower);
                let ankle_s = knee.xform(leg.end_local);
                let under = raised - SUNK - (to_figure.xform(ankle_s).y as f64 - *floor as f64);
                if under > 0.0 {
                    let ahead = to_figure.affine_inverse().basis_xform(FORWARD);
                    let up = UP.scale(under);
                    self.pin(p, &leg, &knee, ankle_s, to_world, &to_skel, up, ahead);
                    for (track, bone) in tracks.iter_mut().zip(bones) {
                        track.draw(p.rot(bone));
                    }
                }
            }
            self.drawn_feet[k].tracks = Some(tracks);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{floor_leg, leg};
    use crate::{global_pose, quat_axis_angle};

    const DT: f64 = 1.0 / 60.0;

    fn ankle(p: &impl Pose, world: &Xform) -> Vec3 {
        world.xform(global_pose(p, 2).xform(Vec3::new(0.0, -0.45, 0.0)))
    }

    #[test]
    fn a_planted_foot_stands_where_it_is_drawn_and_eases_off_without_a_jump() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let tune = LastWord {
            height: 0.3,
            reach: 0.2,
            release: 0.1,
            behind: 0.0,
            ..LastWord::default()
        };
        let mut world = Xform::IDENTITY;
        let floor = ankle(&p, &world).y;
        let upper = floor_leg().upper;
        let clip = p.rot(upper);
        let (mut stood, mut last, mut worst) = (None, None, 0.0f64);
        for n in 0..30 {
            // The body walks on; the smoothed leg swings a little of its own.
            world.origin.z -= 0.008;
            let swing = quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), 0.02 * (n % 3) as f32);
            p.set_rot(upper, swing);
            legs.holds[0] = (n < 12).then_some(Vec3::default());
            legs.save_legs(&p);
            legs.last_word(
                &mut p,
                &world,
                &Xform::IDENTITY,
                &[floor; 2],
                0.0,
                &tune,
                DT,
            );
            let at = ankle(&p, &world);
            if n < 12 {
                let from: Vec3 = *stood.get_or_insert(at);
                assert!(
                    ((at.z - from.z) as f64).abs() < 3e-3,
                    "{n}: {at:?} {from:?}"
                );
            }
            if let Some(was) = last.replace(at) {
                worst = worst.max((at - was).length() as f64);
            }
            assert!(at.y > floor - 1e-3, "{n}: {at:?}");
            legs.restore(&mut p);
            assert_eq!(p.rot(upper), swing);
        }
        p.set_rot(upper, clip);
        assert!(worst < 0.06, "{worst}");
        assert_eq!(legs.drawn_feet[0].off, Vec3::default());
    }

    #[test]
    fn a_leg_lifted_out_of_the_floor_bends_no_faster_than_its_track() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let world = Xform::IDENTITY;
        let floor = ankle(&p, &world).y;
        let accel = 27000f64.to_radians();
        let track = TrackTune {
            accel,
            brake: 0.6,
            ..TrackTune::default()
        };
        let tune = LastWord {
            track,
            ..LastWord::default()
        };
        let knee = floor_leg().lower;
        let mut turns = [0.0f64; 2];
        let mut was = p.rot(knee);
        for n in 0..30 {
            let up = (0.002 * (n as f32 - 3.0)).clamp(0.0, 0.03);
            legs.save_legs(&p);
            legs.last_word(&mut p, &world, &world, &[floor + up; 2], 0.0, &tune, DT);
            let q = p.rot(knee);
            let dot = (0..4).map(|i| (q[i] * was[i]) as f64).sum::<f64>();
            turns = [turns[1], 2.0 * dot.abs().min(1.0).acos()];
            was = q;
            let change = (turns[1] - turns[0]).abs();
            assert!(change <= accel * DT * DT * 1.02 + 2e-3, "{n}: {change}");
            if n == 29 {
                assert!((ankle(&p, &world).y - floor - up).abs() < 3e-3);
            }
            legs.restore(&mut p);
        }
    }

    #[test]
    fn no_time_draws_the_same_leg_again() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let world = Xform::IDENTITY;
        let floor = [ankle(&p, &world).y + 0.01; 2];
        let tune = LastWord {
            track: TrackTune {
                accel: 27000f64.to_radians(),
                brake: 0.6,
                ..TrackTune::default()
            },
            ..LastWord::default()
        };
        let posed = p.rot(1);
        let mut draw = |dt: f64| {
            legs.save_legs(&p);
            legs.last_word(&mut p, &world, &world, &floor, 0.0, &tune, dt);
            let drawn = [p.rot(1), p.rot(2)];
            legs.restore(&mut p);
            drawn
        };
        assert_eq!(draw(0.0)[0], posed);
        let drawn = draw(DT);
        assert_ne!(drawn[0], posed);
        assert_eq!(draw(0.0), drawn);
        assert_eq!(draw(0.0), drawn);
    }

    #[test]
    fn a_floor_that_steps_up_is_not_sunk_into_while_the_leg_speeds_up() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let world = Xform::IDENTITY;
        let floor = ankle(&p, &world).y;
        let tune = LastWord {
            track: TrackTune {
                accel: 27000f64.to_radians(),
                brake: 0.6,
                ..TrackTune::default()
            },
            ..LastWord::default()
        };
        for n in 0..20 {
            let up = if n < 3 { 0.0 } else { 0.05 };
            legs.save_legs(&p);
            legs.last_word(&mut p, &world, &world, &[floor + up; 2], 0.0, &tune, DT);
            let under = (floor + up - ankle(&p, &world).y) as f64;
            assert!(under < SUNK + 1e-3, "{n}: {under}");
            legs.restore(&mut p);
        }
    }

    #[test]
    fn a_held_foot_the_smoothing_lifted_is_drawn_down_to_its_pose() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let world = Xform::IDENTITY;
        // Knee bent as posed, so the leg can reach down again.
        let (upper, knee) = (floor_leg().upper, floor_leg().lower);
        let bend = |a: f32| quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), a);
        p.set_rot(upper, bend(0.2));
        p.set_rot(knee, bend(-0.4));
        let floor = ankle(&p, &world).y - 0.02;
        let posed = [p.rot(upper), p.rot(knee)];
        let tune = LastWord {
            height: 0.3,
            reach: 0.2,
            release: 0.1,
            ..LastWord::default()
        };
        legs.holds[0] = Some(Vec3::default());
        let mut was = None;
        for n in 0..12 {
            p.set_rot(upper, posed[0]);
            p.set_rot(knee, posed[1]);
            legs.save_legs(&p);
            p.set_rot(upper, bend(0.35));
            p.set_rot(knee, bend(-0.7));
            legs.last_word(&mut p, &world, &world, &[floor; 2], 0.0, &tune, DT);
            let over = (ankle(&p, &world).y - floor) as f64;
            if let Some(was) = was.replace(over) {
                assert!(
                    over < was + 1e-4 && was - over < DOWN * DT + 1e-3,
                    "{n}: {was} {over}"
                );
            }
            legs.restore(&mut p);
        }
        // As low as posed, never under the floor.
        assert!((was.unwrap() - 0.02).abs() < 4e-3, "{was:?}");
    }

    #[test]
    fn a_foot_under_the_floor_is_drawn_on_it() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let world = Xform::IDENTITY;
        let floor = ankle(&p, &world).y + 0.03;
        let tune = LastWord::default();
        legs.last_word(&mut p, &world, &world, &[floor; 2], 0.0, &tune, DT);
        assert!((ankle(&p, &world).y - floor).abs() < 2e-3);
    }
}
