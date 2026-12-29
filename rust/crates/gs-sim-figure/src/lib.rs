//! A drawn figure's leg and limb posing after its clip, as gs-player-char's `GSHumanoidLegs`
//! (`restore`, `apply`, `on_floor`, `hold_feet`, `step_off`, `resettle`), `GSHumanoidIk`
//! (`two_bone_to`, `global_pose`, `chain_pose`, `chain_rotation`) and `GSHumanoidTurnLimit`
//! (`step`, `restore`) do it, in the same order and precision: vector, transform and quaternion
//! maths in `f32` as the engine's, script scalars in `f64` as GDScript's, rounded to `f32` where
//! the script hands them to a vector.
//!
//! Drawing only: nothing a game simulates reads these bones. The skeleton is behind [`Pose`], so
//! the engine binding reads and writes the real one and the tests a plain list of bones.

use gs_sim_math::{
    Quat, Vec3, Xform, clampf, quat_mul, quat_normalized, quat_slerp, rotation_quaternion,
};

/// A skeleton's local poses as they are now.
pub trait Pose {
    /// The bone's parent, or -1.
    fn parent(&self, bone: i32) -> i32;
    /// The bone's local pose (`get_bone_pose`).
    fn pose(&self, bone: i32) -> Xform;
    /// The bone's local rotation (`get_bone_pose_rotation`).
    fn rot(&self, bone: i32) -> Quat;
    /// Sets the bone's local rotation (`set_bone_pose_rotation`).
    fn set_rot(&mut self, bone: i32, q: Quat);
    /// Sets the bone's local position (`set_bone_pose_position`).
    fn set_pos(&mut self, bone: i32, v: Vec3);
}

pub mod air_pose;
pub mod ankle;
mod body;
mod carry;
pub mod carry_state;
pub mod ease;
pub mod even;
pub mod floor_plan;
pub mod foot_plant;
pub mod last_word;
pub mod melee;
pub mod mind;
pub mod moves;
pub mod overlay;
mod plan;
pub mod reload;
pub mod secondary;
pub mod skin;
pub mod stand;
pub mod step_clear;
pub mod steps;
pub mod ticks;
pub mod track;
pub mod traverse;
pub mod wall_run;
pub mod worn;
pub mod wrap;
pub use body::{
    BRACE_SLACK, WALL_CONTACT, WALL_LIFT, Wall, WallLeg, aim, brace, held_turns, on_wall,
    two_bone_from, two_bone_under,
};
pub mod strike;
pub use carry::{CarryBody, CarryFrame, CarryStyle, ChestKick, body_kick, carry};

pub(crate) const IDENTITY_Q: Quat = [0.0, 0.0, 0.0, 1.0];
pub(crate) const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const FORWARD: Vec3 = Vec3::new(0.0, 0.0, -1.0);
/// `CMP_EPSILON`.
const CMP_EPSILON: f32 = 0.00001;

/// `Quaternion.inverse()`: the conjugate.
pub fn quat_inverse(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

/// `Quaternion * Vector3`.
pub fn quat_xform(q: Quat, v: Vec3) -> Vec3 {
    let u = Vec3::new(q[0], q[1], q[2]);
    let uv = u.cross(v);
    let t = times(uv, q[3]) + u.cross(uv);
    v + times(t, 2.0)
}

/// `Quaternion(axis, angle)`.
pub fn quat_axis_angle(axis: Vec3, angle: f32) -> Quat {
    let d = axis.length();
    if d == 0.0 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let s = (angle * 0.5).sin() / d;
    [axis.x * s, axis.y * s, axis.z * s, (angle * 0.5).cos()]
}

/// `Quaternion(v0, v1)`: the shortest arc from one direction to the other.
pub fn quat_arc(v0: Vec3, v1: Vec3) -> Quat {
    let n0 = v0.normalized();
    let n1 = v1.normalized();
    let d = n0.dot(n1);
    // The engine's `ALMOST_ONE` for single precision.
    if d.abs() > 0.999_999_75 {
        if d >= 0.0 {
            return IDENTITY_Q;
        }
        // `Vector3.get_any_perpendicular()`: across RIGHT, or UP when x is not the smallest.
        let (ax, ay, az) = (n0.x.abs(), n0.y.abs(), n0.z.abs());
        let pick = if ax <= ay && ax <= az {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            UP
        };
        let axis = n0.cross(pick).normalized();
        return quat_normalized([axis.x, axis.y, axis.z, 0.0]);
    }
    let c = n0.cross(n1);
    let s = ((1.0 + d) * 2.0).sqrt();
    let rs = 1.0 / s;
    // The engine's constructor ends in `normalize()`: without it the result is off by an ulp or two.
    quat_normalized([c.x * rs, c.y * rs, c.z * rs, s * 0.5])
}

/// `Quaternion.dot()`.
fn quat_dot(a: Quat, b: Quat) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

/// `Quaternion.angle_to()`.
pub fn quat_angle_to(a: Quat, b: Quat) -> f32 {
    let d = quat_dot(a, b);
    (d * d * 2.0 - 1.0).clamp(-1.0, 1.0).acos()
}

/// `b - a`, or `-b - a` when `b` is in the other hemisphere: the chord from `a` to the nearer sign of `b`.
fn quat_chord(a: Quat, b: Quat) -> Quat {
    if quat_dot(a, b) >= 0.0 {
        [b[0] - a[0], b[1] - a[1], b[2] - a[2], b[3] - a[3]]
    } else {
        [-b[0] - a[0], -b[1] - a[1], -b[2] - a[2], -b[3] - a[3]]
    }
}

pub(crate) fn times(v: Vec3, s: f32) -> Vec3 {
    Vec3::new(v.x * s, v.y * s, v.z * s)
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// `Vector2(x, y)` from two script floats, then its length (both in `f32`).
pub fn flat_length(x: f64, y: f64) -> f32 {
    let (x, y) = (x as f32, y as f32);
    (x * x + y * y).sqrt()
}

/// `Vector3.limit_length()`.
fn limit_length(v: Vec3, len: f32) -> Vec3 {
    let l = v.length();
    if l > 0.0 && len < l {
        times(v.div_scalar(l as f64), len)
    } else {
        v
    }
}

/// `Vector3.move_toward()`.
pub fn move_toward(from: Vec3, to: Vec3, delta: f32) -> Vec3 {
    let vd = to - from;
    let len = vd.length();
    if len <= delta || len < CMP_EPSILON {
        to
    } else {
        from + times(vd.div_scalar(len as f64), delta)
    }
}

/// `smoothstep(from, to, x)` in `f64`.
pub fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let s = ((x - from) / (to - from)).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// `GSHumanoidIk.global_pose`: the bone's skeleton-space transform from the local poses now.
pub fn global_pose<P: Pose>(p: &P, bone: i32) -> Xform {
    // The same products in the same order as the script's walk: identity, then root first.
    if bone < 0 {
        return Xform::IDENTITY;
    }
    global_pose(p, p.parent(bone)).mul(&p.pose(bone))
}

/// `GSHumanoidIk.chain_to`: the bones from the root down to `bone`.
pub fn chain_to(parents: impl Fn(i32) -> i32, bone: i32) -> Vec<i32> {
    let mut chain = Vec::new();
    let mut b = bone;
    while b >= 0 {
        chain.push(b);
        b = parents(b);
    }
    chain.reverse();
    chain
}

/// `GSHumanoidIk.chain_pose`.
pub fn chain_pose<P: Pose>(p: &P, chain: &[i32]) -> Xform {
    chain
        .iter()
        .fold(Xform::IDENTITY, |out, &b| out.mul(&p.pose(b)))
}

/// `GSHumanoidIk.chain_rotation`: the bone's skeleton-space rotation from the local rotations now.
pub fn chain_rotation<P: Pose>(p: &P, bone: i32) -> Quat {
    let mut q = IDENTITY_Q;
    let mut b = bone;
    while b >= 0 {
        q = quat_mul(p.rot(b), q);
        b = p.parent(b);
    }
    q
}

pub(crate) fn basis_rotation(x: &Xform) -> Quat {
    rotation_quaternion(&x.rows)
}

/// How far ahead of the hip to ankle line a solved knee sits at least, as a share of the leg.
const KNEE_AHEAD: f64 = 0.12;

/// The pole for a leg's IK, taken from the drawn knee and pushed toward `ahead` (the figure's forward
/// in skeleton space) while it is near that line or behind it: a straight leg names no knee plane, and
/// its noise bent the knee backward. With `keep` off the pole is the drawn knee's, as the scripts take it.
pub fn knee_pole(hip: Vec3, knee: Vec3, ankle: Vec3, ahead: Vec3, keep: bool) -> Vec3 {
    let span = ((knee - hip).length() + (ankle - knee).length()) as f64;
    let pole = knee - (hip + ankle).scale(0.5);
    if !keep {
        return if (pole.length_squared() as f64) < 1e-8 {
            ahead
        } else {
            pole
        };
    }
    let along = (ankle - hip).normalized();
    let front = ahead - along.scale(ahead.dot(along) as f64);
    if (front.length_squared() as f64) < 1e-8 {
        return pole;
    }
    let front = front.normalized();
    let short = KNEE_AHEAD * span - pole.dot(front) as f64;
    if short > 0.0 {
        pole + front.scale(short)
    } else {
        pole
    }
}

/// `GSHumanoidIk.two_bone_to`: turns `upper` and `lower` so the point `end_local` (in `lower`'s
/// frame) reaches `target` (skeleton space), the knee toward `pole_dir`. Returns where it reached.
pub fn two_bone_to<P: Pose>(
    p: &mut P,
    upper: i32,
    lower: i32,
    end_local: Vec3,
    target: Vec3,
    pole_dir: Vec3,
    weight: f64,
) -> Vec3 {
    let top = global_pose(p, upper);
    let mid = global_pose(p, lower);
    let a = mid.origin - top.origin;
    let b = mid.xform(end_local) - mid.origin;
    let la = a.length() as f64;
    let lb = b.length() as f64;
    let to_target = target - top.origin;
    if la < 0.0001 || lb < 0.0001 || (to_target.length() as f64) < 0.0001 {
        return mid.xform(end_local);
    }
    let reach = clampf(
        to_target.length() as f64,
        (la - lb).abs() + 0.001,
        la + lb - 0.001,
    );
    let dir = to_target.normalized();
    let along = (la * la - lb * lb + reach * reach) / (2.0 * reach);
    let side = pole_dir - dir.scale(pole_dir.dot(dir) as f64);
    let side = if (side.length_squared() as f64) > 0.000001 {
        side.normalized()
    } else {
        UP
    };
    let knee =
        top.origin + dir.scale(along) + side.scale((la * la - along * along).max(0.0).sqrt());
    let q1 = quat_arc(a.normalized(), (knee - top.origin).normalized());
    let q2 = quat_arc(
        quat_xform(q1, b).normalized(),
        (top.origin + dir.scale(reach) - knee).normalized(),
    );
    let upper_rot = quat_normalized(quat_mul(q1, basis_rotation(&top)));
    let lower_rot = quat_normalized(quat_mul(quat_mul(q2, q1), basis_rotation(&mid)));
    let parent = basis_rotation(&global_pose(p, p.parent(upper)));
    let w = clampf(weight, 0.0, 1.0) as f32;
    let up_local = quat_normalized(quat_mul(quat_inverse(parent), upper_rot));
    let low_local = quat_normalized(quat_mul(quat_inverse(upper_rot), lower_rot));
    let r = quat_slerp(p.rot(upper), up_local, w);
    p.set_rot(upper, r);
    let r = quat_slerp(p.rot(lower), low_local, w);
    p.set_rot(lower, r);
    global_pose(p, lower).xform(end_local)
}

/// One leg [`Legs`] poses: the upper and lower bones, the foot's end in the lower bone's frame
/// (the rig's foot bones hang off the root), and the root-to-upper and root-to-lower chains.
#[derive(Clone, Debug, Default)]
pub struct FloorLeg {
    pub upper: i32,
    pub lower: i32,
    pub end_local: Vec3,
    pub chain_upper: Vec<i32>,
    pub chain_lower: Vec<i32>,
    /// The foot control and the root-to-parent chain it hangs from (empty at the root).
    pub foot: i32,
    pub chain_foot: Vec<i32>,
    /// The foot's turn in the lower bone's frame at rest.
    pub end_turn: Quat,
    /// The foot's own turn at rest, off its parent; all 0 is not known.
    pub foot_rest: Quat,
}

/// Bends `leg` (its shin's pose `knee`, its ankle `ankle_s`) until its ankle is `shift` off in the world.
#[allow(clippy::too_many_arguments)]
fn pin_to<P: Pose>(
    p: &mut P,
    leg: &FloorLeg,
    knee: &Xform,
    ankle_s: Vec3,
    to_world: &Xform,
    to_skel: &Xform,
    shift: Vec3,
    ahead: Vec3,
    stands: bool,
) {
    let ankle = to_world.xform(ankle_s);
    let hip_s = chain_pose(p, &leg.chain_upper).origin;
    let pole = knee_pole(hip_s, knee.origin, ankle_s, ahead, stands);
    let knee_w = to_world.xform(knee.origin);
    let hip_w = to_world.xform(hip_s);
    let span = knee_w.distance_to(hip_w) as f64 + knee_w.distance_to(ankle) as f64;
    let target = within_leg(hip_w, ankle + shift, span);
    two_bone_to(
        p,
        leg.upper,
        leg.lower,
        leg.end_local,
        to_skel.xform(target),
        pole,
        1.0,
    );
}

/// One figure's legs, as `GSHumanoidLegs` (the parts that pose bones).
#[derive(Clone, Debug)]
pub struct Legs {
    /// Up to two legs, left then right; set by the caller per skeleton.
    pub floor_legs: Vec<FloorLeg>,
    saved: Vec<(i32, Quat)>,
    /// `apply`'s root and its position as the clip left it, until `restore` puts it back.
    saved_root_at: Option<(i32, Vec3)>,
    holds: [Option<Vec3>; 2],
    held: [Vec3; 2],
    letting: [f64; 2],
    was: [Vec3; 2],
    gait: step_clear::Gait,
    off: [f64; 2],
    off_from: [Vec3; 2],
    stepped: [bool; 2],
    armed: bool,
    stand: stand::StandTune,
    feet: [stand::StandFoot; 2],
    unwind: [f64; 2],
    /// The body's heading at the last standing step.
    stood_yaw: Option<f64>,
    /// How far past its slack [`Legs::last_word`] left a drawn ankle in the floor last frame, in meters.
    sunk: f64,
    /// How far [`Legs::raise_body`] holds the body up, in meters, and how fast that is changing.
    raised: f64,
    raising: f64,
    step: step_clear::StepTune,
    /// How far each foot is up its [`step_clear::StepTune::clearance`], 0 to 1.
    cleared: [f64; 2],
    drawn_feet: [last_word::DrawnFoot; 2],
    /// Where the body was in the world at the last [`Legs::last_word`].
    word_at: Option<Vec3>,
    ankles: ankle::Ankles,
}

impl Default for Legs {
    fn default() -> Self {
        let inf = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        Self {
            floor_legs: Vec::new(),
            saved: Vec::new(),
            saved_root_at: None,
            holds: [None, None],
            held: [Vec3::default(); 2],
            letting: [0.0; 2],
            was: [inf; 2],
            gait: Default::default(),
            off: [-1.0; 2],
            off_from: [Vec3::default(); 2],
            stepped: [false; 2],
            armed: false,
            stand: Default::default(),
            feet: Default::default(),
            unwind: [0.0; 2],
            stood_yaw: None,
            sunk: 0.0,
            raised: 0.0,
            raising: 0.0,
            step: Default::default(),
            cleared: [0.0; 2],
            drawn_feet: Default::default(),
            word_at: None,
            ankles: ankle::Ankles::default(),
        }
    }
}

/// The legs a figure has (`GSHumanoidLegs.LEGS`).
pub const LEGS: usize = 2;

/// The most [`Legs::raise_body`] lifts a body whose drawn ankle is under the floor, in meters.
pub const BODY_RAISE: f64 = 0.04;
/// How fast it lets the body back down, in meters a second.
pub const BODY_LOWER: f64 = 0.25;
/// The most its speed up or down changes, in meters a second squared.
pub const BODY_ACCEL: f64 = 10.0;

/// The farthest a foot control is drawn off the end of its leg (`GSHumanoidLegs.FOOT_STRETCH`).
pub const FOOT_STRETCH: f64 = 0.04;
/// A foot pulled in beside a wall stays this far off its plane, in meters: more than rounding.
const WALL_CLEAR: f32 = 0.002;

impl Legs {
    fn save(&mut self, bone: i32, q: Quat) {
        match self.saved.iter_mut().find(|(b, _)| *b == bone) {
            Some(s) => s.1 = q,
            None => self.saved.push((bone, q)),
        }
    }

    fn save_once(&mut self, bone: i32, q: Quat) {
        if !self.saved.iter().any(|(b, _)| *b == bone) {
            self.saved.push((bone, q));
        }
    }

    /// Puts back what the last frame's posing wrote.
    pub fn restore<P: Pose>(&mut self, p: &mut P) {
        for &(b, q) in &self.saved {
            p.set_rot(b, q);
        }
        self.saved.clear();
        if let Some((b, at)) = self.saved_root_at.take() {
            p.set_pos(b, at);
        }
    }

    /// Turns `root` by `twist` about `up` (skeleton space) and `hips` back by as much. The turn
    /// pivots at the hips, so the upper body stays over the clip's spot.
    pub fn apply<P: Pose>(&mut self, p: &mut P, root: i32, hips: i32, up: Vec3, twist: f64) {
        let r = p.rot(root);
        self.save(root, r);
        let h = p.rot(hips);
        self.save(hips, h);
        let at = p.pose(root).origin;
        self.saved_root_at = Some((root, at));
        let hips_at = global_pose(p, hips).origin;
        let turn = quat_axis_angle(up.normalized(), twist as f32);
        let rp = chain_rotation(p, p.parent(root));
        let q = quat_mul(quat_mul(quat_mul(quat_inverse(rp), turn), rp), r);
        p.set_rot(root, quat_normalized(q));
        let parent_pose = global_pose(p, p.parent(root));
        let root_at = parent_pose.xform(at);
        let pivoted = hips_at + quat_xform(turn, root_at - hips_at);
        p.set_pos(root, parent_pose.affine_inverse().xform(pivoted));
        let hp = chain_rotation(p, p.parent(hips));
        let q = quat_mul(
            quat_mul(quat_mul(quat_inverse(hp), quat_inverse(turn)), hp),
            h,
        );
        p.set_rot(hips, quat_normalized(q));
    }

    /// `GSHumanoidLegs.lowest_ankle`: the lower ankle's height over its rest height, infinite without legs.
    pub fn lowest_ankle<P: Pose>(&self, p: &P, to_figure: &Xform, floor_y: &[f32]) -> f64 {
        if floor_y.len() < LEGS {
            return f64::INFINITY;
        }
        self.floor_legs
            .iter()
            .zip(floor_y)
            .map(|(leg, &floor)| {
                let ankle = chain_pose(p, &leg.chain_lower).xform(leg.end_local);
                to_figure.xform(ankle).y as f64 - floor as f64
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// `GSHumanoidLegs.feet_on_legs`: each foot control back to within [`FOOT_STRETCH`] of its leg's end.
    pub fn feet_on_legs<P: Pose>(&self, p: &mut P) {
        self.feet_on_legs_off(p, None);
    }

    /// [`Legs::feet_on_legs`] beside this wall (skeleton space): a foot pulled in does not go through it.
    pub fn feet_on_legs_off<P: Pose>(&self, p: &mut P, wall: Option<&Wall>) {
        self.feet_within(p, FOOT_STRETCH, wall);
    }

    /// Each foot control back to within `stretch` metres of its leg's end; 0 puts it on it.
    pub fn feet_within<P: Pose>(&self, p: &mut P, stretch: f64, wall: Option<&Wall>) {
        for leg in &self.floor_legs {
            let ankle = chain_pose(p, &leg.chain_lower).xform(leg.end_local);
            let parent = chain_pose(p, &leg.chain_foot);
            let off = parent.xform(p.pose(leg.foot).origin) - ankle;
            if off.length() as f64 <= stretch {
                continue;
            }
            let mut drawn = ankle + limit_length(off, stretch as f32);
            if let Some(wall) = wall {
                let under = wall.d + WALL_CLEAR - wall.normal.dot(drawn);
                drawn = drawn + wall.normal.scale(f64::from(under.max(0.0)));
            }
            p.set_pos(leg.foot, parent.affine_inverse().xform(drawn));
        }
    }

    /// Lifts each ankle the pose puts under its floor height back up to it.
    pub fn on_floor<P: Pose>(
        &mut self,
        p: &mut P,
        to_figure: &Xform,
        floor_y: &[f32],
        raised: f64,
    ) {
        if floor_y.len() < LEGS {
            return;
        }
        let to_skel = to_figure.affine_inverse();
        for (k, &floor) in floor_y.iter().enumerate().take(self.floor_legs.len()) {
            let leg = self.floor_legs[k].clone();
            let knee = chain_pose(p, &leg.chain_lower);
            let ankle = knee.xform(leg.end_local);
            let at = to_figure.xform(ankle);
            let lift = floor as f64 + raised - at.y as f64;
            if lift <= 0.0 {
                continue;
            }
            for bone in [leg.upper, leg.lower] {
                let q = p.rot(bone);
                self.save_once(bone, q);
            }
            let hip = chain_pose(p, &leg.chain_upper).origin;
            let ahead = to_skel.basis_xform(FORWARD);
            let pole = knee_pole(hip, knee.origin, ankle, ahead, self.stands());
            let target = to_skel.xform(at + UP.scale(lift));
            two_bone_to(p, leg.upper, leg.lower, leg.end_local, target, pole, 1.0);
        }
    }

    /// Raises the whole body by as much as its lower ankle is drawn under the floor (up to [`BODY_RAISE`]) and lets
    /// it down again no faster than [`BODY_LOWER`], both eased by [`BODY_ACCEL`]. A straight leg lifted by its ankle
    /// alone bends its knee some 17 degrees for the first centimeter, in one frame. `floor_y` empty (off the floor)
    /// only lets the body down.
    pub fn raise_body<P: Pose>(
        &mut self,
        p: &mut P,
        to_figure: &Xform,
        floor_y: &[f32],
        raised: f64,
        dt: f64,
    ) {
        // An ankle still in the floor was drawn with the body as high as it is now.
        let sunk = if self.sunk > 0.0 && !floor_y.is_empty() {
            self.raised + self.sunk
        } else {
            0.0
        };
        let under = (raised - self.lowest_ankle(p, to_figure, floor_y))
            .max(sunk)
            .clamp(0.0, BODY_RAISE);
        if dt > 0.0 {
            // The speed that still stops on `under`, reached at no more than the acceleration.
            let far = under - self.raised;
            let most = BODY_ACCEL * dt;
            let stop = (most * most * 0.25 + 2.0 * BODY_ACCEL * far.abs()).sqrt() - most * 0.5;
            let want = (far.signum() * stop.min(far.abs() / dt)).max(-BODY_LOWER);
            self.raising += (want - self.raising).clamp(-most, most);
            self.raised = (self.raised + self.raising * dt).max(0.0);
        }
        if self.raised > 0.0 {
            self.lift_root(p, to_figure, self.raised);
        }
    }

    /// Draws the body `by` metres higher than it stands now; [`Legs::restore`] puts it back.
    fn lift_root<P: Pose>(&mut self, p: &mut P, to_figure: &Xform, by: f64) {
        let Some(&top) = self.floor_legs.first().and_then(|l| l.chain_upper.first()) else {
            return;
        };
        let bone = self.saved_root_at.map_or(top, |(b, _)| b);
        let at = p.pose(bone).origin;
        self.saved_root_at.get_or_insert((bone, at));
        let parent = global_pose(p, p.parent(bone));
        let up = to_figure.affine_inverse().basis_xform(UP.scale(by));
        let to = parent.xform(at) + up;
        p.set_pos(bone, parent.affine_inverse().xform(to));
    }

    /// Holds each planted ankle at the world point it came down on (`GSHumanoidLegs.hold_feet`).
    #[allow(clippy::too_many_arguments)]
    pub fn hold_feet<P: Pose>(
        &mut self,
        p: &mut P,
        to_world: &Xform,
        to_figure: &Xform,
        floor_y: &[f32],
        height: f64,
        settle: f64,
        reach: f64,
        release: f64,
        dt: f64,
    ) {
        if floor_y.len() < LEGS || dt <= 0.0 {
            return;
        }
        self.off = [-1.0; 2];
        self.stepped = [false; 2];
        self.armed = true;
        self.leave_stand(release);
        self.unwind_stand(p, to_world, dt);
        let to_skel = to_world.affine_inverse();
        let n = self.floor_legs.len();
        let mut knees = [Xform::IDENTITY; 2];
        let mut lows = [0f32; 2];
        for k in 0..n {
            knees[k] = chain_pose(p, &self.floor_legs[k].chain_lower);
            let y = to_figure
                .xform(knees[k].xform(self.floor_legs[k].end_local))
                .y;
            lows[k] = (y as f64 - floor_y[k] as f64) as f32;
        }
        for k in 0..n {
            let leg = self.floor_legs[k].clone();
            let knee = knees[k];
            let ankle_s = knee.xform(leg.end_local);
            let ankle = to_world.xform(ankle_s);
            let was = self.was[k];
            let flat = if finite(was) {
                flat_length(ankle.x as f64 - was.x as f64, ankle.z as f64 - was.z as f64) as f64
                    / dt
            } else {
                f64::INFINITY
            };
            self.was[k] = ankle;
            let swings = self.swings_off(k, ankle, to_world.origin, dt);
            let other = if n > 1 { 1 - k } else { k };
            let support = other != k && lows[k] < lows[other] && self.holds[other].is_none();
            let planted = !swings
                && lows[k] as f64 <= height
                && (flat <= settle || self.holds[k].is_some() || support);
            let shift = if planted {
                let held = match self.holds[k] {
                    Some(h) => h,
                    None => {
                        let h = ankle + self.held[k];
                        self.holds[k] = Some(h);
                        h
                    }
                };
                let mut s = Vec3::new(
                    (held.x as f64 - ankle.x as f64) as f32,
                    0.0,
                    (held.z as f64 - ankle.z as f64) as f32,
                );
                if reach > 0.0 && (s.length() as f64) > reach {
                    s = limit_length(s, reach as f32);
                    self.holds[k] = Some(Vec3::new(
                        (ankle.x as f64 + s.x as f64) as f32,
                        held.y,
                        (ankle.z as f64 + s.z as f64) as f32,
                    ));
                }
                self.letting[k] = if release > 0.0 {
                    s.length() as f64 / release
                } else {
                    f64::INFINITY
                };
                s
            } else {
                self.holds[k] = None;
                move_toward(self.held[k], Vec3::default(), (self.letting[k] * dt) as f32)
            };
            self.held[k] = shift;
            let up = self.clear_step(k, planted, lows[k] as f64, flat, settle, dt);
            let shift = Vec3::new(shift.x, up as f32, shift.z);
            if (shift.length_squared() as f64) < 1e-10 {
                continue;
            }
            let ahead = to_figure.affine_inverse().basis_xform(FORWARD);
            self.pin(p, &leg, &knee, ankle_s, to_world, &to_skel, shift, ahead);
        }
        self.gait.body = Some(to_world.origin);
    }

    #[allow(clippy::too_many_arguments)]
    fn pin<P: Pose>(
        &mut self,
        p: &mut P,
        leg: &FloorLeg,
        knee: &Xform,
        ankle_s: Vec3,
        to_world: &Xform,
        to_skel: &Xform,
        shift: Vec3,
        ahead: Vec3,
    ) {
        for bone in [leg.upper, leg.lower] {
            let q = p.rot(bone);
            self.save_once(bone, q);
        }
        let stands = self.stands();
        pin_to(
            p, leg, knee, ankle_s, to_world, to_skel, shift, ahead, stands,
        );
    }

    /// Whether any foot is held or still stepping off its hold.
    pub fn holding(&self) -> bool {
        self.armed || self.stands()
    }

    /// The upper and lower bones of the legs whose feet are held; -1 for a leg that is not.
    pub fn held_bones(&self) -> [i32; 4] {
        let mut bones = [-1; 4];
        for (k, leg) in self.floor_legs.iter().enumerate().take(2) {
            if self.holds[k].is_some() {
                bones[k * 2] = leg.upper;
                bones[k * 2 + 1] = leg.lower;
            }
        }
        bones
    }

    /// [`legs_free`], less a standing planter's frames with both feet on the pose: those turn no faster
    /// than the limit, as any other.
    pub fn drawn_free(&self, plan: i64, airborne: bool) -> bool {
        airborne || (legs_free(plan, false) && (!self.stands() || self.standing_off()))
    }

    /// Makes [`Legs::step_off`] follow through without a stride before it.
    pub fn arm(&mut self) {
        self.off = [-1.0; 2];
        self.stepped = [false; 2];
        self.armed = true;
    }

    /// The stop after a stride: each foot stays where it came down, then steps onto the clip's pose.
    #[allow(clippy::too_many_arguments)]
    pub fn step_off<P: Pose>(
        &mut self,
        p: &mut P,
        to_world: &Xform,
        to_figure: &Xform,
        floor_y: &[f32],
        height: f64,
        seconds: f64,
        lift: f64,
        dt: f64,
    ) {
        if dt <= 0.0 || floor_y.len() < LEGS {
            return;
        }
        self.gait = Default::default();
        if self.stands() {
            self.stand_step(p, to_world, to_figure, floor_y, height, dt);
            return;
        }
        let to_skel = to_world.affine_inverse();
        let mut pending = false;
        #[allow(clippy::needless_range_loop)]
        for k in 0..self.floor_legs.len() {
            if self.stepped[k] {
                continue;
            }
            let leg = self.floor_legs[k].clone();
            let knee = chain_pose(p, &leg.chain_lower);
            let ankle_s = knee.xform(leg.end_local);
            let ankle = to_world.xform(ankle_s);
            if self.off[k] < 0.0 {
                if let Some(h) = self.holds[k] {
                    self.off_from[k] = h;
                } else if to_figure.xform(ankle_s).y as f64 - floor_y[k] as f64 <= height {
                    self.off_from[k] = ankle;
                } else {
                    pending = true;
                    continue;
                }
                self.off[k] = 0.0;
                self.holds[k] = None;
                self.held[k] = Vec3::default();
            }
            self.off[k] = (self.off[k] + dt / seconds.max(0.001)).min(1.0);
            let t = self.off[k];
            if t >= 1.0 {
                self.off[k] = -1.0;
                self.stepped[k] = true;
                continue;
            }
            pending = true;
            let from = self.off_from[k];
            let along = smoothstep(0.0, 1.0, t);
            let shift = Vec3::new(
                ((from.x as f64 - ankle.x as f64) * (1.0 - along)) as f32,
                (lift * (std::f64::consts::PI * t).sin()) as f32,
                ((from.z as f64 - ankle.z as f64) * (1.0 - along)) as f32,
            );
            let ahead = to_figure.affine_inverse().basis_xform(FORWARD);
            self.pin(p, &leg, &knee, ankle_s, to_world, &to_skel, shift, ahead);
        }
        if !pending {
            self.armed = false;
        }
    }

    /// Moves each hold to where its ankle is drawn now, across the ground.
    pub fn resettle<P: Pose>(&mut self, p: &P, to_world: &Xform) {
        for k in 0..self.floor_legs.len().min(LEGS) {
            let Some(held) = self.holds[k] else { continue };
            let leg = &self.floor_legs[k];
            let ankle = to_world.xform(chain_pose(p, &leg.chain_lower).xform(leg.end_local));
            self.holds[k] = Some(Vec3::new(ankle.x, held.y, ankle.z));
        }
    }

    /// Lets go of every hold at once.
    pub fn let_go(&mut self) {
        self.holds = [None, None];
        self.held = [Vec3::default(); 2];
        let inf = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        self.was = [inf; 2];
        self.gait = Default::default();
        self.off = [-1.0; 2];
        self.armed = false;
        self.feet = Default::default();
        self.unwind = [0.0; 2];
        self.cleared = [0.0; 2];
    }
}

/// `GSHumanoidLegs._within_leg`: `target` raised as far as the leg needs to reach it from `hip`.
fn within_leg(hip: Vec3, target: Vec3, span: f64) -> Vec3 {
    let most = span * 0.995;
    let fx = (target.x as f64 - hip.x as f64) as f32;
    let fz = (target.z as f64 - hip.z as f64) as f32;
    let flat = (fx * fx + fz * fz) as f64;
    if most <= 0.0 || flat >= most * most || ((target - hip).length_squared() as f64) <= most * most
    {
        return target;
    }
    let y = (target.y as f64).max(hip.y as f64 - (most * most - flat).sqrt());
    Vec3::new(target.x, y as f32, target.z)
}

/// Whether a lower's turn limit draws the legs as posed (`TurnLimit::free_legs`): the floor IK is stepping a
/// foot off its hold (`plan` 2), or the body is off the floor and not on a wall (`airborne`). On a take-off the
/// clip is still the stride's for a frame or two after the hold let go; a knee held back from the tuck then
/// left the foot control, keyed on the end of the leg, most of a shin off it.
pub fn legs_free(plan: i64, airborne: bool) -> bool {
    plan == 2 || airborne
}

/// The rate a lower's stride limit (the legs' clip pose, held before the floor IK reads it) steps at: none in the
/// air. Held there, it kept the knee back from the take-off's tuck as the turn limit did, and the foot 0.68 shins off.
pub fn stride_rate(rate: f64, airborne: bool) -> f64 {
    if airborne { 0.0 } else { rate }
}

/// How fast the seconds [`TurnLimit::follow`] takes the mean over change, a second.
const WINDOW_EASE: f64 = 0.25;

/// A limb's turn rate cap, as `GSHumanoidTurnLimit` (bones resolved by the caller).
///
/// With `ease > 0` the turn is also acceleration limited: each bone's drawn rotation keeps within `rate / ease`
/// per second squared of where its last turn would carry it (or of any point short of it on the way: slowing
/// down is free), so a turn reaches and leaves the rate cap over
/// about `ease` seconds instead of in one frame (the corner the smoothness check reads as a pop). A turn that
/// stays under the cap and that acceleration is drawn as posed. `ease` 0 is the plain rate cap.
#[derive(Clone, Debug, Default)]
pub struct TurnLimit {
    /// The bones to turn, and per bone whether the arm rate governs it.
    pub bones: Vec<i32>,
    pub arm: Vec<bool>,
    /// Seconds to reach the rate cap from rest; 0 = a hard cap.
    pub ease: f64,
    /// The leg bones (those the arm rate does not govern) are drawn as posed: the floor IK is stepping a foot off
    /// its hold, and a leg held back from it would drag the planted foot.
    pub free_legs: bool,
    /// A second [`track::Track`] follows these legs ([`last_word`]).
    pub worded: bool,
    drawn: Vec<Quat>,
    /// The drawn rotations one step before `drawn`, and that step's `dt`.
    was: Vec<Quat>,
    was_dt: f64,
    saved: Vec<(i32, Quat)>,
    /// How [`TurnLimit::follow`] draws the legs; `accel` 0 leaves them to `step`.
    pub tune: track::TrackTune,
    /// The legs as `follow` drew them, per bone of `bones` (an arm's entry is idle).
    tracks: Vec<track::Track>,
    /// `tracks` before the last `follow`; empty when it began them.
    before: Vec<track::Track>,
    tracked: Vec<(i32, Quat)>,
    /// The last poses, and the seconds `follow` draws the mean of (`tune.window_at`, eased).
    even: even::Even,
    window: f64,
    /// What [`TurnLimit::watch`] last saw: where the body stood, its speed along the ground, whether it was coming
    /// down, and the seconds since it was off the floor.
    at: Option<Vec3>,
    pub speed: f64,
    /// `speed`, but lost at [`EASES`] at most: what the legs still turn for.
    pace: f64,
    falling: bool,
    landed: f64,
    /// Seconds it strode slower than [`CARRIED`] along the ground.
    spot: f64,
}

/// A body that strides, yet is carried under this many metres a second for [`ON_THE_SPOT`] seconds, strides on the spot:
/// a preview, a treadmill.
const CARRIED: f64 = 0.3;
const ON_THE_SPOT: f64 = 0.1;

/// A body that stops loses its pace this fast at most for its legs, metres a second each second: a sprint's legs
/// held to a stand's bound the frame it stops cannot brake, and swing the foot that came down past its place and back.
const EASES: f64 = 8.0;

/// The most a pace counts as, metres a second: a body moved by hand did not run.
const FASTEST: f64 = 12.0;

impl TurnLimit {
    /// New bones: forgets the last drawn pose.
    pub fn set_bones(&mut self, bones: Vec<i32>, arm: Vec<bool>) {
        self.bones = bones;
        self.arm = arm;
        self.forget();
    }

    /// Forgets the last drawn pose (`rate <= 0`, no skeleton).
    pub fn forget(&mut self) {
        self.drawn.clear();
        self.was.clear();
        self.tracks.clear();
        self.before.clear();
        self.even.clear();
    }

    /// Takes where the body stands in the world this frame and whether it is off the floor, and returns whether its
    /// legs are to be drawn by [`TurnLimit::follow`]: in the air, for `tune.land_time` after, and always with a
    /// `tune.window` unless the feet are `placed` (on a wall, a seat, a ladder). Call it every frame.
    pub fn watch(&mut self, body: Vec3, airborne: bool, placed: bool, dt: f64) -> bool {
        if let Some(was) = self.at
            && dt > 0.0
        {
            self.speed = ((body.x - was.x) as f64).hypot((body.z - was.z) as f64) / dt;
            self.pace = self.speed.min(FASTEST).max(self.pace - EASES * dt);
            self.falling = (was.y - body.y) as f64 > 0.06 * dt;
        }
        self.at = Some(body);
        self.landed = if airborne { 0.0 } else { self.landed + dt };
        airborne || self.landed < self.tune.land_time || self.tune.window > 0.0 && !placed
    }

    /// Takes whether the legs stride this frame, after [`TurnLimit::watch`].
    pub fn strides(&mut self, strides: bool, dt: f64) {
        self.spot = if strides && self.speed < CARRIED {
            self.spot + dt
        } else {
            0.0
        };
    }

    /// Whether the body strides without being carried; [`TurnLimit::speed`] says nothing of its stride then.
    pub fn on_the_spot(&self) -> bool {
        self.spot >= ON_THE_SPOT
    }

    /// The seconds [`TurnLimit::follow`] draws the legs' mean over now.
    pub fn window(&self) -> f64 {
        self.window
    }

    /// The tune the legs are followed with now: [`track::TrackTune::on_floor`] once a landing is over.
    pub fn tune_now(&self) -> track::TrackTune {
        if self.landed > 0.0 && self.landed >= self.tune.land_time {
            self.tune.on_floor(if self.on_the_spot() {
                f64::INFINITY
            } else {
                self.pace
            })
        } else {
            self.tune
        }
    }

    /// Whether the body came down between the last two [`TurnLimit::watch`] calls (over 6 cm a second).
    pub fn falls(&self) -> bool {
        self.falling
    }

    /// [`TurnLimit::step`] for the arms; the legs follow their pose by `tune` instead ([`track::Track`]), at any
    /// `rate` and in the air too, so a landing carries on from the legs as they were drawn falling. Coming from
    /// `step`, a leg starts at the speed it was drawn turning. `held` is the bones of the legs whose feet are held
    /// ([`Legs::held_bones`]).
    pub fn follow<P: Pose>(&mut self, p: &mut P, rate: f64, dt: f64, arm_rate: f64, held: &[i32]) {
        self.free_legs = true;
        let n = self.bones.len();
        if self.tracks.len() != n
            && self.was_dt > 0.0
            && self.was.len() == n
            && self.drawn.len() == n
        {
            let turning = self.was.iter().zip(&self.drawn);
            self.tracks = turning
                .map(|(&was, &drawn)| track::Track::moving(was, drawn, self.was_dt))
                .collect();
        }
        if rate > 0.0 {
            self.held(p, rate, dt, arm_rate);
        } else {
            self.drawn.clear();
            self.was.clear();
        }
        let to = self.tune.window_at(self.speed);
        if to > 0.0 {
            let bones = self.bones.iter();
            self.even.push(bones.map(|&b| p.rot(b)), dt);
        }
        // Eased: a window that jumps moves the mean.
        let most = WINDOW_EASE * dt.max(0.0);
        self.window = if self.tracks.is_empty() {
            to
        } else {
            to.clamp(self.window - most, self.window + most)
        };
        if self.tracks.len() != self.bones.len() {
            self.tracks = self
                .bones
                .iter()
                .map(|&b| track::Track::at(p.rot(b)))
                .collect();
            return;
        }
        self.before.clone_from(&self.tracks);
        let mut tune = self.tune_now();
        if self.worded && to > 0.0 {
            tune = tune.followed();
        }
        for n in 0..self.bones.len() {
            if self.arm[n] {
                continue;
            }
            let bone = self.bones[n];
            let pose = p.rot(bone);
            let aim = if to > 0.0 {
                self.even.mean(n, self.window)
            } else {
                pose
            };
            let drawn = self.tracks[n].step(
                aim,
                &tune.at_speed(held.contains(&bone), self.speed),
                dt.max(0.0),
            );
            if drawn != pose {
                match self.tracked.iter_mut().find(|(b, _)| *b == bone) {
                    Some(s) => s.1 = pose,
                    None => self.tracked.push((bone, pose)),
                }
                p.set_rot(bone, drawn);
            }
        }
    }

    /// Turns each bone no further than `rate * dt` (`arm_rate * dt` for an arm) from its last drawn rotation,
    /// and with `ease` no further than `cap * dt / ease` from where its last turn carries it.
    pub fn step<P: Pose>(&mut self, p: &mut P, rate: f64, dt: f64, arm_rate: f64) {
        if rate <= 0.0 {
            self.forget();
            return;
        }
        self.tracks.clear();
        self.before.clear();
        self.even.clear();
        self.held(p, rate, dt, arm_rate);
    }

    fn held<P: Pose>(&mut self, p: &mut P, rate: f64, dt: f64, arm_rate: f64) {
        let first = self.drawn.len() != self.bones.len();
        if first {
            self.drawn.resize(self.bones.len(), IDENTITY_Q);
        }
        let dt = dt.max(0.0);
        let most = rate * dt;
        let arm_most = if arm_rate < 0.0 { most } else { arm_rate * dt };
        let eases = !first && self.ease > 0.0;
        // Without a last turn (the step after the first) a bone eases from rest.
        let moving = eases && self.was_dt > 0.0 && self.was.len() == self.bones.len();
        let ahead = if moving { 1.0 + dt / self.was_dt } else { 0.0 };
        if !first && self.was.len() != self.bones.len() {
            self.was.resize(self.bones.len(), IDENTITY_Q);
        }
        for n in 0..self.bones.len() {
            let bone = self.bones[n];
            let now = p.rot(bone);
            let mut want = now;
            if !first {
                let last = self.drawn[n];
                let cap = if self.arm[n] {
                    arm_most
                } else if self.free_legs {
                    0.0
                } else {
                    most
                };
                let mut held = false;
                if cap > 0.0 {
                    let angle = quat_angle_to(last, now) as f64;
                    if angle > cap {
                        want = quat_slerp(last, now, (cap / angle) as f32);
                        held = true;
                    }
                    if eases {
                        // Slowing down is free: the pull is measured from the nearest point between stopping
                        // where it is drawn and carrying on at the last speed, so a limb stops as fast as the
                        // clip stops it and only speeding up or bending the turn is held back.
                        let carried = if moving {
                            quat_normalized(quat_slerp(self.was[n], last, ahead as f32))
                        } else {
                            last
                        };
                        // Projected along the chord, as the script does: a small `angle_to` is too coarse in
                        // single precision to project with.
                        let mut anchor = carried;
                        let run = quat_chord(last, carried);
                        let to_want = quat_chord(last, want);
                        let run_sq = quat_dot(run, run);
                        if run_sq > 0.0 {
                            let along =
                                (quat_dot(to_want, run) as f64 / run_sq as f64).clamp(0.0, 1.0);
                            anchor = quat_normalized(quat_slerp(last, carried, along as f32));
                        }
                        let off = quat_angle_to(anchor, want) as f64;
                        let pull = cap * dt / self.ease;
                        if off > pull {
                            want = quat_slerp(anchor, want, (pull / off) as f32);
                            held = true;
                        }
                    }
                }
                if held {
                    match self.saved.iter_mut().find(|(b, _)| *b == bone) {
                        Some(s) => s.1 = now,
                        None => self.saved.push((bone, now)),
                    }
                    p.set_rot(bone, want);
                }
                self.was[n] = last;
            }
            self.drawn[n] = want;
        }
        self.was_dt = if first { 0.0 } else { dt };
    }

    /// Takes the bones' rotations as they are now as the drawn ones, after something posed them since the step (the
    /// floor lift that follows a held-back step), so the next step turns from what was drawn. Nothing before a step.
    pub fn drawn_as<P: Pose>(&mut self, p: &P) {
        for (n, t) in self.tracks.iter_mut().enumerate() {
            t.draw(p.rot(self.bones[n]));
        }
        if self.drawn.len() != self.bones.len() {
            return;
        }
        for n in 0..self.bones.len() {
            self.drawn[n] = p.rot(self.bones[n]);
        }
    }

    /// [`TurnLimit::drawn_as`] for the next capped step only: the legs [`TurnLimit::follow`] draws go on from its own
    /// turn. Call it every frame [`Legs::last_word`] draws them.
    pub fn capped_from<P: Pose>(&mut self, p: &P) {
        for (drawn, &bone) in self.drawn.iter_mut().zip(&self.bones) {
            *drawn = p.rot(bone);
        }
    }

    /// How a leg bone's even mean turns from now to each of the next two frames, on the poses it already has.
    pub(crate) fn coming(&self, bone: i32, dt: f64) -> Option<[Quat; 2]> {
        let n = self.bones.iter().position(|&b| b == bone)?;
        if self.window <= 0.0 {
            return None;
        }
        let now = quat_inverse(self.even.mean(n, self.window));
        // A tent `w` wide is the pose `w / 2` ago: each frame ahead takes two off it.
        let mean = |frames: f64| {
            self.even
                .mean(n, (self.window - 2.0 * frames * dt).max(0.0))
        };
        Some([1.0, 2.0].map(|frames| quat_normalized(quat_mul(mean(frames), now))))
    }

    /// A leg bone as it was drawn, and turned, before the last [`TurnLimit::follow`].
    pub fn before(&self, bone: i32) -> Option<track::Track> {
        let n = self.bones.iter().position(|&b| b == bone)?;
        self.before.get(n).map(track::Track::settled)
    }

    /// Puts back what [`TurnLimit::step`] turned.
    pub fn restore<P: Pose>(&mut self, p: Option<&mut P>) {
        if let Some(p) = p {
            for &(b, q) in self.saved.iter().chain(&self.tracked) {
                p.set_rot(b, q);
            }
        }
        self.saved.clear();
        self.tracked.clear();
    }

    /// Whether the last step held a bone back (not a leg that `follow` drew).
    pub fn turned(&self) -> bool {
        !self.saved.is_empty()
    }

    /// Forgets the last drawn pose and what was held back.
    pub fn clear(&mut self) {
        self.forget();
        self.saved.clear();
        self.tracked.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::{legs_free, stride_rate};

    #[test]
    fn stride_free_in_the_air() {
        assert_eq!(stride_rate(17.0, true), 0.0);
        assert_eq!(stride_rate(17.0, false), 17.0);
    }

    #[test]
    fn legs_free_on_step_off_or_in_the_air() {
        assert!(legs_free(2, false));
        assert!(legs_free(3, true));
        assert!(legs_free(0, true));
        assert!(!legs_free(1, false));
        assert!(!legs_free(3, false));
    }

    use super::*;

    /// A chain of bones: root, upper leg, lower leg, each with a local pose (rotation and offset).
    pub(crate) struct Bones {
        pub(crate) parent: Vec<i32>,
        pub(crate) rot: Vec<Quat>,
        pub(crate) pos: Vec<Vec3>,
    }

    fn basis(q: Quat) -> [Vec3; 3] {
        let [x, y, z, w] = q;
        let (xx, yy, zz) = (x * x * 2.0, y * y * 2.0, z * z * 2.0);
        let (xy, xz, yz) = (x * y * 2.0, x * z * 2.0, y * z * 2.0);
        let (wx, wy, wz) = (w * x * 2.0, w * y * 2.0, w * z * 2.0);
        [
            Vec3::new(1.0 - (yy + zz), xy - wz, xz + wy),
            Vec3::new(xy + wz, 1.0 - (xx + zz), yz - wx),
            Vec3::new(xz - wy, yz + wx, 1.0 - (xx + yy)),
        ]
    }

    impl Pose for Bones {
        fn parent(&self, bone: i32) -> i32 {
            self.parent[bone as usize]
        }
        fn pose(&self, bone: i32) -> Xform {
            Xform {
                rows: basis(self.rot[bone as usize]),
                origin: self.pos[bone as usize],
            }
        }
        fn rot(&self, bone: i32) -> Quat {
            self.rot[bone as usize]
        }
        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.rot[bone as usize] = q;
        }
        fn set_pos(&mut self, bone: i32, v: Vec3) {
            self.pos[bone as usize] = v;
        }
    }

    pub(crate) fn leg() -> Bones {
        Bones {
            parent: vec![-1, 0, 1],
            rot: vec![IDENTITY_Q; 3],
            pos: vec![
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.1, 0.0, 0.0),
                Vec3::new(0.0, -0.45, 0.0),
            ],
        }
    }

    pub(crate) fn floor_leg() -> FloorLeg {
        FloorLeg {
            upper: 1,
            lower: 2,
            end_local: Vec3::new(0.0, -0.45, 0.0),
            chain_upper: vec![0, 1],
            chain_lower: vec![0, 1, 2],
            ..FloorLeg::default()
        }
    }

    #[test]
    fn a_foot_control_is_pulled_back_to_its_leg_end() {
        let mut p = leg();
        let mut legs = Legs::default();
        // Bone 2 stands in for the control here: only its distance from the end counts.
        legs.floor_legs.push(FloorLeg {
            lower: 1,
            end_local: Vec3::default(),
            chain_lower: vec![0, 1],
            foot: 2,
            chain_foot: vec![0, 1],
            ..FloorLeg::default()
        });
        legs.feet_on_legs(&mut p);
        assert!(close(p.pose(2).origin, Vec3::new(0.0, -0.04, 0.0)));
        legs.feet_on_legs(&mut p);
        assert!(close(p.pose(2).origin, Vec3::new(0.0, -0.04, 0.0)));
        legs.feet_within(&mut p, 0.0, None);
        assert!(close(p.pose(2).origin, Vec3::default()));
    }

    #[test]
    fn a_gunner_leans_only_as_far_as_the_arms_are_short() {
        // Waist, chest, then an arm of 0.2 + 0.2 on each side.
        let body = || Bones {
            parent: vec![-1, 0, 1, 2, 3, 1, 5, 6],
            rot: vec![IDENTITY_Q; 8],
            pos: vec![
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.1, 0.0),
                Vec3::new(0.2, 0.3, 0.0),
                Vec3::new(0.0, -0.2, 0.0),
                Vec3::new(0.0, -0.2, 0.0),
                Vec3::new(-0.2, 0.3, 0.0),
                Vec3::new(0.0, -0.2, 0.0),
                Vec3::new(0.0, -0.2, 0.0),
            ],
        };
        let arms = [[2, 3, 4], [5, 6, 7]];
        let poles = [Vec3::new(0.0, -1.0, 0.0); 2];
        let hold = |z: f32, lean: f64| {
            let mut p = body();
            let grips = [Vec3::new(0.1, 1.3, z), Vec3::new(-0.1, 1.3, z)];
            brace(&mut p, 1, &arms, &grips, &poles, lean);
            let miss = (global_pose(&p, 4).origin - grips[0])
                .length()
                .max((global_pose(&p, 7).origin - grips[1]).length());
            (miss, p.rot[1])
        };
        let (miss, waist) = hold(0.3, 0.8);
        assert!(miss < 0.002, "within reach: {miss}");
        assert_eq!(waist, IDENTITY_Q, "no lean when the arms reach");
        let (miss, waist) = hold(0.5, 0.8);
        assert!(miss < 0.002, "the lean brings it in reach: {miss}");
        assert!(waist != IDENTITY_Q);
        let (miss, _) = hold(0.5, 0.0);
        assert!(miss > 0.05, "short without the lean: {miss}");
        let (_, waist) = hold(2.0, 0.3);
        let turned = 2.0 * (waist[3] as f64).acos();
        assert!(
            (turned - 0.3).abs() < 1e-3,
            "never past the limit: {turned}"
        );
    }

    #[test]
    fn the_lowest_ankle_is_read_over_its_rest_height() {
        let p = leg();
        let mut legs = Legs::default();
        assert_eq!(
            legs.lowest_ankle(&p, &Xform::IDENTITY, &[0.0; 2]),
            f64::INFINITY
        );
        legs.floor_legs.push(floor_leg());
        let end = chain_pose(&p, &[0, 1, 2]).xform(Vec3::new(0.0, -0.45, 0.0));
        let low = legs.lowest_ankle(&p, &Xform::IDENTITY, &[0.05, 0.0]);
        assert!((low - (end.y as f64 - 0.05)).abs() < 1e-6);
        assert_eq!(
            legs.lowest_ankle(&p, &Xform::IDENTITY, &[0.05]),
            f64::INFINITY
        );
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn arc_turns_one_direction_onto_the_other() {
        let a = Vec3::new(1.0, 0.0, 0.0);
        let b = Vec3::new(0.0, 1.0, 0.0);
        assert!(close(quat_xform(quat_arc(a, b), a), b));
        assert_eq!(quat_arc(a, a), IDENTITY_Q);
        let back = quat_arc(a, -a);
        assert!(close(quat_xform(back, a), -a));
    }

    #[test]
    fn two_bone_reaches_a_target_within_the_leg() {
        let mut p = leg();
        let target = Vec3::new(0.1, 0.3, 0.3);
        let reached = two_bone_to(
            &mut p,
            1,
            2,
            Vec3::new(0.0, -0.45, 0.0),
            target,
            Vec3::new(0.0, 0.0, 1.0),
            1.0,
        );
        assert!(close(reached, target), "{reached:?}");
        let again = global_pose(&p, 2).xform(Vec3::new(0.0, -0.45, 0.0));
        assert!(close(again, target));
    }

    #[test]
    fn knee_pole_keeps_a_straight_or_backward_knee_in_front() {
        let hip = Vec3::new(0.0, 1.0, 0.0);
        let ankle = Vec3::new(0.0, 0.0, 0.0);
        for knee_z in [0.0, -0.009, 0.1] {
            let pole = knee_pole(hip, Vec3::new(0.0, 0.5, knee_z), ankle, FORWARD, true);
            assert!(pole.z as f64 <= -KNEE_AHEAD * 0.99, "{pole:?}");
        }
        // A knee already well in front is left as it is.
        let pole = knee_pole(hip, Vec3::new(0.05, 0.5, -0.3), ankle, FORWARD, true);
        assert!(close(pole, Vec3::new(0.05, 0.0, -0.3)), "{pole:?}");
    }

    /// Runs one standing frame with the pose moved `x` metres aside; returns the drawn ankle.
    fn stand_frame(p: &mut Bones, legs: &mut Legs, x: f32) -> Vec3 {
        legs.restore(p);
        p.pos[0].x = x;
        let id = Xform::IDENTITY;
        legs.step_off(p, &id, &id, &[0.1, 0.1], 0.05, 0.0, 0.0, 1.0 / 60.0);
        global_pose(p, 2).xform(Vec3::new(0.0, -0.45, 0.0))
    }

    #[test]
    fn a_standing_foot_stays_put_then_steps_to_the_pose() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        legs.set_stand(stand::StandTune {
            distance: 0.08,
            angle: 0.6,
            seconds: 0.2,
            lift: 0.09,
        });
        let start = stand_frame(&mut p, &mut legs, 0.0);
        // Under the step distance: the foot holds its world point.
        let held = stand_frame(&mut p, &mut legs, 0.05);
        assert!((held.x - start.x).abs() < 1e-3, "{held:?} {start:?}");
        // Past it: the foot lifts and comes down on the pose.
        let mut high = start.y;
        let mut end = start;
        for _ in 0..30 {
            end = stand_frame(&mut p, &mut legs, 0.15);
            high = high.max(end.y);
        }
        assert!(high > start.y + 0.02, "{high} {start:?}");
        assert!((end.x - (start.x + 0.15)).abs() < 1e-3, "{end:?}");
        assert!(!legs.standing_off());
    }

    #[test]
    fn on_floor_lifts_a_sunk_ankle_and_restore_puts_it_back() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        // The ankle is at y 0.1; the floor at 0.2.
        legs.on_floor(&mut p, &Xform::IDENTITY, &[0.2, 0.2], 0.0);
        let ankle = global_pose(&p, 2).xform(Vec3::new(0.0, -0.45, 0.0));
        assert!((ankle.y - 0.2).abs() < 1e-4, "{ankle:?}");
        legs.restore(&mut p);
        assert_eq!(p.rot, vec![IDENTITY_Q; 3]);
    }

    #[test]
    fn a_body_is_raised_off_the_floor_without_bending_a_leg() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let dt = 1.0 / 60.0;
        let height = |p: &Bones| global_pose(p, 2).xform(Vec3::new(0.0, -0.45, 0.0)).y;
        let stood = height(&p);
        // The floor is 2 cm over the ankle.
        let floor = [stood + 0.02; 2];
        // The body rises to it over a few frames, none changing its speed by more than the ease.
        let (mut at, mut speed) = (stood, 0.0);
        for n in 0..30 {
            legs.restore(&mut p);
            legs.raise_body(&mut p, &Xform::IDENTITY, &floor, 0.0, dt);
            let step = height(&p) - at;
            assert!(
                (step - speed).abs() as f64 <= BODY_ACCEL * dt * dt + 1e-5,
                "{n}: {step}"
            );
            (at, speed) = (height(&p), step);
        }
        assert!((at - floor[0]).abs() < 1e-4, "{at}");
        assert_eq!(p.rot, vec![IDENTITY_Q; 3]);
        legs.restore(&mut p);
        assert_eq!(height(&p), stood);
        // Off the floor it comes down evenly, not at once.
        legs.raise_body(&mut p, &Xform::IDENTITY, &[], 0.0, dt);
        assert!(height(&p) > stood + 0.01);
        for _ in 0..60 {
            legs.restore(&mut p);
            legs.raise_body(&mut p, &Xform::IDENTITY, &[], 0.0, dt);
        }
        assert!((height(&p) - stood).abs() < 1e-4);
    }

    #[test]
    fn apply_turns_the_root_and_the_hips_back() {
        let mut p = leg();
        let mut legs = Legs::default();
        legs.apply(&mut p, 0, 1, UP, 0.5);
        let world_hips = chain_rotation(&p, 1);
        assert!(quat_angle_to(world_hips, IDENTITY_Q) < 1e-5);
        assert!((quat_angle_to(p.rot(0), IDENTITY_Q) - 0.5).abs() < 1e-5);
        legs.restore(&mut p);
        assert_eq!(p.rot, vec![IDENTITY_Q; 3]);
    }

    #[test]
    fn apply_pivots_at_the_hips() {
        // Crouched hips a hand behind the root's floor point: turned about the floor point they
        // swung sideways (and the head with them); turned about themselves they stay put.
        let mut p = leg();
        p.pos[1] = Vec3::new(0.0, 0.4, 0.1);
        let before = global_pose(&p, 1).origin;
        let mut legs = Legs::default();
        legs.apply(&mut p, 0, 1, UP, 1.4);
        let after = global_pose(&p, 1).origin;
        assert!((after - before).length() < 1e-5, "{before:?} -> {after:?}");
        legs.restore(&mut p);
        assert_eq!(p.rot, vec![IDENTITY_Q; 3]);
        assert_eq!(p.pos[0], Vec3::new(0.0, 1.0, 0.0));
    }

    /// Runs one stride frame with the pose moved `x` metres aside; returns the drawn ankle.
    fn stride_frame(p: &mut Bones, legs: &mut Legs, x: f32) -> Vec3 {
        legs.restore(p);
        p.pos[0].x = x;
        let id = Xform::IDENTITY;
        legs.hold_feet(p, &id, &id, &[0.1, 0.1], 0.05, 1.0, 0.15, 0.12, 1.0 / 60.0);
        global_pose(p, 2).xform(Vec3::new(0.0, -0.45, 0.0))
    }

    #[test]
    fn a_kept_foot_stands_on_as_the_body_strides_off_and_stops() {
        let run = |keep: bool| {
            let mut p = leg();
            let mut legs = Legs {
                floor_legs: vec![floor_leg()],
                ..Legs::default()
            };
            legs.set_stand(stand::StandTune {
                distance: 0.08,
                angle: 0.6,
                seconds: 0.2,
                lift: 0.09,
            });
            legs.set_step(step_clear::StepTune {
                clearance: 0.0,
                keep,
            });
            let stood = stand_frame(&mut p, &mut legs, 0.0);
            // The stride's blend sweeps the foot 2 cm a frame.
            let mut off = stood;
            for n in 1..5 {
                off = stride_frame(&mut p, &mut legs, 0.02 * n as f32);
            }
            // The stopped pose draws it back.
            let back = stand_frame(&mut p, &mut legs, 0.04);
            ((off.x - stood.x).abs(), (back.x - off.x).abs())
        };
        let (off, back) = run(true);
        assert!(off < 2e-3 && back < 2e-3, "{off} {back}");
        let (off, _) = run(false);
        assert!(off > 0.03, "{off}");
    }

    #[test]
    fn a_held_foot_stays_put_while_the_body_moves_on() {
        let mut p = leg();
        let mut legs = Legs {
            floor_legs: vec![floor_leg()],
            ..Legs::default()
        };
        let mut world = Xform::IDENTITY;
        let dt = 1.0 / 60.0;
        // The first step only sees where the ankle is; the second, standing still, plants it.
        for _ in 0..2 {
            legs.hold_feet(
                &mut p,
                &world,
                &Xform::IDENTITY,
                &[0.1, 0.1],
                0.05,
                1.0,
                0.5,
                0.2,
                dt,
            );
            legs.restore(&mut p);
        }
        assert!(legs.holding());
        world.origin = Vec3::new(0.0, 0.0, 0.05);
        legs.hold_feet(
            &mut p,
            &world,
            &Xform::IDENTITY,
            &[0.1, 0.1],
            0.05,
            1.0,
            0.5,
            0.2,
            dt,
        );
        let ankle = world.xform(global_pose(&p, 2).xform(Vec3::new(0.0, -0.45, 0.0)));
        // Short of the hold by no more than the straightened leg cannot reach (the clip has it 0.05 on).
        assert!(ankle.z.abs() < 0.01, "{ankle:?}");
        legs.let_go();
        assert!(!legs.holding());
    }

    #[test]
    fn turn_limit_caps_a_fast_turn_and_restores_it() {
        let mut p = leg();
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![1, 2], vec![false, true]);
        limit.step(&mut p, 1.0, 0.1, -1.0);
        let fast = quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), 1.0);
        p.set_rot(1, fast);
        limit.step(&mut p, 1.0, 0.1, -1.0);
        assert!(limit.turned());
        assert!((quat_angle_to(p.rot(1), IDENTITY_Q) - 0.1).abs() < 1e-4);
        limit.restore(Some(&mut p));
        assert_eq!(p.rot(1), fast);
        assert!(!limit.turned());
    }

    #[test]
    fn turn_limit_turns_from_the_pose_taken_as_drawn() {
        let mut p = leg();
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![1, 2], vec![false, false]);
        // Nothing to take before a step.
        limit.drawn_as(&p);
        limit.step(&mut p, 1.0, 0.1, -1.0);
        // A lift after the step turns the knee 0.5; the next step turns on from there, not from the step's pose.
        let x = Vec3::new(1.0, 0.0, 0.0);
        p.set_rot(2, quat_axis_angle(x, 0.5));
        limit.drawn_as(&p);
        p.set_rot(2, quat_axis_angle(x, 1.0));
        limit.step(&mut p, 1.0, 0.1, -1.0);
        assert!(limit.turned());
        assert!((quat_angle_to(p.rot(2), IDENTITY_Q) - 0.6).abs() < 1e-4);
    }

    /// Drives bone 2 of a leg through `angles` (radians about x) at 60 fps and returns what was drawn.
    fn turn_through(limit: &mut TurnLimit, angles: &[f32]) -> Vec<f32> {
        let mut p = leg();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let mut drawn = Vec::new();
        for &a in angles {
            p.set_rot(2, quat_axis_angle(x, a));
            limit.step(&mut p, 10.0, 1.0 / 60.0, -1.0);
            let q = p.rot(2);
            drawn.push(2.0 * q[0].atan2(q[3]));
            limit.restore(Some(&mut p));
        }
        drawn
    }

    /// The largest pop as the smoothness check reads one: a frame off the middle of its neighbours.
    fn largest_pop(drawn: &[f32]) -> f32 {
        drawn
            .windows(3)
            .map(|w| (w[1] - (w[0] + w[2]) * 0.5).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn legs_are_followed_in_the_air_and_just_after() {
        let mut limit = TurnLimit::default();
        limit.tune.land_time = 0.1;
        let body = |y| Vec3::new(0.0, y, 0.0);
        let dt = 0.04;
        assert!(limit.watch(body(1.0), true, false, dt));
        assert!(!limit.falls());
        assert!(limit.watch(body(0.95), false, false, dt));
        assert!(limit.falls());
        assert!(limit.watch(body(0.95), false, false, dt));
        assert!(!limit.falls());
        assert!(!limit.watch(body(0.95), false, false, dt));
    }

    #[test]
    fn followed_legs_carry_on_through_a_landing_and_restore() {
        let mut p = leg();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![1, 2], vec![true, false]);
        limit.tune = track::TrackTune {
            accel: 471.0,
            brake: 0.5,
            plant_height: 0.02,
            slow_accel: 0.0,
            slow_speed: 0.0,
            land_time: 0.3,
            ..Default::default()
        };
        let dt = 1.0 / 60.0;
        limit.follow(&mut p, 0.0, dt, -1.0, &[]);
        // The landing: the rate comes back on, and the pose bends the knee 80 degrees in one frame.
        let posed = quat_axis_angle(x, 1.4);
        p.set_rot(1, posed);
        p.set_rot(2, posed);
        limit.follow(&mut p, 12.0, dt, -1.0, &[]);
        // The arm is on its first step, as posed; the leg turned no further than the acceleration lets it.
        assert_eq!(p.rot(1), posed);
        let turned = quat_angle_to(IDENTITY_Q, p.rot(2)) as f64;
        assert!((turned - 471.0 * dt * dt).abs() < 1e-3, "{turned}");
        assert!(!limit.turned());
        limit.restore(Some(&mut p));
        assert_eq!(p.rot(2), posed);
        // The plain limit forgets what was followed.
        limit.step(&mut p, 12.0, dt, -1.0);
        assert!(limit.tracks.is_empty());
    }

    #[test]
    fn the_floor_accel_waits_for_the_landing_to_be_over() {
        let mut limit = TurnLimit::default();
        limit.tune.accel = 471.0;
        limit.tune.floor_accel = 1047.0;
        limit.tune.land_time = 0.3;
        let dt = 1.0 / 60.0;
        limit.watch(Vec3::default(), true, false, dt);
        assert_eq!(limit.tune_now().accel, 471.0);
        limit.watch(Vec3::default(), false, false, dt);
        assert_eq!(limit.tune_now().accel, 471.0);
        for _ in 0..30 {
            limit.watch(Vec3::default(), false, false, dt);
        }
        assert_eq!(limit.tune_now().accel, 1047.0);
    }

    #[test]
    fn legs_of_a_body_that_stops_keep_the_turn_they_ran_with_for_a_moment() {
        let dt = 1.0 / 60.0;
        let mut limit = TurnLimit::default();
        limit.tune.accel = 471.0;
        limit.tune.floor_accel = 471.0;
        limit.tune.floor_speed = 5.0;
        let mut z = 0.0;
        let mut go = |limit: &mut TurnLimit, speed: f64, frames: usize| {
            for _ in 0..frames {
                z += speed * dt;
                limit.watch(Vec3::new(0.0, 0.0, z as f32), false, false, dt);
            }
            limit.tune_now().accel
        };
        let ran = go(&mut limit, 7.0, 30);
        let stopping = go(&mut limit, 0.0, 6);
        assert!(
            limit.speed == 0.0 && stopping < ran && stopping > 471.0,
            "{ran} {stopping}"
        );
        assert_eq!(go(&mut limit, 0.0, 30), 471.0);
        go(&mut limit, 6000.0, 1);
        assert_eq!(go(&mut limit, 0.0, 60), 471.0, "a teleport is no sprint");
    }

    #[test]
    fn a_body_that_strides_but_is_not_carried_strides_on_the_spot() {
        let dt = 1.0 / 60.0;
        let after = |carried: f64, strides: bool, frames: usize| {
            let mut limit = TurnLimit::default();
            limit.tune.accel = 471.0;
            limit.tune.floor_accel = 471.0;
            limit.tune.floor_speed = 5.0;
            for i in 0..frames {
                limit.watch(
                    Vec3::new(0.0, 0.0, (i as f64 * carried * dt) as f32),
                    false,
                    false,
                    dt,
                );
                limit.strides(strides, dt);
            }
            (limit.on_the_spot(), limit.tune_now().accel)
        };
        let (spot, accel) = after(0.0, true, 30);
        assert!(spot);
        assert!(accel > 471.0, "the cadence is not known: the quickest");
        assert!(!after(4.8, true, 30).0);
        assert!(!after(0.0, false, 30).0, "standing");
        assert!(!after(0.0, true, 3).0, "a late frame off the network");
    }

    #[test]
    fn a_window_follows_on_the_floor_and_keeps_a_steady_sweep() {
        let mut p = leg();
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![2], vec![false]);
        limit.tune.accel = 471.0;
        limit.tune.brake = 0.3;
        limit.tune.window = 0.05;
        let x = Vec3::new(1.0, 0.0, 0.0);
        let dt = 1.0 / 60.0;
        for _ in 0..60 {
            assert!(limit.watch(Vec3::default(), false, false, dt));
        }
        let mut drawn = Vec::new();
        for n in 0..20 {
            // 18 degrees a frame, over the 700 a second the rate cap would hold it to.
            let posed = quat_axis_angle(x, 0.1 * n as f32);
            p.set_rot(2, posed);
            limit.follow(&mut p, 12.0, dt, -1.0, &[]);
            let q = p.rot(2);
            drawn.push(2.0 * q[0].atan2(q[3]));
            limit.restore(Some(&mut p));
            assert_eq!(p.rot(2), posed);
        }
        for n in 12..20 {
            assert!((drawn[n] - drawn[n - 1] - 0.1).abs() < 2e-3, "{drawn:?}");
        }
        assert!((drawn[19] - 1.75).abs() < 1e-2, "{drawn:?}");
    }

    #[test]
    fn a_followed_leg_starts_at_the_speed_it_was_turning() {
        let mut p = leg();
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![2], vec![false]);
        limit.tune.accel = 471.0;
        limit.tune.brake = 0.5;
        let x = Vec3::new(1.0, 0.0, 0.0);
        let dt = 1.0 / 60.0;
        for n in 0..3 {
            limit.restore(Some(&mut p));
            p.set_rot(2, quat_axis_angle(x, 0.1 * n as f32));
            limit.step(&mut p, 30.0, dt, -1.0);
        }
        limit.restore(Some(&mut p));
        p.set_rot(2, quat_axis_angle(x, 0.3));
        limit.follow(&mut p, 30.0, dt, -1.0, &[]);
        let turned = quat_angle_to(IDENTITY_Q, p.rot(2)) as f64;
        assert!((turned - 0.3).abs() < 1e-3, "{turned}");
    }

    #[test]
    fn turn_limit_eases_into_the_cap() {
        // A turn at twice the cap that reverses: the hard cap corners by the whole step at the reversal; eased,
        // the limb stops at once and starts back at half the cap, a corner of three quarters of it.
        let angles: Vec<f32> = (0..40).map(|k| (k as f32 * 0.25).sin() * 3.0).collect();
        let mut hard = TurnLimit::default();
        hard.set_bones(vec![2], vec![false]);
        let mut eased = hard.clone();
        eased.ease = 1.0 / 30.0;
        let cap = 10.0 / 60.0;
        let hard_pop = largest_pop(&turn_through(&mut hard, &angles));
        let eased_pop = largest_pop(&turn_through(&mut eased, &angles));
        assert!(hard_pop > cap * 0.9, "{hard_pop}");
        assert!(eased_pop <= cap * 0.75 + 1e-4, "{eased_pop}");
    }

    #[test]
    fn turn_limit_stops_without_swinging_past() {
        // At the cap toward 1 radian, then held there: the drawn turn stops at it instead of overshooting by the
        // distance it would take to brake at the pull, and a cut from rest starts at the pull, not the whole cap.
        let mut angles = vec![0.0f32; 3];
        angles.extend((1..12).map(|k| (k as f32 * 0.2).min(1.0)));
        angles.extend([1.0; 8]);
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![2], vec![false]);
        limit.ease = 1.0 / 30.0;
        let cap = 10.0 / 60.0;
        let drawn = turn_through(&mut limit, &angles);
        for d in &drawn {
            assert!(*d <= 1.0 + 1e-4, "{d}");
        }
        assert!((drawn[3] - drawn[2]) <= cap * 0.5 + 1e-4, "{drawn:?}");
        assert!((drawn[drawn.len() - 1] - 1.0).abs() < 1e-4, "{drawn:?}");
    }

    #[test]
    fn turn_limit_eases_a_cut_on_its_second_step() {
        // A cut on the step after the first has no last turn to carry: it starts from rest at the pull, not the
        // whole cap (the smoothness check reads the whole cap into frame 1 as a snap).
        let angles = [0.0f32, 1.0, 1.0, 1.0];
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![2], vec![false]);
        limit.ease = 1.0 / 30.0;
        let cap = 10.0 / 60.0;
        let drawn = turn_through(&mut limit, &angles);
        assert!(drawn[1] > 0.0 && drawn[1] <= cap * 0.5 + 1e-4, "{drawn:?}");
    }

    #[test]
    fn turn_limit_frees_the_legs_not_the_arms() {
        // Freed, a leg bone is drawn as posed; an arm bone is still held to its cap.
        let angles = [0.0f32, 1.0];
        let mut leg_limit = TurnLimit::default();
        leg_limit.set_bones(vec![2], vec![false]);
        leg_limit.free_legs = true;
        assert_eq!(turn_through(&mut leg_limit, &angles)[1], 1.0);
        let mut arm_limit = TurnLimit::default();
        arm_limit.set_bones(vec![2], vec![true]);
        arm_limit.free_legs = true;
        assert!(turn_through(&mut arm_limit, &angles)[1] < 0.5);
    }

    #[test]
    fn turn_limit_draws_a_free_turn_as_posed() {
        // Under the cap and its acceleration, easing changes nothing.
        let angles: Vec<f32> = (0..40).map(|k| (k as f32 * 0.05).sin() * 0.3).collect();
        let mut limit = TurnLimit::default();
        limit.set_bones(vec![2], vec![false]);
        limit.ease = 1.0 / 60.0;
        let drawn = turn_through(&mut limit, &angles);
        for (d, a) in drawn.iter().zip(&angles) {
            assert!((d - a).abs() < 1e-5, "{d} {a}");
        }
    }

    /// A root with two legs (upper, lower, foot each), standing at the origin facing +z.
    fn two_legs() -> Bones {
        let leg = |x: f32| {
            [
                Vec3::new(x, 0.0, 0.0),
                Vec3::new(0.0, -0.45, 0.0),
                Vec3::new(0.0, -0.45, 0.0),
            ]
        };
        let mut pos = vec![Vec3::new(0.0, 1.0, 0.0)];
        pos.extend(leg(0.1));
        pos.extend(leg(-0.1));
        Bones {
            parent: vec![-1, 0, 1, 2, 0, 4, 5],
            rot: vec![IDENTITY_Q; 7],
            pos,
        }
    }

    fn wall_leg(upper: i32, x: f32) -> WallLeg {
        WallLeg {
            upper,
            lower: upper + 1,
            foot: upper + 2,
            foot_rest: Vec3::new(x, 0.1, 0.0),
            end_local: Vec3::new(0.0, -0.45, 0.0),
        }
    }

    #[test]
    fn aim_turns_each_bone_its_share_about_figure_right() {
        let mut p = leg();
        let plan = [1.0, 0.0, 0.5, 0.0, 2.0, 1.0, 0.25, 1.0];
        let id = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        aim(&mut p, &plan, &id, 0.8, -0.2);
        let half = |a: f32| [(a * 0.5).sin(), 0.0, 0.0, (a * 0.5).cos()];
        let near = |q: Quat, r: Quat| q.iter().zip(r).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(near(p.rot(1), half(0.4)), "{:?}", p.rot(1));
        assert!(near(p.rot(2), half(0.0)), "{:?}", p.rot(2));
        assert_eq!(p.rot(0), IDENTITY_Q);
    }

    #[test]
    fn aim_keeps_the_clip_pose_when_the_figure_basis_collapses() {
        let mut p = leg();
        aim(
            &mut p,
            &[1.0, 0.0, 1.0, 0.0],
            &[Vec3::default(); 3],
            0.8,
            0.0,
        );
        assert_eq!(p.rot(1), IDENTITY_Q);
    }

    #[test]
    fn two_bone_under_puts_the_end_on_a_reachable_target() {
        let mut p = leg();
        p.pos.push(Vec3::new(0.0, -0.45, 0.0));
        p.parent.push(2);
        p.rot.push(IDENTITY_Q);
        let target = Vec3::new(0.4, 0.6, 0.3);
        let under = global_pose(&p, 0);
        two_bone_under(
            &mut p,
            [1, 2, 3],
            &under,
            target,
            Vec3::new(0.0, 0.0, 1.0),
            1.0,
        );
        let end = global_pose(&p, 3).origin;
        assert!((end - target).length() < 1e-4, "{end:?}");
    }

    #[test]
    fn two_bone_from_holds_the_roll_through_whatever_the_clip_left() {
        let arm = |twist: f32| {
            let mut p = leg();
            p.pos.push(Vec3::new(0.0, -0.45, 0.0));
            p.parent.push(2);
            p.rot.push(IDENTITY_Q);
            let (s, c) = (twist / 2.0).sin_cos();
            p.rot[1] = [0.0, s, 0.0, c];
            p
        };
        let target = Vec3::new(0.4, 0.6, 0.3);
        let solve = |mut p: Bones| {
            let under = global_pose(&p, 0);
            two_bone_from(
                &mut p,
                [1, 2, 3],
                &under,
                Some(&[IDENTITY_Q; 2]),
                target,
                Vec3::new(0.0, 0.0, 1.0),
                1.0,
            );
            assert!((global_pose(&p, 3).origin - target).length() < 1e-4);
            p
        };
        let (walk, jump) = (solve(arm(0.0)), solve(arm(2.2)));
        for bone in [1, 2] {
            let (a, b) = (walk.rot(bone), jump.rot(bone));
            let dot: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
            assert!(dot.abs() > 0.99999, "bone {bone}: {a:?} {b:?}");
        }
    }

    #[test]
    fn on_wall_sets_unraised_feet_on_the_wall_within_reach() {
        let mut p = two_legs();
        let legs = [wall_leg(1, 0.1), wall_leg(4, -0.1)];
        let wall = Wall {
            normal: Vec3::new(0.0, 0.0, -1.0),
            d: -0.2,
        };
        on_wall(&mut p, &legs, &wall, UP, 1.0);
        for leg in &legs {
            let foot = global_pose(&p, leg.foot).origin;
            let hip = global_pose(&p, leg.upper).origin;
            assert!(wall.distance_to(foot).abs() < 1e-4, "{foot:?}");
            assert!((foot - hip).length() <= 0.882 + 1e-4, "{foot:?}");
        }
    }

    #[test]
    fn on_wall_keeps_only_a_raised_foot_off_the_wall() {
        let off = |rise: f32| {
            let mut p = two_legs();
            let foot = global_pose(&p, wall_leg(1, 0.1).foot).origin;
            let legs = [wall_leg(1, 0.1), wall_leg(4, -0.1)].map(|mut leg| {
                leg.foot_rest = Vec3::new(foot.x, foot.y - rise, foot.z);
                leg
            });
            let wall = Wall {
                normal: Vec3::new(0.0, 0.0, -1.0),
                d: -0.2,
            };
            on_wall(&mut p, &legs, &wall, UP, 1.0);
            wall.distance_to(global_pose(&p, legs[0].foot).origin)
        };
        assert!(off(0.005).abs() < 1e-4, "{}", off(0.005));
        assert!(off(0.2) > 0.05 && off(0.2) < 0.12, "{}", off(0.2));
    }
}
