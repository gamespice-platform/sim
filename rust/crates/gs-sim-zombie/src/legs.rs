//! A drawn zombie's legs after its clip: feet planted on the ground it covers, held where it stands, and hands kept out of the floor.
//!
//! The twin of game-zombie-zone's `zz_zombie_view_legs.gd` and `zz_zombie_view_feet.gd` (`_plant_feet`, `_ground_feet`, `_floor_hands`,
//! `_seat_on_floor`, `_rest_shoes` and what they call), in their order and precision: engine vectors and quaternions `f32`, script
//! floats `f64`. Drawing only: nothing the game simulates reads these bones.

use gs_sim_figure::foot_plant::FootPlant;
use gs_sim_figure::{
    Pose, flat_length, global_pose, quat_angle_to, quat_arc, quat_axis_angle, quat_inverse,
    quat_xform, smoothstep, two_bone_to,
};
use gs_sim_math::{
    Quat, Vec3, Xform, clampf, determinant, fposmod, maxf, minf, orthonormalized, quat_mul,
    quat_normalized, quat_slerp, rotation_quaternion, wrapf,
};

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);
/// The way a knee points.
const KNEE: Vec3 = Vec3::new(0.0, 0.0, 1.0);

const HEEL_UP_DEG: f64 = 55.0;
const TOE_UP_DEG: f64 = 25.0;
const SWING_HANG_DEG: f64 = 18.0;
const LEG_REACH: f64 = 0.97;
const FOOT_TWIST: f64 = 0.9;
const FOOT_TURN: f64 = 9.0;
const LEVEL_LOW: f64 = 0.05;
const LEVEL_HIGH: f64 = 0.25;
const HOLD_HEIGHT: f64 = 0.05;
const CLIP_BOB: f64 = 0.2;
const HAND_CLEAR: f64 = 0.06;
const ELBOW_CLEAR: f64 = 0.13;
const SEATED: f64 = 0.01;
const LEG_TURN_DEG_PER_S: f64 = 1500.0;
const HIPS_AHEAD_SHARE: f64 = 0.8;
const WALK_DUTY: f64 = 0.6;
const LIFT: f64 = 0.2;
const SETTLE: f64 = 0.25;
const SETTLE_BRISK: f64 = 0.12;
const WALK_DIP: f64 = 0.12;
const RUN_DIP: f64 = 0.2;
const LEAN_DROP: f64 = 0.22;
const DROP_FALL: f64 = 1.5;
/// A crawl's step of an upright one's: its hips are low and behind, and a longer stance drags the toe at both ends.
const CRAWL_STEP: f64 = 0.5;
/// The body height the paces are measured on.
const TALL: f64 = 1.75;

/// One entry of the script's `_legs`.
#[derive(Clone, Copy, Debug)]
pub struct Leg {
    pub upper: i32,
    pub lower: i32,
    pub foot: i32,
    /// The bone that turns a common's shoe; below 0 where the foot bone carries the foot.
    pub shoe: i32,
    /// The ankle in the lower leg's space.
    pub ankle: Vec3,
    /// The ankle at rest, skeleton space.
    pub rest: Vec3,
    /// The sole's ends in the foot bone's space: heel, toe.
    pub sole: [Vec3; 2],
    pub length: f64,
    /// The ankle's height, and the sole's reach ahead of it and behind it.
    pub up: f64,
    pub ahead: f64,
    pub behind: f64,
    /// The turning bone's rest rotation, skeleton space, and the shoe's own local one.
    pub rest_turn: Quat,
    pub shoe_rest: Quat,
}

impl Leg {
    fn end(&self, forward: bool) -> f64 {
        if forward { self.ahead } else { -self.behind }
    }

    fn ankle_now<P: Pose>(&self, p: &P) -> Vec3 {
        global_pose(p, self.lower).xform(self.ankle)
    }
}

/// What a look gives its legs.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub height: f64,
    /// The least share of a run's cycle a foot stands.
    pub run_duty: f64,
    /// The look's own share of a run's stride, 1 for none.
    pub run_stride: f64,
    /// Whether the leg bones' turn is capped (every kind but the common).
    pub limited: bool,
}

/// The pelvis' key in the clip this frame, and the middle of the clip's own path for it (the key itself when none plays).
#[derive(Clone, Copy, Debug)]
pub struct Pelvis {
    pub base: Vec3,
    pub mean: Vec3,
}

/// One frame of [`ZombieLegs::plant`].
#[derive(Clone, Copy, Debug)]
pub struct Stride {
    pub to_world: Xform,
    pub velocity: Vec3,
    pub pelvis: Pelvis,
    pub phase: f64,
    pub speed: f64,
    pub held: f64,
    pub delta: f64,
    pub running: bool,
    /// On all fours with both legs: shorter steps, centred where the clip has the feet.
    pub crawling: bool,
    pub drop_kept: f64,
    pub lean: f64,
    /// The drawn frame's number and length, for the turn cap.
    pub frame: i64,
    pub frame_delta: f64,
}

/// One body's legs and what they keep between frames.
#[derive(Clone, Debug)]
pub struct ZombieLegs {
    legs: Vec<Leg>,
    look: Look,
    /// Upper and lower arm of each side with the forearm's hand bones.
    arms: Vec<(i32, i32, Vec<i32>)>,
    plant: FootPlant,
    /// Where a standing body's feet are held, world space.
    hold: Vec<Option<Vec3>>,
    yaw: Vec<f32>,
    /// The leg bones' last rotations and the frame they were drawn in.
    prev: Vec<[Option<(Quat, i64)>; 2]>,
}

impl Default for ZombieLegs {
    fn default() -> Self {
        Self {
            legs: Vec::new(),
            look: Look {
                height: TALL,
                run_duty: 0.0,
                run_stride: 1.0,
                limited: false,
            },
            arms: Vec::new(),
            plant: FootPlant::default(),
            hold: Vec::new(),
            yaw: Vec::new(),
            prev: Vec::new(),
        }
    }
}

fn turn_of(x: &Xform) -> Quat {
    rotation_quaternion(&x.rows)
}

/// `basis.inverse() * v`.
fn unturned(x: &Xform, v: Vec3) -> Vec3 {
    x.affine_inverse().basis_xform(v)
}

fn move_toward(from: f64, to: f64, by: f64) -> f64 {
    if (to - from).abs() <= by {
        to
    } else {
        from + by.copysign(to - from)
    }
}

/// `remap(v, a, b, c, d)`.
fn remap(v: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    c + (d - c) * ((v - a) / (b - a))
}

fn is_equal_approx(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < maxf(0.00001 * a.abs(), 0.00001)
}

/// `Vector3(x, y, z)` from script floats.
fn vec(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32)
}

/// `Basis.get_scale().y`.
fn scale_y(x: &Xform) -> f64 {
    let det = determinant(&x.rows);
    let sign = if det > 0.0 {
        1.0
    } else if det < 0.0 {
        -1.0
    } else {
        0.0
    };
    let along = Vec3::new(x.rows[0].y, x.rows[1].y, x.rows[2].y);
    f64::from(sign * along.length())
}

/// `walk_duty`: the share of a walk's cycle a foot stands.
pub fn walk_duty(pace: f64) -> f64 {
    clampf(remap(pace, 1.2, 2.4, WALK_DUTY, 0.45), 0.45, WALK_DUTY)
}

/// `swing_settle`.
pub fn swing_settle(pace: f64) -> f64 {
    clampf(
        remap(pace, 1.2, 2.4, SETTLE, SETTLE_BRISK),
        SETTLE_BRISK,
        SETTLE,
    )
}

/// `run_duty`.
pub fn run_duty(pace: f64) -> f64 {
    clampf(remap(pace, 2.5, 6.5, 0.5, 0.28), 0.2, WALK_DUTY)
}

/// `step_length`: metres from one footfall to the next.
pub fn step_length(speed: f64, height: f64) -> f64 {
    clampf(0.25 + 0.3 * speed, 0.4, 0.8) * height / TALL
}

/// `_roll_of`: how far a foot standing at `ankle` rolls for its leg to reach from `hip`.
fn roll_of(leg: &Leg, hip: Vec3, ankle: Vec3, twist: f64) -> f64 {
    let up = leg.up;
    let from = hip - ankle;
    let (fx, fy, fz) = (f64::from(from.x), f64::from(from.y), f64::from(from.z));
    let along = fx * twist.sin() + fz * twist.cos();
    let aside = fx * twist.cos() - fz * twist.sin();
    let reach = leg.length * LEG_REACH;
    let reach = maxf(reach * reach - aside * aside, 0.0001).sqrt();
    if along * along + fy * fy <= reach * reach {
        return 0.0;
    }
    let end = leg.end(along > 0.0);
    let radius = (up * up + end * end).sqrt();
    let hip_y = fy + up;
    let far = ((along - end) * (along - end) + hip_y * hip_y).sqrt();
    if radius < 0.001 || far < 0.001 {
        return 0.0;
    }
    let open = clampf(
        (radius * radius + far * far - reach * reach) / (2.0 * radius * far),
        -1.0,
        1.0,
    )
    .acos();
    let toward = hip_y.atan2(along - end);
    let flat = up.atan2(-end);
    if along > 0.0 {
        clampf(flat - toward - open, 0.0, HEEL_UP_DEG.to_radians())
    } else {
        -clampf(toward - open - flat, 0.0, TOE_UP_DEG.to_radians())
    }
}

/// `_rolled_ankle`.
fn rolled_ankle(leg: &Leg, ankle: Vec3, twist: f64, roll: f64) -> Vec3 {
    let up = leg.up;
    let end = leg.end(roll > 0.0);
    let along = end - end * roll.cos() + up * roll.sin();
    let rise = up * roll.cos() + end * roll.sin() - up;
    ankle + vec(along * twist.sin(), rise, along * twist.cos())
}

/// `_drop_for`: how far the hips come down for the leg to reach its foot.
fn drop_for(leg: &Leg, hip: Vec3, ankle: Vec3, twist: f64) -> f64 {
    let ahead = (f64::from(hip.x) - f64::from(ankle.x)) * twist.sin()
        + (f64::from(hip.z) - f64::from(ankle.z)) * twist.cos();
    let most = if ahead > 0.0 {
        HEEL_UP_DEG.to_radians()
    } else {
        -TOE_UP_DEG.to_radians()
    };
    let gap = rolled_ankle(leg, ankle, twist, most) - hip;
    let (gx, gy, gz) = (f64::from(gap.x), f64::from(gap.y), f64::from(gap.z));
    let reach = leg.length * LEG_REACH;
    let flat = gx * gx + gz * gz;
    if f64::from(gap.length_squared()) <= reach * reach || flat >= reach * reach {
        return 0.0;
    }
    maxf(-gy - (reach * reach - flat).sqrt(), 0.0)
}

/// `_carry_foot`: the foot bone brought to the ankle its leg reached.
fn carry_foot<P: Pose>(p: &mut P, leg: &Leg, weight: f64) {
    let ankle = leg.ankle_now(p);
    let above = global_pose(p, p.parent(leg.foot));
    let gap = (ankle - global_pose(p, leg.foot).origin).scale(weight);
    let at = p.pose(leg.foot).origin + unturned(&above, gap);
    p.set_pos(leg.foot, at);
}

/// `_keep_sole_up`: the foot turned up about its ankle until neither end of its sole is under the floor.
fn keep_sole_up<P: Pose>(p: &mut P, leg: &Leg) {
    if leg.shoe >= 0 {
        return;
    }
    let parent = turn_of(&global_pose(p, p.parent(leg.foot)));
    for end in leg.sole {
        let pose = global_pose(p, leg.foot);
        let arm = pose.xform(end) - pose.origin;
        let reach = f64::from(arm.length());
        let arm_y = f64::from(arm.y);
        let height = clampf(maxf(arm_y, -f64::from(pose.origin.y)), -reach, reach);
        if reach < 0.001 || is_equal_approx(height, arm_y) {
            continue;
        }
        let out = (reach * reach - height * height).sqrt() as f32;
        // `Vector2.normalized()`.
        let long = flat_length(f64::from(arm.x), f64::from(arm.z));
        let flat = if long == 0.0 {
            (0.0, 0.0)
        } else {
            (arm.x / long * out, arm.z / long * out)
        };
        let to = Vec3::new(flat.0, height as f32, flat.1).div_scalar(reach);
        let turn = quat_arc(arm.div_scalar(reach), to);
        let q = quat_mul(quat_mul(quat_inverse(parent), turn), turn_of(&pose));
        p.set_rot(leg.foot, quat_normalized(q));
    }
}

/// `_level_shoe`: a standing common's shoe laid flat while its ankle is by the floor.
fn level_shoe<P: Pose>(p: &mut P, leg: &Leg) {
    if leg.shoe < 0 {
        return;
    }
    let shin = global_pose(p, leg.lower);
    let above = turn_of(&shin);
    let mut rest = leg.shoe_rest;
    let lifted = f64::from(shin.xform(leg.ankle).y) - leg.up;
    let weight = 1.0 - smoothstep(LEVEL_LOW, LEVEL_HIGH, lifted);
    let now = quat_mul(above, rest);
    let up = quat_xform(now, UP);
    if weight > 0.0 && f64::from(up.y) > -0.9 {
        let level = quat_mul(quat_mul(quat_inverse(above), quat_arc(up, UP)), now);
        rest = quat_slerp(rest, quat_normalized(level), weight as f32);
    }
    p.set_rot(leg.shoe, rest);
}

/// `_turn_foot`: the foot turned to its heading and roll, by `weight` from the clip's angle.
fn turn_foot<P: Pose>(p: &mut P, leg: &Leg, twist: f32, roll: f32, weight: f64) {
    let shod = leg.shoe >= 0;
    let bone = if shod { leg.shoe } else { leg.foot };
    let above = turn_of(&global_pose(p, p.parent(bone)));
    let turned = quat_mul(
        quat_mul(quat_axis_angle(UP, twist), quat_axis_angle(RIGHT, roll)),
        leg.rest_turn,
    );
    let from = if shod { leg.shoe_rest } else { p.rot(bone) };
    let to = quat_normalized(quat_mul(quat_inverse(above), turned));
    p.set_rot(bone, quat_slerp(from, to, weight as f32));
}

/// `_swing_clear`: `pivot_bone` turned so the lowest of `joints` comes up to `clear` over the floor.
fn swing_clear<P: Pose>(p: &mut P, to_self: &Xform, pivot_bone: i32, joints: &[i32], clear: f64) {
    let to_skeleton = to_self.affine_inverse();
    for _ in 0..2 {
        let at_pivot = to_self.xform(global_pose(p, pivot_bone).origin);
        let mut sunk = Vec3::new(0.0, f32::INFINITY, 0.0);
        for &bone in joints {
            let at = to_self.xform(global_pose(p, bone).origin);
            if at.y < sunk.y {
                sunk = at;
            }
        }
        if f64::from(sunk.y) >= clear - 0.001 {
            return;
        }
        let reach = f64::from(at_pivot.distance_to(sunk));
        let drop = clampf(f64::from(at_pivot.y) - clear, -reach, reach);
        let mut flat = vec(
            f64::from(sunk.x) - f64::from(at_pivot.x),
            0.0,
            f64::from(sunk.z) - f64::from(at_pivot.z),
        );
        if f64::from(flat.length_squared()) < 0.0001 {
            flat = -KNEE;
        }
        let out = flat
            .normalized()
            .scale((reach * reach - drop * drop).sqrt());
        let target = at_pivot + out + (-UP).scale(drop);
        let pivot = to_skeleton.xform(at_pivot);
        let swing = quat_arc(
            (to_skeleton.xform(sunk) - pivot).normalized(),
            (to_skeleton.xform(target) - pivot).normalized(),
        );
        let parent = global_pose(p, p.parent(pivot_bone));
        let above = rotation_quaternion(&orthonormalized(&parent.rows));
        let turned = quat_mul(quat_mul(quat_inverse(above), swing), above);
        let now = quat_mul(turned, p.rot(pivot_bone));
        p.set_rot(pivot_bone, now);
    }
}

impl ZombieLegs {
    /// A body's legs, look and arms; `true` when a different body's plants should go with them is the caller's
    /// [`Self::let_go`]. What the feet hold is kept, as the script keeps it over a look worn again.
    pub fn bind(&mut self, legs: Vec<Leg>, look: Look, arms: Vec<(i32, i32, Vec<i32>)>) {
        self.prev.resize(legs.len(), [None; 2]);
        self.legs = legs;
        self.look = look;
        self.arms = arms;
    }

    /// The plants and headings forgotten: a body whose legs are its clip's again.
    pub fn let_go(&mut self) {
        self.plant.reset();
        self.yaw.clear();
    }

    /// The ground one gait cycle covers at this frame's pace ([`Self::plant`]'s own), for the phase the caller keeps.
    pub fn cycle(&self, speed: f64, scale: f64, running: bool, crawling: bool) -> f64 {
        if !running || self.legs.is_empty() {
            let share = if crawling { CRAWL_STEP } else { 1.0 };
            return 2.0 * step_length(speed, self.look.height) * share;
        }
        let reach =
            clampf(remap(self.pace(speed), 1.0, 6.0, 0.6, 1.05), 0.5, 1.1) * self.look.run_stride;
        self.legs[0].length * scale * reach / self.run_duty(speed)
    }

    /// Whether both legs were measured.
    pub fn has_legs(&self) -> bool {
        !self.legs.is_empty()
    }

    /// The leg bones' last rotations forgotten.
    pub fn forget_turns(&mut self) {
        self.prev.fill([None; 2]);
    }

    /// A pose that does not stand: nothing held, the shoes on their shins' own angle.
    pub fn rest<P: Pose>(&mut self, p: &mut P) {
        self.hold.clear();
        for leg in self.legs.iter().filter(|leg| leg.shoe >= 0) {
            p.set_rot(leg.shoe, leg.shoe_rest);
        }
    }

    /// `_lift_pelvis`: the bone the thighs hang from moved by `up` from its key in the clip.
    fn lift_pelvis<P: Pose>(&self, p: &mut P, up: Vec3, at: &Pelvis, held: f64) {
        let pelvis = p.parent(self.legs[0].upper);
        let above = p.parent(pelvis);
        let to_parent = if above >= 0 {
            global_pose(p, above).affine_inverse()
        } else {
            Xform::IDENTITY
        };
        let mut up = to_parent.basis_xform(up);
        if held > 0.01 {
            let rise = to_parent.basis_xform(UP).normalized();
            let bounce = f64::from(rise.dot(at.base - at.mean)) * (1.0 - CLIP_BOB) * held;
            up = up - rise.scale(bounce);
        }
        p.set_pos(pelvis, at.base + up);
    }

    /// `_ground_feet`: a standing clip's ankles bent up onto the floor and, while the body is `still`, held where they first stood.
    pub fn ground<P: Pose>(
        &mut self,
        p: &mut P,
        to_world: &Xform,
        at: &Pelvis,
        held: f64,
        still: bool,
    ) {
        if self.legs.is_empty() {
            return;
        }
        self.lift_pelvis(p, Vec3::default(), at, held);
        if !still || self.hold.len() != self.legs.len() {
            self.hold.clear();
            self.hold.resize(self.legs.len(), None);
        }
        for (leg, hold) in self.legs.iter().zip(&mut self.hold) {
            let ankle = leg.ankle_now(p);
            let floor = Vec3::new(ankle.x, leg.rest.y, ankle.z);
            let floor_y = f64::from(leg.rest.y);
            let mut target = None;
            if still && f64::from(ankle.y) < floor_y + HOLD_HEIGHT {
                let kept = *hold.get_or_insert_with(|| to_world.xform(floor));
                let mut to = to_world.affine_inverse().xform(kept);
                let hip = global_pose(p, leg.upper).origin;
                let away = flat_length(
                    f64::from(to.x) - f64::from(hip.x),
                    f64::from(to.z) - f64::from(hip.z),
                );
                if f64::from(away) > leg.length * 0.8 {
                    *hold = Some(to_world.xform(floor));
                    to = floor;
                }
                target = Some(to);
            } else {
                *hold = None;
                if ankle.y < leg.rest.y {
                    target = Some(floor);
                }
            }
            if let Some(to) = target {
                two_bone_to(p, leg.upper, leg.lower, leg.ankle, to, KNEE, 1.0);
            }
            carry_foot(p, leg, 1.0);
            keep_sole_up(p, leg);
            level_shoe(p, leg);
        }
    }

    /// The ground speed as a 1.75 m body would feel it.
    fn pace(&self, speed: f64) -> f64 {
        speed * TALL / self.look.height
    }

    fn run_duty(&self, speed: f64) -> f64 {
        maxf(run_duty(self.pace(speed)), self.look.run_duty)
    }

    /// `_cycle_metres`: the ground one gait cycle covers.
    fn cycle_metres(&self, s: &Stride) -> f64 {
        self.cycle(s.speed, scale_y(&s.to_world), s.running, s.crawling)
    }

    /// `_hips_ahead`: how far a run's clip carries the hips ahead of its feet's rest; a crawl's steps are centred where its
    /// clip has the feet, well behind where the body stands.
    fn hips_ahead<P: Pose>(&self, p: &P, s: &Stride) -> f64 {
        if !s.running && !s.crawling {
            return 0.0;
        }
        let ahead = self.legs.iter().fold(0.0, |sum, leg| {
            let at = if s.crawling {
                leg.ankle_now(p)
            } else {
                global_pose(p, leg.upper).origin
            };
            sum + (f64::from(at.z) - f64::from(leg.rest.z))
        });
        let share = if s.crawling { 1.0 } else { HIPS_AHEAD_SHARE };
        share * ahead / self.legs.len() as f64
    }

    /// `_twist_of`: a foot's heading from its body's, held while it stands and brought round while it swings.
    fn twist_of(&mut self, i: usize, body_yaw: f64, delta: f64) -> f64 {
        use std::f64::consts::PI;
        if self.yaw.len() <= i {
            self.yaw.resize(i + 1, 0.0);
            self.yaw[i] = body_yaw as f32;
        }
        let off = wrapf(f64::from(self.yaw[i]) - body_yaw, -PI, PI);
        let mut twist = clampf(off, -FOOT_TWIST, FOOT_TWIST);
        if !self.plant.is_planted(i) {
            twist = move_toward(twist, 0.0, FOOT_TURN * delta);
        }
        self.yaw[i] = (body_yaw + twist) as f32;
        twist
    }

    /// `_plant_feet`: each foot still on the floor for its stance and swung to its next step, the hips lowered where a leg would
    /// not reach. Returns the drop the hips keep.
    pub fn plant<P: Pose>(&mut self, p: &mut P, s: &Stride) -> f64 {
        if self.legs.is_empty() {
            return s.drop_kept;
        }
        self.lift_pelvis(p, Vec3::default(), &s.pelvis, s.held);
        let to_skeleton = s.to_world.affine_inverse();
        let ahead = vec(0.0, 0.0, self.hips_ahead(p, s));
        let mut feet: Vec<Vec3> = self
            .legs
            .iter()
            .map(|leg| s.to_world.xform(leg.rest + ahead))
            .collect();
        let speed = maxf(f64::from(s.velocity.length()), 0.05);
        let stride = self.cycle_metres(s);
        let pace = self.pace(s.speed);
        self.plant.duty = if s.running {
            self.run_duty(s.speed)
        } else {
            walk_duty(pace)
        };
        self.plant.reach = maxf(0.6, self.plant.duty * stride * 1.15);
        self.plant.lift = LIFT * maxf(1.0, self.look.height / TALL);
        self.plant.settle = swing_settle(pace);
        self.plant
            .step(fposmod(s.phase, 1.0), &mut feet, s.velocity, stride / speed);
        let body_yaw = f64::from(s.to_world.rows[0].z).atan2(f64::from(s.to_world.rows[2].z));

        // Each foot's heading and roll, `f32` as the script's packed arrays keep them.
        let mut turns = vec![(0.0_f32, 0.0_f32); self.legs.len()];
        let mut drop = 0.0;
        for i in 0..self.legs.len() {
            feet[i] = to_skeleton.xform(feet[i]);
            turns[i].0 = self.twist_of(i, body_yaw, s.delta) as f32;
            let leg = &self.legs[i];
            let hip = global_pose(p, leg.upper).origin;
            drop = maxf(drop, drop_for(leg, hip, feet[i], f64::from(turns[i].0)));
        }
        let length = self.legs[0].length;
        drop = minf(drop, if s.running { RUN_DIP } else { WALK_DIP } * length);
        let mut kept = s.drop_kept;
        if drop > kept {
            kept = move_toward(kept, drop, s.delta * DROP_FALL);
        }
        drop = maxf(kept, s.lean * LEAN_DROP * length);
        if drop > 0.0 {
            self.lift_pelvis(p, vec(0.0, -drop * s.held, 0.0), &s.pelvis, s.held);
        }

        for (i, leg) in self.legs.iter().enumerate() {
            let hip = global_pose(p, leg.upper).origin;
            let twist = f64::from(turns[i].0);
            let mut roll = roll_of(leg, hip, feet[i], twist) as f32;
            let ankle = rolled_ankle(leg, feet[i], twist, f64::from(roll));
            two_bone_to(p, leg.upper, leg.lower, leg.ankle, ankle, KNEE, s.held);
            if !self.plant.is_planted(i) {
                let risen = (f64::from(feet[i].y) - leg.up) / self.plant.lift;
                let hang = SWING_HANG_DEG.to_radians() * clampf(risen, 0.0, 1.0);
                roll = (f64::from(roll) + hang) as f32;
            }
            turns[i].1 = roll;
        }
        if self.look.limited && !s.running {
            self.limit_steps(p, s);
        }
        for (leg, &(twist, roll)) in self.legs.iter().zip(&turns) {
            carry_foot(p, leg, s.held);
            turn_foot(p, leg, twist, roll, s.held);
            keep_sole_up(p, leg);
        }
        kept
    }

    /// `_limit_leg_steps`: each leg bone turned only so far a second.
    fn limit_steps<P: Pose>(&mut self, p: &mut P, s: &Stride) {
        let most = LEG_TURN_DEG_PER_S.to_radians() * s.frame_delta;
        for (leg, prev) in self.legs.iter().zip(&mut self.prev) {
            for (bone, prev) in [leg.upper, leg.lower].into_iter().zip(prev) {
                let mut now = p.rot(bone);
                if let Some((before, _)) =
                    prev.filter(|&(_, frame)| frame >= s.frame - 1 && s.held > 0.01)
                {
                    let turn = f64::from(quat_angle_to(before, now));
                    if turn > most {
                        now = quat_slerp(before, now, (most / turn) as f32);
                        p.set_rot(bone, now);
                    }
                }
                *prev = Some((now, s.frame));
            }
        }
    }

    /// `_floor_hands`: the elbows, then the hands, swung up until they clear the floor.
    pub fn floor_hands<P: Pose>(&self, p: &mut P, to_self: &Xform) {
        for (upper, lower, hand) in &self.arms {
            swing_clear(p, to_self, *upper, &[*lower], ELBOW_CLEAR);
            swing_clear(p, to_self, *lower, hand, HAND_CLEAR);
        }
    }

    /// `_seat_on_floor`: a kneeling pose's hips lowered until the lowest ankle is on the floor.
    pub fn seat<P: Pose>(&self, p: &mut P, hips: i32) {
        if self.legs.is_empty() || hips < 0 {
            return;
        }
        let mut mover = p.parent(self.legs[0].upper);
        let mut walk = mover;
        while walk >= 0 {
            if walk == hips {
                mover = hips;
                break;
            }
            walk = p.parent(walk);
        }
        let above = p.parent(mover);
        for _ in 0..4 {
            let gap = self.legs.iter().fold(f64::INFINITY, |gap, leg| {
                minf(gap, f64::from(leg.ankle_now(p).y) - f64::from(leg.rest.y))
            });
            if gap <= SEATED || gap.is_infinite() {
                return;
            }
            let mut down = vec(0.0, -gap, 0.0);
            if above >= 0 {
                down = unturned(&global_pose(p, above), down);
            }
            let at = p.pose(mover).origin + down;
            p.set_pos(mover, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gs_sim_math::basis_from_quat;

    const STILL: Quat = [0.0, 0.0, 0.0, 1.0];

    struct Bones(Vec<(i32, Quat, Vec3)>);

    impl Pose for Bones {
        fn parent(&self, bone: i32) -> i32 {
            usize::try_from(bone).map_or(-1, |b| self.0[b].0)
        }
        fn pose(&self, bone: i32) -> Xform {
            let (_, q, origin) = self.0[bone as usize];
            Xform {
                rows: basis_from_quat(q),
                origin,
            }
        }
        fn rot(&self, bone: i32) -> Quat {
            self.0[bone as usize].1
        }
        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.0[bone as usize].1 = q;
        }
        fn set_pos(&mut self, bone: i32, v: Vec3) {
            self.0[bone as usize].2 = v;
        }
    }

    const HIPS: Vec3 = Vec3::new(0.0, 0.9, 0.0);
    /// Hips low enough for a leg to reach its foot flat; from `HIPS` it only reaches one rolled on its toe or heel.
    const BENT: Vec3 = Vec3::new(0.0, 0.84, 0.0);

    /// Root, hips, then thigh, shin and a foot hung from the root for each side.
    fn body() -> (Bones, ZombieLegs) {
        let mut bones = vec![(-1, STILL, Vec3::default()), (0, STILL, HIPS)];
        let mut legs = Vec::new();
        for x in [0.1, -0.1] {
            let upper = bones.len() as i32;
            let rest = Vec3::new(x, 0.1, 0.0);
            bones.push((1, STILL, Vec3::new(x, 0.0, 0.0)));
            bones.push((upper, STILL, Vec3::new(0.0, -0.4, 0.0)));
            bones.push((0, STILL, rest));
            legs.push(Leg {
                upper,
                lower: upper + 1,
                foot: upper + 2,
                shoe: -1,
                ankle: Vec3::new(0.0, -0.4, 0.0),
                rest,
                sole: [Vec3::new(0.0, -0.1, -0.1), Vec3::new(0.0, -0.1, 0.25)],
                length: 0.8,
                up: 0.1,
                ahead: 0.4,
                behind: 0.1,
                rest_turn: STILL,
                shoe_rest: STILL,
            });
        }
        let mut out = ZombieLegs::default();
        let look = Look {
            height: 1.75,
            run_duty: 0.0,
            run_stride: 1.0,
            limited: true,
        };
        out.bind(legs, look, Vec::new());
        (Bones(bones), out)
    }

    fn walking(z: f32, phase: f64, frame: i64) -> Stride {
        Stride {
            to_world: Xform {
                origin: Vec3::new(0.0, 0.0, z),
                ..Xform::IDENTITY
            },
            velocity: KNEE,
            pelvis: Pelvis {
                base: BENT,
                mean: BENT,
            },
            phase,
            speed: 1.0,
            held: 1.0,
            delta: 1.0 / 60.0,
            running: false,
            crawling: false,
            drop_kept: 0.0,
            lean: 0.0,
            frame,
            frame_delta: 1.0 / 60.0,
        }
    }

    #[test]
    fn a_planted_foot_keeps_its_place_in_the_world_under_a_walking_body() {
        let (mut p, mut legs) = body();
        let cycle = 2.0 * step_length(1.0, 1.75);
        let mut stood = Vec::new();
        for frame in 0..12 {
            let z = frame as f32 / 60.0;
            let kept = legs.plant(&mut p, &walking(z, 0.2 + f64::from(z) / cycle, frame));
            assert!((0.0..=WALK_DIP * 0.8).contains(&kept));
            stood.push(global_pose(&p, 4).origin.z + z);
        }
        assert!(legs.plant.is_planted(0));
        // Past the first frames, whose bent knee the turn cap may still be bringing in.
        let late = &stood[6..];
        assert!(late.iter().all(|z| (z - late[0]).abs() < 0.01), "{stood:?}");
    }

    #[test]
    fn a_standing_foot_stays_where_it_stood_when_the_hips_sway() {
        let (mut p, mut legs) = body();
        let at = |x: f32| Pelvis {
            base: Vec3::new(x, 0.88, 0.0),
            mean: Vec3::new(x, 0.88, 0.0),
        };
        legs.ground(&mut p, &Xform::IDENTITY, &at(0.0), 0.0, true);
        let first = legs.legs[0].ankle_now(&p);
        legs.ground(&mut p, &Xform::IDENTITY, &at(0.03), 0.0, true);
        let next = legs.legs[0].ankle_now(&p);
        assert!(first.distance_to(next) < 0.005, "{first:?} {next:?}");
        legs.rest(&mut p);
        assert!(legs.hold.is_empty());
    }

    #[test]
    fn a_kneeling_body_sits_down_to_its_lowest_ankle() {
        let (mut p, legs) = body();
        p.set_pos(1, Vec3::new(0.0, 1.3, 0.0));
        legs.seat(&mut p, 1);
        assert!((legs.legs[0].ankle_now(&p).y - 0.1).abs() < 0.011);
    }

    #[test]
    fn a_hand_under_the_floor_is_swung_clear_of_it() {
        let mut p = Bones(vec![
            (-1, STILL, Vec3::new(0.0, 0.3, 0.0)),
            (0, STILL, Vec3::new(0.0, -0.2, 0.05)),
            (1, STILL, Vec3::new(0.0, -0.2, 0.05)),
        ]);
        let legs = ZombieLegs {
            arms: vec![(0, 1, vec![2])],
            ..ZombieLegs::default()
        };
        legs.floor_hands(&mut p, &Xform::IDENTITY);
        assert!(f64::from(global_pose(&p, 1).origin.y) > ELBOW_CLEAR - 0.01);
        assert!(f64::from(global_pose(&p, 2).origin.y) > HAND_CLEAR - 0.01);
    }

    #[test]
    fn a_foot_in_reach_does_not_roll_and_one_out_of_reach_does() {
        let (_, legs) = body();
        let leg = &legs.legs[0];
        let hip = Vec3::new(0.1, 0.8, 0.0);
        let ankle = Vec3::new(0.1, 0.1, 0.0);
        assert_eq!(roll_of(leg, hip, ankle, 0.0), 0.0);
        assert!(roll_of(leg, hip, ankle - KNEE.scale(0.6), 0.0) > 0.0);
        assert!(roll_of(leg, hip, ankle + KNEE.scale(0.6), 0.0) < 0.0);
    }
}
