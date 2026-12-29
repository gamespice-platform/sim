//! The foot hold's last word: after the legs were smoothed, a planted foot is drawn where it came down.
//!
//! [`Legs::hold_feet`] pins the clip's foot, but smoothing the joints afterwards ([`crate::TurnLimit::follow`])
//! moves the drawn foot off that pin and under the floor. [`Legs::last_word`] puts it back on the drawn legs.

use crate::plan::{self, Aim, Plan};
use crate::track::{Knee, Track, TrackTune, wide};
use crate::{
    BODY_RAISE, FORWARD, FloorLeg, LEGS, Legs, Pose, TurnLimit, UP, chain_pose, flat_length,
    limit_length, move_toward, pin_to,
};
use gs_sim_math::{Quat, Vec3, Xform, basis_from_quat, quat_mul, quat_normalized};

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
    /// How high over the floor a held foot is drawn at most, metres: as low as posed, some frames late like the leg.
    /// The clip's own heel comes up while the foot still stands, and one drawn as high as that at once hovers.
    rests: f64,
    /// The upper and lower bone as last drawn; none before the first call and after [`Legs::drop_word`].
    tracks: Option<[Track; 2]>,
    /// The shoe's own turn as last drawn ([`Legs::last_shoes`]).
    shoe: Option<Track>,
    /// How the knee bends, from the last pose bent enough to tell.
    knee: Option<Knee>,
    /// The ankle as last drawn, in the world, and the seconds it has been stopping on a new hold; [`STOPPING`] once
    /// it stands.
    seen: Option<Vec3>,
    stopping: f64,
    /// The ankle's height over the floor as last drawn, metres; its speed along the ground, metres a second; and
    /// whether it was lifted since it last stood.
    low: f64,
    fast: f64,
    coming: bool,
    /// How high it is kept off the floor while it travels, metres ([`DrawnFoot::step_clear`]).
    clear: f64,
    /// Seconds left in which it is lifted because its hold just ended ([`LEAVES`]).
    leaving: f64,
    /// Its hold is out of [`LastWord::reach`]: it goes along with the leg, held or not.
    dragged: bool,
    /// How the upper and lower bone's smoothed pose turns to each of the next two frames ([`Legs::word_from`]).
    ahead: Option<[[Quat; 2]; 2]>,
    /// What the last frame's [`Plan`] left to turn.
    plan: Option<plan::Turns>,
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
    /// Whether it strides without being carried ([`crate::TurnLimit::on_the_spot`]): its feet slide back under it and
    /// have no place in the world to stand on.
    pub on_the_spot: bool,
}

/// A foot this far off its hold was moved, not walked, metres.
const JUMPED: f64 = 1.0;

/// An ankle coming down is slowed within about this height of the floor, metres; stopped dead it kinks the knee.
const SOFT: f64 = 0.012;

/// A leg that cannot speed up fast enough to stay out of the floor has the body carry it from this far in it, metres
/// ([`Legs::raise_body`]).
const SUNK: f64 = 0.002;

/// Deeper than this the body is lifted at once, metres: a body half a centimetre up does not show, a knee bent for it does.
const SUNK_LIFTS: f64 = 0.004;

/// The farthest an ankle is drawn in the floor while the leg and the body catch up, metres: past it the leg is lifted
/// at once, which snaps a straight knee by tens of degrees.
const SUNK_MOST: f64 = 0.02;

/// The seconds a foot that came down may take to stop, and the speed it stands at, metres a second. Until then its
/// hold is where it is drawn: a leg that cannot stop in one frame would run past a fixed hold and slide back to it.
const STOPPING: f64 = 0.07;
const STANDS: f64 = 0.3;

/// A foot that comes down still travelling is kept this high until it slows, metres, all of it from [`SKIM_SPEED`]
/// metres a second: smoothing brings the leg over its plant some frames late, and a foot set down before that scuffs
/// along the floor. It counts as lifted from [`SKIM_FROM`] metres.
const SKIM: f64 = 0.032;
const SKIM_SPEED: f64 = 0.7;
const SKIM_FROM: f64 = 0.05;

/// A foot swinging forward low, one that leaves a stand say, is lifted to [`SKIM`] this fast, metres a second: the
/// smoothing takes the pose's own small lift away and the foot would be dragged a whole step. It swings when it is
/// faster than the body by [`SWINGS`] metres a second, wholly by twice that; one that only goes along with the body
/// (a slide) stays down.
const RISE: f64 = 1.2;
const SWINGS: f64 = 0.3;

/// Seconds a foot is lifted for once its hold ends under a moving body, before it is fast enough to count as swinging:
/// a leg let go far behind straightens as it starts forward and would press the foot into the floor.
const LEAVES: f64 = 0.05;

/// How fast [`DrawnFoot::clear`] is let down, in root metres a second: a knee's bend goes with the root of how much
/// shorter it makes the leg, so this turns the knee evenly.
const SETTLES: f64 = 2.2;

/// Above this many metres a second the body runs, and a planted foot is down for a few frames only. By how much faster
/// it goes than this, cubed, a foot may still travel when it is set down; it is let down by the square of it sooner, and
/// kept less high by the root of it. Without this a sprinter never touched the floor.
const RUNS: f64 = 3.0;

/// How fast a held foot is drawn down onto the floor, metres a second.
const DOWN: f64 = 0.9;

/// Under this many metres a second the body stands, and its legs are drawn without a [`Plan`].
const PLANS: f64 = 0.05;
/// Frames this long, seconds, are not planned: two of them are longer than a foot stands.
const PLANS_UNDER: f64 = 0.04;
/// From here a planted foot is held stiller than its pose, metres a second: wholly at [`HOLDS_BY`] more.
const HOLDS_FROM: f64 = 0.5;
const HOLDS_BY: f64 = 1.0;
/// An ankle that will be this low is planned as planted, metres.
const NEAR: f64 = 0.04;

/// A pose with one leg's two bones turned otherwise.
struct Turned<'a, P> {
    base: &'a P,
    bones: [i32; 2],
    rots: [Quat; 2],
}

impl<P: Pose> Pose for Turned<'_, P> {
    fn parent(&self, bone: i32) -> i32 {
        self.base.parent(bone)
    }
    fn pose(&self, bone: i32) -> Xform {
        let mut pose = self.base.pose(bone);
        if let Some(n) = self.bones.iter().position(|&b| b == bone) {
            pose.rows = basis_from_quat(self.rots[n]);
        }
        pose
    }
    fn rot(&self, bone: i32) -> Quat {
        match self.bones.iter().position(|&b| b == bone) {
            Some(n) => self.rots[n],
            None => self.base.rot(bone),
        }
    }
    fn set_rot(&mut self, bone: i32, q: Quat) {
        if let Some(n) = self.bones.iter().position(|&b| b == bone) {
            self.rots[n] = q;
        }
    }
    fn set_pos(&mut self, _bone: i32, _at: Vec3) {}
}

/// What is known of a leg in a frame to come.
struct Next {
    /// How far the body goes until then.
    goes: Vec3,
    /// The floor in the figure, and the height an ankle has over it.
    floor: Option<f64>,
    under: f64,
    /// Where the foot is held by then, or how far it is still off its leg; and how much higher it is held.
    holds: Option<Vec3>,
    off: Vec3,
    held: f32,
}

/// How far an ankle `under` its height is lifted: all of it well under, none well over, [`SOFT`] metres of blend.
fn lifted(under: f64) -> f64 {
    if under > 20.0 * SOFT {
        return under;
    }
    SOFT * (under / SOFT).exp().ln_1p()
}

impl DrawnFoot {
    /// Steps [`DrawnFoot::clear`] for a body going `speed` metres a second. A foot coming down waits for the speed it
    /// still has, never higher than it was last drawn; one that swings low is lifted. Both are let down over some
    /// frames ([`SETTLES`]): dropped at once, a nearly straight leg runs past the floor, kicks the foot ahead and slides it back.
    fn step_clear(&mut self, speed: f64, dt: f64) {
        if !self.low.is_finite() {
            self.clear = 0.0;
            return;
        }
        let held = self.at.is_some() && !self.dragged;
        let swings = ((self.fast - speed) / SWINGS - 1.0).clamp(0.0, 1.0);
        let leaves = if self.leaving > 0.0 {
            (speed / SWINGS - 1.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.leaving -= dt;
        let lift = if held { 0.0 } else { SKIM * swings.max(leaves) };
        let brisk = (speed / RUNS).max(1.0);
        let waits = ((self.fast / brisk.powi(3) - STANDS) / (SKIM_SPEED - STANDS)).clamp(0.0, 1.0);
        let wait = if self.coming {
            SKIM * waits / brisk.sqrt()
        } else {
            0.0
        };
        let settled = (self.clear.sqrt() - SETTLES * brisk.powi(2) * dt)
            .max(0.0)
            .powi(2);
        let next = (self.clear + RISE * dt).min(lift);
        self.clear = next
            .max(settled.max(lift.min(self.clear)))
            .max(wait.min(self.low));
    }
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
                let knee = Knee::of(p.pose(leg.lower).origin, leg.end_local, p.rot(leg.lower));
                self.drawn_feet[k].knee = knee.or(self.drawn_feet[k].knee);
            }
        }
    }

    /// Forgets the drawn feet: the legs are not smoothed this frame.
    pub fn drop_word(&mut self) {
        self.drawn_feet = Default::default();
        self.sunk = 0.0;
        self.word_at = None;
    }

    /// Starts the second track of a leg that has none where the first one stood before this frame, turning as fast:
    /// getting off a wall in mid-stride it would else stop dead, or leap as the first one does. Call it before [`Legs::last_word`].
    pub fn word_from(&mut self, limit: &TurnLimit, dt: f64) {
        for (leg, foot) in self.floor_legs.iter().zip(&mut self.drawn_feet) {
            foot.ahead = if limit.tune.last_accel > 0.0 && dt > 0.0 {
                limit.coming(leg.upper, dt).zip(limit.coming(leg.lower, dt))
            } else {
                None
            }
            .map(|(upper, lower)| [upper, lower]);
            if foot.tracks.is_none()
                && let (Some(upper), Some(lower)) =
                    (limit.before(leg.upper), limit.before(leg.lower))
            {
                foot.tracks = Some([upper, lower]);
            }
        }
    }

    /// Bounds how fast each shoe's own turn speeds up, as its leg's is ([`TrackTune::last_accel`]; 0 leaves it as
    /// posed). Call it after everything that turns the shoes.
    pub fn last_shoes<P: Pose>(&mut self, p: &mut P, tune: &TrackTune, dt: f64) {
        let tune = TrackTune {
            accel: tune.last_accel,
            ..*tune
        };
        for k in 0..self.floor_legs.len().min(LEGS) {
            let (bone, rest) = (self.floor_legs[k].foot, self.floor_legs[k].foot_rest);
            if tune.accel <= 0.0 {
                self.drawn_feet[k].shoe = None;
                continue;
            }
            let pose = p.rot(bone);
            self.save_once(bone, pose);
            let shoe = self.drawn_feet[k].shoe.get_or_insert(Track::at(pose));
            let was = shoe.drawn();
            shoe.step(pose, &tune, dt);
            p.set_rot(bone, shoe.stop_folding(was, rest, pose, &tune, dt));
        }
    }

    /// Where `leg`, `bent` as it will be, has its foot in a frame to come: as [`Legs::last_word`] will put it.
    fn aim<P: Pose>(
        &self,
        mut bent: Turned<P>,
        leg: &FloorLeg,
        to_world: &Xform,
        to_figure: &Xform,
        tune: &LastWord,
        next: &Next,
    ) -> Aim {
        let knee = chain_pose(&bent, &leg.chain_lower);
        let ankle_s = knee.xform(leg.end_local);
        let low = next.floor.map_or(f64::INFINITY, |floor| {
            to_figure.xform(ankle_s).y as f64 - floor
        });
        let up = lifted(next.under - low);
        let holds = next.holds.filter(|_| low <= tune.height);
        let off = match holds {
            Some(at) => {
                let off = at - (to_world.xform(ankle_s) + next.goes);
                let off = limit_length(Vec3::new(off.x, 0.0, off.z), tune.reach as f32);
                off + UP.scale(next.held as f64 + up)
            }
            None => next.off + UP.scale(up),
        };
        if off.length() > 1e-5 {
            let ahead = to_figure.affine_inverse().basis_xform(FORWARD);
            let to_skel = to_world.affine_inverse();
            let stands = self.stands();
            pin_to(
                &mut bent, leg, &knee, ankle_s, to_world, &to_skel, off, ahead, stands,
            );
        }
        let ankle_s = chain_pose(&bent, &leg.chain_lower).xform(leg.end_local);
        let over = low + off.y as f64 - next.under;
        Aim {
            turns: bent.rots,
            ankle: to_world.xform(ankle_s) + next.goes,
            over,
            planted: holds.is_some() || (!tune.on_the_spot && over <= NEAR),
        }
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
        let mut deepest = 0.0f64;
        // How far the body goes in a frame; none when it was moved, or not drawn before.
        let goes = self
            .word_at
            .map(|was| to_world.origin - was)
            .filter(|step| (step.length() as f64) < JUMPED);
        if dt > 0.0 {
            self.word_at = Some(to_world.origin);
        }
        // The share of that across the body: a strafing leg is held no stiller than its pose, or it splits the legs.
        let sideways = goes.map_or(0.0, |step| {
            let step = to_figure.basis_xform(to_skel.basis_xform(step));
            let long = (step.x as f64).hypot(step.z as f64);
            if long > 1e-5 {
                (step.x as f64).abs() / long
            } else {
                0.0
            }
        });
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
            let floor_under = raised;
            let raised = raised + foot.clear;
            let mut wanted = false;
            if dt > 0.0 {
                // As low as posed: a leg drawn as its mean is bent where the pose's is straight.
                let posed = floor_y.get(k).map_or(low, |floor| {
                    to_figure.xform(foot.posed).y as f64 - *floor as f64
                });
                foot.rests = if foot.seen.is_none()
                    || !posed.is_finite()
                    || foot.at.is_none() && posed > SKIM_FROM
                {
                    posed
                } else {
                    let late = (dt / tune.behind.max(dt)).min(1.0);
                    posed.min(foot.rests + (posed - foot.rests) * late)
                };
                wanted = !tune.on_the_spot && (self.holds[k].is_some() || self.stands_on(k));
                foot.since = if wanted { 0.0 } else { foot.since + dt };
                let stays = !tune.on_the_spot
                    && foot.at.is_some()
                    && foot.since <= tune.behind
                    && !self.gait.swung[k];
                if low <= tune.height && (wanted || stays) {
                    let at = foot.at.unwrap_or(ankle + foot.off);
                    let mut off = Vec3::new(at.x - ankle.x, 0.0, at.z - ankle.z);
                    if off.length() as f64 > JUMPED {
                        off = Vec3::default();
                    }
                    foot.dragged = off.length() as f64 > tune.reach;
                    off = limit_length(off, tune.reach as f32);
                    foot.at = Some(ankle + off);
                    let down = low.min(foot.rests).max(raised) - low - lifted(raised - low);
                    let step = DOWN * dt;
                    let was = foot.off.y as f64;
                    off.y = down.clamp(was - step, was + step) as f32;
                    foot.off = off;
                    foot.letting = off.length() as f64 / tune.release.max(0.001);
                } else {
                    if foot.at.is_some() {
                        foot.leaving = LEAVES;
                    }
                    foot.at = None;
                    foot.stopping = 0.0;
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
            let mut track_tune = tune.track.at_speed(foot.at.is_some(), tune.speed);
            if foot.at.is_none() {
                // Only a stride is hurried: a leg the floor lifts under a standing body bends as its track does.
                let strides = (tune.speed / SWINGS - 1.0).clamp(0.0, 1.0);
                let low = ((foot.clear - foot.low) / SKIM).clamp(0.0, 1.0);
                track_tune = track_tune.swung(low * strides);
            }
            let capped = track_tune.last_accel > 0.0;
            let track_tune = track_tune.last();
            let mut tracks = foot.tracks.unwrap_or(smoothed.map(Track::at));
            let plans = if capped && dt > 0.0 && dt < PLANS_UNDER && tune.speed > PLANS {
                foot.ahead.zip(goes)
            } else {
                None
            };
            let turns = plans.map(|(ahead, goes)| {
                let next = [0, 1].map(|n: usize| {
                    let turned =
                        [0, 1].map(|b| quat_normalized(quat_mul(ahead[b][n], smoothed[b])));
                    let late = (n + 1) as f64 * dt;
                    let holds = foot
                        .at
                        .filter(|_| wanted || foot.since + late <= tune.behind);
                    let to_go = (foot.off.length() as f64 - foot.letting * late).max(0.0);
                    let off = limit_length(foot.off, to_go as f32);
                    let next = Next {
                        goes: goes.scale((n + 1) as f64),
                        floor: floor_y.get(k).map(|floor| *floor as f64),
                        under: floor_under,
                        holds,
                        off,
                        held: foot.off.y,
                    };
                    let bent = Turned {
                        base: &*p,
                        bones,
                        rots: turned,
                    };
                    self.aim(bent, &leg, to_world, to_figure, tune, &next)
                });
                let high = low + foot.off.y as f64;
                let [upper, lower] = &tracks;
                let hip = chain_pose(p, &leg.chain_upper);
                let knee = chain_pose(p, &leg.chain_lower);
                let ankle = knee.xform(leg.end_local);
                let along = |x: &Xform| {
                    [Vec3::new(1.0, 0.0, 0.0), UP, Vec3::new(0.0, 0.0, 1.0)]
                        .map(|axis| wide(x.basis_xform(axis)))
                };
                let axes = |chain: &[i32]| {
                    let parents = &chain[..chain.len().saturating_sub(1)];
                    along(&chain_pose(p, parents))
                };
                let seen = to_world.xform(ankle);
                let now = Aim {
                    turns: bones.map(|b| p.rot(b)),
                    ankle: seen,
                    over: high - floor_under,
                    planted: foot.at.is_some() || (!tune.on_the_spot && high < NEAR),
                };
                let plan = Plan {
                    aims: [now, next[0], next[1]],
                    drawn: [upper.drawn(), lower.drawn()],
                    turning: [upper.turning(dt), lower.turning(dt)],
                    moves: [
                        plan::moved(axes(&leg.chain_upper), wide(ankle - hip.origin)),
                        plan::moved(axes(&leg.chain_lower), wide(ankle - knee.origin)),
                    ],
                    world: along(to_world),
                    up: floor_y.get(k).map(|_| along(to_figure).map(|axis| axis[1])),
                    seen: foot
                        .seen
                        .filter(|was| ((seen - *was).length() as f64) < JUMPED),
                    goes: ((tune.speed - HOLDS_FROM) / HOLDS_BY).clamp(0.0, 1.0) * (1.0 - sideways),
                    most: track_tune.last_accel * dt * dt,
                };
                plan.solve(&foot.plan.unwrap_or_default())
            });
            for (n, (track, bone)) in tracks.iter_mut().zip(bones).enumerate() {
                let was = track.drawn();
                let mut q = match &turns {
                    Some(turns) => {
                        let turn = crate::track::add(track.turning(dt), plan::first(turns, n));
                        track.turn_by(turn, p.rot(bone), dt)
                    }
                    None => track.step(p.rot(bone), &track_tune, dt),
                };
                if let Some(knee) = foot.knee.filter(|_| bone == leg.lower && capped) {
                    q = track.stop_straight(was, &knee, &track_tune, dt);
                }
                p.set_rot(bone, q);
            }
            // The body carries what the smoothing leaves in the floor; the knee bends at once only for the rest.
            if let Some(floor) = floor_y.get(k) {
                let knee = chain_pose(p, &leg.chain_lower);
                let ankle_s = knee.xform(leg.end_local);
                let under = floor_under - (to_figure.xform(ankle_s).y as f64 - *floor as f64);
                deepest = deepest.max(under.min(SUNK_MOST));
                let under = under - SUNK_MOST;
                if under > 0.0 {
                    let ahead = to_figure.affine_inverse().basis_xform(FORWARD);
                    let up = UP.scale(under);
                    self.pin(p, &leg, &knee, ankle_s, to_world, &to_skel, up, ahead);
                    for (track, bone) in tracks.iter_mut().zip(bones) {
                        track.draw(p.rot(bone));
                    }
                }
            }
            let ankle_s = chain_pose(p, &leg.chain_lower).xform(leg.end_local);
            let drawn = to_world.xform(ankle_s);
            let foot = &mut self.drawn_feet[k];
            let step = foot.seen.map_or(Vec3::default(), |was| drawn - was);
            let fast = flat_length(step.x as f64, step.z as f64) as f64 / dt.max(1e-6);
            if dt > 0.0 && foot.at.is_some() && foot.stopping < STOPPING {
                foot.stopping += dt;
                if fast <= STANDS {
                    foot.stopping = STOPPING;
                }
                foot.at = Some(drawn);
            }
            if dt > 0.0 {
                foot.fast = fast;
                foot.low = floor_y.get(k).map_or(f64::INFINITY, |floor| {
                    to_figure.xform(ankle_s).y as f64 - *floor as f64 - floor_under
                });
                foot.coming = foot.low >= SKIM_FROM || (foot.coming && fast > STANDS);
                if tune.on_the_spot {
                    // Its speed over the floor is not known: nothing is lifted for it.
                    foot.clear = 0.0;
                    foot.leaving = 0.0;
                    foot.coming = false;
                } else {
                    foot.step_clear(tune.speed, dt);
                }
            }
            foot.seen = Some(drawn);
            foot.tracks = Some(tracks);
            foot.plan = turns.map(|turns| plan::shifted(&turns));
        }
        if dt > 0.0 {
            self.sunk = (deepest - SUNK).max(0.0);
            let lift = (deepest - SUNK_LIFTS).min(BODY_RAISE - self.raised);
            if lift > 0.0 {
                self.lift_root(p, to_figure, lift);
                self.raised += lift;
                for foot in &mut self.drawn_feet {
                    foot.low += lift;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{floor_leg, leg};
    use crate::{global_pose, quat_axis_angle, quat_dot};
    use gs_sim_math::Quat;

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
    fn a_leg_off_the_wall_goes_on_turning_in_its_second_track() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![1, 2], vec![false, false]);
        limit.tune.accel = 471.0;
        legs.word_from(&limit, DT);
        assert!(
            legs.drawn_feet[0].tracks.is_none(),
            "nothing to go on from yet"
        );
        let mut was = p.rot(1);
        for n in 0..20 {
            was = p.rot(1);
            limit.restore(Some(&mut p));
            let q = quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), 0.05 * n as f32);
            p.set_rot(1, q);
            p.set_rot(2, q);
            limit.follow(&mut p, 12.0, DT, -1.0, &[]);
        }
        legs.word_from(&limit, DT);
        let [upper, _] = legs.drawn_feet[0].tracks.unwrap();
        let turn = |a: Quat, b: Quat| 2.0 * quat_dot(a, b).abs().min(1.0).acos();
        // One frame back it stood where it was drawn a frame ago, and that was a real turn.
        assert!(turn(upper.drawn(), was) < 1e-3);
        assert!(turn(upper.drawn(), p.rot(1)) > 0.03);
    }

    /// How far a walking body's planted foot slides over eight strides, metres, and whether its leg was planned.
    fn slid(plans: bool, speed: f64) -> (f64, bool) {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let track = TrackTune {
            accel: 27000f64.to_radians(),
            brake: 0.3,
            window: 0.065,
            last_accel: 4000f64.to_radians(),
            ..TrackTune::default()
        };
        let tune = LastWord {
            height: 0.12,
            reach: 0.3,
            release: 0.1,
            behind: 0.03,
            speed,
            track,
            ..LastWord::default()
        };
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![1, 2], vec![false, false]);
        limit.tune = track;
        if !plans {
            limit.tune.last_accel = 0.0;
        }
        let (mut body, mut was) = (0.0f64, 0.0f64);
        let (mut slid, mut planned) = (0.0, false);
        let mut seen: Option<Vec3> = None;
        for n in 0..240 {
            // Eighteen frames down and going back under the body, twelve swinging forward with a bent knee.
            let at = n % 30;
            let down = at < 18;
            let (turn, bend) = if down {
                (0.35 - 0.7 * at as f64 / 18.0, 0.0)
            } else {
                let half = std::f64::consts::PI * (at - 18) as f64 / 12.0;
                (-0.35 * half.cos(), -0.9 * half.sin())
            };
            p.set_rot(1, quat_axis_angle(x, turn as f32));
            p.set_rot(2, quat_axis_angle(x, bend as f32));
            let z = -0.9 * turn.sin();
            body -= if down && at > 0 { z - was } else { 0.035 };
            was = z;
            let mut world = Xform::IDENTITY;
            let mut figure = Xform::IDENTITY;
            figure.origin.y = (0.9 * turn.cos() - 1.0) as f32;
            world.origin = Vec3::new(0.0, figure.origin.y, body as f32);
            legs.holds[0] = down.then_some(Vec3::default());
            limit.follow(&mut p, 12.0, DT, -1.0, &[]);
            legs.save_legs(&p);
            legs.word_from(&limit, DT);
            legs.last_word(&mut p, &world, &figure, &[0.0; 2], 0.0, &tune, DT);
            planned |= legs.drawn_feet[0].plan.is_some();
            let now = ankle(&p, &world);
            if let Some(was) = seen.filter(|_| down && at > 4 && n >= 30) {
                slid += (now.z - was.z).abs() as f64;
            }
            seen = Some(now);
            legs.restore(&mut p);
            limit.restore(Some(&mut p));
        }
        (slid, planned)
    }

    #[test]
    fn a_planned_leg_slides_its_planted_foot_less() {
        let (plain, none) = slid(false, 2.1);
        let (planned, some) = slid(true, 2.1);
        println!("slid {plain:.3} m plain, {planned:.3} m planned");
        assert!(some && !none);
        assert!(planned < plain, "{planned} against {plain}");
        let (stood, none) = slid(true, 0.01);
        assert!(!none, "a standing body's legs are not planned");
        assert_eq!(stood, slid(false, 0.01).0);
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
    fn a_foot_that_comes_down_moving_stops_without_sliding_back() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let world = Xform::IDENTITY;
        let floor = ankle(&p, &world).y;
        let tune = LastWord {
            height: 0.3,
            reach: 0.3,
            release: 0.1,
            track: TrackTune {
                accel: 27000f64.to_radians(),
                brake: 0.3,
                ..TrackTune::default()
            },
            ..LastWord::default()
        };
        // The leg swings at 6 degrees a frame and is held from the sixth on, where the pose stops dead.
        let turn = 6f32.to_radians();
        let mut at = Vec::new();
        for n in 0..24 {
            let swung = (n.min(6) as f32 - 6.0) * turn;
            p.set_rot(0, quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), swung));
            legs.holds[0] = (n >= 6).then_some(Vec3::default());
            legs.save_legs(&p);
            legs.last_word(&mut p, &world, &world, &[floor; 2], 0.0, &tune, DT);
            at.push(ankle(&p, &world).z);
            legs.restore(&mut p);
        }
        let ahead = (at[5] - at[4]).signum();
        let farthest = at.iter().fold(f32::MIN, |a, z| a.max(z * ahead));
        assert!(
            farthest - at[23] * ahead < 0.01,
            "slid back {} {at:?}",
            farthest - at[23] * ahead
        );
    }

    #[test]
    fn a_foot_still_travelling_is_not_set_down() {
        let foot = DrawnFoot {
            coming: true,
            low: 0.1,
            fast: 3.0,
            ..DrawnFoot::default()
        };
        // A body that keeps up with the foot: only its landing counts.
        let clear = |mut foot: DrawnFoot| {
            foot.step_clear(3.0, DT);
            foot.clear
        };
        assert_eq!(clear(foot), SKIM);
        assert_eq!(clear(DrawnFoot { fast: 0.2, ..foot }), 0.0, "it stands");
        assert_eq!(clear(DrawnFoot { low: 0.01, ..foot }), 0.01, "never lifted");
        let left = DrawnFoot {
            coming: false,
            ..foot
        };
        assert_eq!(clear(left), 0.0, "a foot leaving");
        // It stopped: let down over some frames, not dropped.
        let mut stood = DrawnFoot {
            fast: 0.1,
            clear: SKIM,
            ..foot
        };
        stood.step_clear(3.0, DT);
        assert!(stood.clear > 0.5 * SKIM && stood.clear < SKIM);
        (0..5).for_each(|_| stood.step_clear(3.0, DT));
        assert_eq!(stood.clear, 0.0);
    }

    #[test]
    fn a_sprinter_s_foot_reaches_the_floor_while_it_is_down() {
        // It comes in at 6 m/s and is down for four frames.
        let frames_up = |speed: f64| {
            let mut foot = DrawnFoot {
                at: Some(Vec3::default()),
                coming: true,
                low: 0.04,
                fast: 6.0,
                ..DrawnFoot::default()
            };
            foot.step_clear(speed, DT);
            assert!(foot.clear > 0.015, "still travelling: {}", foot.clear);
            foot.fast = 1.5;
            (0..20)
                .take_while(|_| {
                    foot.low = foot.clear;
                    foot.step_clear(speed, DT);
                    foot.clear > 0.002
                })
                .count()
        };
        assert!(frames_up(6.5) <= 1, "{}", frames_up(6.5));
        assert_eq!(frames_up(3.0), 20, "a jogger's waits until it slows");
    }

    #[test]
    fn a_low_foot_that_swings_is_lifted_and_one_that_rides_along_is_not() {
        let after = |fast: f64, speed: f64| {
            let mut foot = DrawnFoot {
                low: 0.005,
                fast,
                ..DrawnFoot::default()
            };
            let mut was = 0.0;
            for _ in 0..12 {
                foot.step_clear(speed, DT);
                assert!((foot.clear - was).abs() <= RISE * DT + 1e-9);
                was = foot.clear;
            }
            was
        };
        assert!((after(3.6, 2.6) - SKIM).abs() < 1e-9, "swinging");
        let mut landing = DrawnFoot {
            at: Some(Vec3::default()),
            low: 0.005,
            fast: 3.6,
            ..DrawnFoot::default()
        };
        landing.step_clear(2.6, DT);
        assert_eq!(landing.clear, 0.0, "stopping on its hold");
        landing.dragged = true;
        landing.step_clear(2.6, DT);
        assert!(landing.clear > 0.0, "out of its hold's reach");
        assert_eq!(after(8.0, 8.0), 0.0, "sliding with the body");
        assert_eq!(after(0.0, 2.6), 0.0, "standing while the body leaves");
        let let_go = |speed: f64| {
            let mut foot = DrawnFoot {
                low: 0.02,
                leaving: LEAVES,
                ..DrawnFoot::default()
            };
            foot.step_clear(speed, DT);
            foot.clear
        };
        assert!(let_go(2.6) > 0.01, "let go under a moving body");
        assert_eq!(let_go(0.0), 0.0, "let go where it stands");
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
            assert!(under < SUNK_MOST + 1e-3, "{n}: {under}");
            assert!(n < 12 || under < SUNK, "{n}: {under}");
            legs.restore(&mut p);
        }
    }

    #[test]
    fn a_shoe_that_is_flicked_speeds_up_no_faster_than_its_leg() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let foot = floor_leg().foot;
        let rest = p.rot(foot);
        let flicked = quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), 0.6);
        let mut tune = TrackTune {
            brake: 0.6,
            last_accel: 28000f64.to_radians(),
            ..TrackTune::default()
        };
        legs.last_shoes(&mut p, &tune, DT);
        assert!(quat_dot(p.rot(foot), rest).abs() > 0.99999);
        let most = tune.last_accel * DT * DT + 1e-3;
        let (mut at, mut speed) = (0.0, 0.0);
        for n in 0..40 {
            p.set_rot(foot, flicked);
            legs.last_shoes(&mut p, &tune, DT);
            let a = crate::quat_angle_to(rest, p.rot(foot)) as f64;
            assert!((a - at - speed).abs() <= most, "{n}: {a} after {at}");
            speed = a - at;
            at = a;
        }
        assert!(quat_dot(p.rot(foot), flicked).abs() > 0.99999);
        // 0 leaves it as posed, and starts afresh.
        tune.last_accel = 0.0;
        p.set_rot(foot, rest);
        legs.last_shoes(&mut p, &tune, DT);
        assert_eq!(p.rot(foot), rest);
        assert!(legs.drawn_feet[0].shoe.is_none());
    }

    #[test]
    fn a_shoe_whose_pose_turns_back_does_not_swing_on_and_fold() {
        let mut p = leg();
        let foot = floor_leg().foot;
        let rest = p.rot(foot);
        let mut legs = Legs {
            floor_legs: vec![FloorLeg {
                foot_rest: rest,
                ..floor_leg()
            }],
            ..Legs::default()
        };
        let tune = TrackTune {
            brake: 0.6,
            last_accel: 28000f64.to_radians(),
            ..TrackTune::default()
        };
        let most = tune.last_accel * DT * DT + 1e-3;
        let (mut at, mut speed, mut farthest) = (0.0f64, 0.0f64, 0.0f64);
        for n in 0..40 {
            // Out to 36 degrees at 12 a frame, and back at once as fast.
            let out: f64 = [0.0, 12.0, 24.0, 36.0, 24.0, 12.0][n % 6];
            p.set_rot(
                foot,
                quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), out.to_radians() as f32),
            );
            legs.last_shoes(&mut p, &tune, DT);
            let a = crate::track::turn_of(quat_mul(
                p.rot(foot),
                [-rest[0], -rest[1], -rest[2], rest[3]],
            ))[0];
            assert!((a - at - speed).abs() <= most, "{n}: {a} after {at}");
            (speed, at) = (a - at, a);
            farthest = farthest.max(a.to_degrees());
        }
        assert!(farthest < 38.5, "{farthest}");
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
