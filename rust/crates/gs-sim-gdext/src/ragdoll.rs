//! `GSSimRagdollPose`: a skinned ragdoll's bones put where its parts are, each physics step.
//!
//! The twin of `GSPlayerRagdoll._pose_bones` (gs-player-char): every carried bone's global pose
//! is `(base_inverse * part) * offset`, the part's global transform read from the engine, the
//! product in the engine's f32 order (`gs_sim_math::Xform`), and the bones written through
//! `Skeleton3D.set_bone_global_pose` in the same order as the script writes them. When two parts
//! carry one bone the later part's wins, as the script's dictionary keeps the last write. So every
//! bone pose is the script's to the bit; only the script's dictionary and variant math go.
//!
//! Once armed, `step` is the whole physics step of a falling body: the wall pass (a part that got
//! through a one-sided wall is put back), the walk of `_watch_motion` (each part's speed, the rest
//! clock) and the bones. It keeps each part's last place and speed and the rest clock, and answers
//! 0 unless the script has something to do: a landing, a stalled plank, a body at rest.
//!
//! `note_between` and `pose_between` draw between physics steps (`GSPlayerRagdoll.draw_between`): each part's transforms
//! before and after the last step stay here, and a frame hands over only how far through the step it is.
//!
//! `bends` and `brake` are the hinge brake: a lower limb about to turn past its stop is slowed.
//! `cones` and `brake_cones` are the cone brake, the same for the joints that swing and twist;
//! `reaches` and `hold_reach` are the reach pass, a limb whose end is through a wall moved back out.
//! The joints' passes are in [`tether`]; [`pass`] runs a tick's passes in one call and fades a body;
//! [`yard`] ticks and draws a whole yard of bodies.

pub(crate) mod bodies;
pub(crate) mod break_body;
pub(crate) mod drop;
pub(crate) mod pass;
pub(crate) mod solo;
mod tether;
mod topple;
mod yard;

use godot::classes::{
    Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, RigidBody3D, Skeleton3D,
};
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform, clampf, maxf, orthonormalized, rotation_quaternion, wrapf};

/// [method GSSimRagdollPose.step] answer bits: the one piece hit the floor lying down.
const LANDED: i32 = 1;
/// The script must look at its stalled plank or its settle time.
const REST: i32 = 2;
/// A plank is tried for landing from this age (the script's `age >= 0.25`).
const LAND_AGE: f64 = 0.25;

/// A turn within one step smaller than this (radians) is never braked (the script's `BRAKE_FROM`).
const BRAKE_FROM: f64 = 0.05;
/// How much of the way back from past a stop one step may take (the script's `BRAKE_BACK`).
const BRAKE_BACK: f64 = 0.3;
/// The share of a cone a part may use before it is braked (the script's `CONE_HOLD`).
const CONE_HOLD: f64 = 0.9;
/// The fastest a part past its cone is sent back, radians a second (the script's `CONE_RETURN_MAX`).
const CONE_RETURN_MAX: f64 = 5.0;

/// One bone write: the bone, the part (an index into the bodies) and the bone's offset in it.
struct Write {
    bone: i32,
    part: usize,
    offset: Xform,
}

/// Poses one ragdoll's skeleton; made per body, planned once its parts carry their bones.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRagdollPose {
    bodies: Vec<Gd<Node3D>>,
    writes: Vec<Write>,
    /// Scratch: each part's `base_inverse * global_transform` this step.
    at: Vec<Option<Xform>>,
    fall: Option<Fall>,
    bends: Vec<Bend>,
    cones: Vec<Cone>,
    reach: Option<Reach>,
    links: Vec<tether::Link>,
    driven: Vec<tether::Driven>,
    /// Each part's transform before and after the last noted step; empty until [method note_between].
    between: Vec<(Transform3D, Transform3D)>,
    /// The rigid meshes [method copies_between] moves, a part's one after another.
    copies: Vec<Copied>,
}

/// A rigid mesh hanging on part `part`, and its transform there at rest.
struct Copied {
    part: usize,
    mesh: Gd<Node3D>,
    rest: Xform,
}

/// An elbow or a knee: the script's `Bend`.
struct Bend {
    upper: Gd<RigidBody3D>,
    lower: Gd<RigidBody3D>,
    hinge: Hinge,
}

/// A bend's numbers: the axis in the upper part, the rest turn, the angle it was built at and its stops.
#[derive(Clone, Copy)]
struct Hinge {
    axis: Vec3,
    rest: Xform,
    start: f64,
    least: f64,
    most: f64,
}

impl Hinge {
    /// `Bend.angle()`, the parts' global bases given.
    fn angle(&self, upper: &Xform, lower: &Xform) -> f64 {
        let turned = upper.affine_inverse().mul(lower).mul(&self.rest);
        let [x, y, z, w] = rotation_quaternion(&turned.rows);
        let along = Vec3::new(x, y, z).dot(self.axis) as f64;
        let pi = std::f64::consts::PI;
        self.start + wrapf(2.0 * along.atan2(w as f64), -pi, pi)
    }

    /// The lower part's slowed spin, or `None` when it stays inside its stops this step.
    fn braked(
        &self,
        upper: &Xform,
        lower: &Xform,
        upper_spin: Vec3,
        spin: Vec3,
        delta: f64,
    ) -> Option<Vec3> {
        let axis = upper.basis_xform(self.axis);
        let rate = (spin - upper_spin).dot(axis) as f64;
        if rate.abs() * delta < BRAKE_FROM {
            return None;
        }
        let angle = self.angle(upper, lower);
        let (low, high) = (self.least - angle, self.most - angle);
        let low = if low < 0.0 { low } else { low * BRAKE_BACK };
        let high = if high > 0.0 { high } else { high * BRAKE_BACK };
        let allowed = clampf(rate * delta, low, high) / delta;
        (allowed != rate).then(|| spin + axis.scale(allowed - rate))
    }
}

/// A shoulder, a hip or a neck: the script's `Cone`.
struct Cone {
    parent: Gd<RigidBody3D>,
    child: Gd<RigidBody3D>,
    limit: ConeLimit,
}

/// A cone's numbers: its axis in the parent, the part's own long axis, the rest turn and the spans.
#[derive(Clone, Copy)]
struct ConeLimit {
    axis: Vec3,
    along: Vec3,
    rest: Xform,
    swing: f64,
    twist: f64,
}

impl ConeLimit {
    /// `Cone.twist_angle()`, the parts' global bases given.
    fn twist_angle(&self, parent: &Xform, child: &Xform) -> f64 {
        let square = |t: &Xform| Xform {
            rows: orthonormalized(&t.rows),
            origin: Vec3::default(),
        };
        let turned = square(parent)
            .affine_inverse()
            .mul(&square(child))
            .mul(&self.rest);
        let [x, y, z, w] = rotation_quaternion(&turned.rows);
        let along = Vec3::new(x, y, z).dot(self.axis) as f64;
        let pi = std::f64::consts::PI;
        wrapf(2.0 * along.atan2(w as f64), -pi, pi)
    }

    /// The part's slowed spin, or `None` when it stays inside its cone this step.
    fn braked(
        &self,
        parent: &Xform,
        child: &Xform,
        parent_spin: Vec3,
        spin: Vec3,
        delta: f64,
    ) -> Option<Vec3> {
        let rel = spin - parent_spin;
        let centre = parent.basis_xform(self.axis);
        let limb = child.basis_xform(self.along);
        let out = centre.cross(limb).normalized();
        let mut change = Vec3::default();
        if out != Vec3::default() {
            let angle = f64::from(centre.angle_to(limb));
            change = change
                + out.scale(cone_excess(
                    f64::from(rel.dot(out)),
                    angle,
                    self.swing,
                    delta,
                ));
        }
        let turned = self.twist_angle(parent, child);
        let about = limb.scale(if turned < 0.0 { -1.0 } else { 1.0 });
        let rate = f64::from(rel.dot(about));
        change = change + about.scale(cone_excess(rate, turned.abs(), self.twist, delta));
        (change != Vec3::default()).then(|| spin - change)
    }
}

/// `_cone_excess`: how much of an outward [param rate] to take off a part [param angle] from its centre.
fn cone_excess(rate: f64, angle: f64, span: f64, delta: f64) -> f64 {
    let room = span * CONE_HOLD - angle;
    let share = if room > 0.0 { 1.0 } else { BRAKE_BACK };
    maxf(rate - maxf(room * share / delta, -CONE_RETURN_MAX), 0.0)
}

/// Every part's own middle and the ends looked at from it.
struct Reach {
    ray: Gd<PhysicsRayQueryParameters3D>,
    parts: Vec<Reaching>,
}

struct Reaching {
    body: Option<Gd<RigidBody3D>>,
    centre: Vec3,
    /// The ends in the part's own frame, in the script's order.
    ends: Vec<Vec3>,
}

impl Reach {
    /// the reach pass: the ends [param turn] looks at of every part, each read where the last one left it.
    fn hold(&mut self, turn: EndTurn) {
        let mut space: Option<Gd<PhysicsDirectSpaceState3D>> = None;
        // The part whose middle says which side of a wall is the body's: the first, or for it the second.
        let second = 1.min(self.parts.len().saturating_sub(1));
        for i in 0..self.parts.len() {
            let Some(mut body) = alive(&self.parts[i].body) else {
                continue;
            };
            if space.is_none() {
                space = body.get_world_3d().and_then(|w| w.get_direct_space_state());
            }
            let Some(space) = space.as_mut() else {
                return;
            };
            let trunk = &self.parts[if i > 0 { 0 } else { second }];
            let part = &self.parts[i];
            let mut at = from_godot(&body.get_global_transform());
            for (nth, &end) in part.ends.iter().enumerate() {
                if turn.skips(nth) {
                    continue;
                }
                if hold_end(
                    space,
                    &mut self.ray,
                    &mut body,
                    &at,
                    part.centre,
                    end,
                    trunk,
                ) {
                    at = from_godot(&body.get_global_transform());
                }
            }
        }
    }
}

/// Which of a part's ends one pass looks at.
#[derive(Clone, Copy)]
enum EndTurn {
    All,
    Even,
    Odd,
}

impl EndTurn {
    /// The turn of a counter: negative for every end, else by whether it is even.
    fn of(turn: i64) -> Self {
        match turn {
            t if t < 0 => Self::All,
            t if t & 1 == 0 => Self::Even,
            _ => Self::Odd,
        }
    }

    /// Whether this pass leaves out end [param nth]. A box's corners go by how many of their sides are
    /// positive, so each pass has two opposite corners of every face; a limb's two ends take turns.
    fn skips(self, nth: usize) -> bool {
        let odd = nth.count_ones() & 1 == 1;
        match self {
            Self::All => false,
            Self::Even => odd,
            Self::Odd => !odd,
        }
    }
}

/// `_hold_end`: a part [param at] a place where its [param end] is through a wall its middle is in front of
/// moves back out. True when it moved.
fn hold_end(
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    ray: &mut Gd<PhysicsRayQueryParameters3D>,
    body: &mut Gd<RigidBody3D>,
    at: &Xform,
    middle: Vec3,
    end: Vec3,
    trunk: &Reaching,
) -> bool {
    let (centre, tip) = (at.xform(middle), at.xform(end));
    let Some((hit, normal)) = first_hit(space, ray, vector3(tip), vector3(centre)) else {
        return false;
    };
    if first_hit(space, ray, vector3(centre), vector3(tip)).is_some() {
        return false;
    }
    let Some(held) = alive(&trunk.body) else {
        return false;
    };
    let from = from_godot(&held.get_global_transform()).xform(trunk.centre);
    if crossing(space, ray, vector3(from), vector3(centre)).is_some() {
        return false;
    }
    let (out, normal) = pushed_out(vec3(hit), vec3(normal), centre, tip);
    let now = vec3(body.get_global_position());
    body.set_global_position(vector3(now + out));
    let v = vec3(body.get_linear_velocity());
    let into = f64::from(v.dot(normal));
    if into < 0.0 {
        body.set_linear_velocity(vector3(v - normal.scale(into)));
    }
    true
}

/// How far a part moves so its [param tip] is 1 cm in front of a wall met at [param hit], and the
/// wall's normal turned to the side of the part's [param centre].
fn pushed_out(hit: Vec3, normal: Vec3, centre: Vec3, tip: Vec3) -> (Vec3, Vec3) {
    let normal = if normal.dot(centre - tip) < 0.0 {
        -normal
    } else {
        normal
    };
    let depth = f64::from((hit - tip).dot(normal));
    (normal.scale(depth + 0.01), normal)
}

/// The ends of a box round its [param centre]: a limb's two, or every corner of a [param wide] part.
fn reach_ends(size: Vec3, centre: Vec3, wide: bool) -> Vec<Vec3> {
    let side = |half: f32, positive: bool| if positive { half } else { -half };
    if wide {
        let half = size.scale(0.5);
        return (0..8)
            .map(|corner| {
                centre
                    + Vec3::new(
                        side(half.x, corner & 1 != 0),
                        side(half.y, corner & 2 != 0),
                        side(half.z, corner & 4 != 0),
                    )
            })
            .collect();
    }
    let s = [size.x, size.y, size.z];
    let longest = if s[0] < s[1] {
        if s[1] < s[2] { 2 } else { 1 }
    } else if s[0] < s[2] {
        2
    } else {
        0
    };
    let mut half = [0.0; 3];
    half[longest] = s[longest] * 0.5;
    let half = Vec3::new(half[0], half[1], half[2]);
    vec![centre + half, centre + -half]
}

fn alive(body: &Option<Gd<RigidBody3D>>) -> Option<Gd<RigidBody3D>> {
    body.as_ref().filter(|b| b.is_instance_valid()).cloned()
}

/// What `arm` was given and what the steps since have left behind.
struct Fall {
    skeleton: Option<Gd<Skeleton3D>>,
    base_inverse: Transform3D,
    anchor: Vector3,
    hold_walls: bool,
    ray: Gd<PhysicsRayQueryParameters3D>,
    parts: Vec<Falling>,
    clock: Clock,
}

struct Falling {
    body: Option<Gd<RigidBody3D>>,
    last_pos: Option<Vector3>,
    last_speed: Option<f64>,
}

/// The rest clock and the limits it is read against.
#[derive(Clone, Copy, Default)]
struct Clock {
    settle_speed: f64,
    settle_time: f64,
    max_sim_time: f64,
    land_speed: f64,
    stall_seconds: f64,
    give_up_age: f64,
    still_for: f64,
    fastest: f64,
    land_was: f64,
}

impl Clock {
    fn new(limits: &[f64], still_for: f64) -> Option<Self> {
        let &[
            settle_speed,
            settle_time,
            max_sim_time,
            land_speed,
            stall_seconds,
            give_up_age,
        ] = limits
        else {
            return None;
        };
        Some(Self {
            settle_speed,
            settle_time,
            max_sim_time,
            land_speed,
            stall_seconds,
            give_up_age,
            still_for,
            ..Self::default()
        })
    }

    /// Ages the clock by this step's fastest part, and says whether the script has to look.
    /// [param plank]: one piece, not landed, that turns into a jointed body when it does.
    fn rest(&mut self, delta: f64, fastest: f64, age: f64, simulated: f64, plank: bool) -> bool {
        self.fastest = fastest;
        self.still_for = if fastest < self.settle_speed {
            self.still_for + delta
        } else {
            0.0
        };
        (plank && (self.still_for >= self.stall_seconds || age >= self.give_up_age))
            || self.still_for >= self.settle_time
            || simulated >= self.max_sim_time
    }
}

impl Fall {
    /// the wall pass: any part whose way since the last step crosses a wall goes back in front of it.
    fn hold(&mut self) {
        let mut space: Option<Gd<PhysicsDirectSpaceState3D>> = None;
        for part in &mut self.parts {
            let Some(body) = part.body.as_mut().filter(|b| b.is_instance_valid()) else {
                continue;
            };
            let now = body.get_global_position();
            let before = part.last_pos.unwrap_or(self.anchor);
            if !now.is_finite() {
                body.set_global_position(before);
                body.set_linear_velocity(Vector3::ZERO);
                body.set_angular_velocity(Vector3::ZERO);
                continue;
            }
            let way = vec3(before) - vec3(now);
            if f64::from(way.length_squared()) < 0.0001 {
                part.last_pos.get_or_insert(now);
                continue;
            }
            part.last_pos = Some(now);
            if space.is_none() {
                space = body.get_world_3d().and_then(|w| w.get_direct_space_state());
            }
            let Some(space) = space.as_mut() else {
                return;
            };
            let Some((at, normal)) = crossing(space, &mut self.ray, before, now) else {
                continue;
            };
            let (back, turned) = put_back(vec3(at), vec3(normal), way);
            let back = vector3(back);
            body.set_global_position(back);
            part.last_pos = Some(back);
            let v = vec3(body.get_linear_velocity());
            let into = v.dot(turned);
            if into < 0.0 {
                body.set_linear_velocity(vector3(v - turned.scale(f64::from(into))));
            }
        }
    }

    /// The walk of `_watch_motion`: each part's speed, whether the one piece landed, the rest clock.
    fn watch(&mut self, delta: f64, age: f64, simulated: f64, landed: bool, plank: bool) -> i32 {
        let one = self.parts.len() == 1;
        let mut out = 0;
        let mut fastest = 0.0;
        for part in &mut self.parts {
            let Some(body) = part.body.as_ref().filter(|b| b.is_instance_valid()) else {
                continue;
            };
            let speed = f64::from(vec3(body.get_linear_velocity()).length());
            if one && !landed && age >= LAND_AGE && body.get_contact_count() > 0 {
                let up = body.get_global_basis().rows[1].y;
                let was = part.last_speed.unwrap_or(speed);
                if f64::from(up.abs()) <= 0.3 && was >= self.clock.land_speed {
                    self.clock.land_was = was;
                    out |= LANDED;
                }
            }
            part.last_speed = Some(speed);
            let spin = f64::from(vec3(body.get_angular_velocity()).length());
            fastest = maxf(fastest, maxf(speed, spin * 0.2));
        }
        if self
            .clock
            .rest(delta, fastest, age, simulated, one && plank && !landed)
        {
            out |= REST;
        }
        out
    }
}

/// What the script and the [`yard`] both run, uncounted.
impl GSSimRagdollPose {
    /// [method step].
    fn advance(&mut self, delta: f64, age: f64, simulated: f64, landed: bool, plank: bool) -> i32 {
        let Some(mut fall) = self.fall.take() else {
            return REST;
        };
        if fall.hold_walls {
            fall.hold();
        }
        let out = fall.watch(delta, age, simulated, landed, plank);
        if out == 0
            && let Some(skeleton) = fall.skeleton.as_mut().filter(|s| s.is_instance_valid())
        {
            self.write_bones(skeleton, &from_godot(&fall.base_inverse));
        }
        self.fall = Some(fall);
        out
    }

    /// [method pose_between] on a skeleton known to be there.
    fn draw_between(
        &mut self,
        skeleton: &mut Gd<Skeleton3D>,
        base_inverse: &Transform3D,
        fraction: f64,
    ) -> bool {
        if self.between.is_empty() || self.between.len() != self.at.len() {
            return false;
        }
        let base_inverse = from_godot(base_inverse);
        for (at, (from, to)) in self.at.iter_mut().zip(&self.between) {
            *at = Some(base_inverse.mul(&from_godot(&interpolated(from, to, fraction))));
        }
        self.write_planned(skeleton);
        true
    }

    /// [method copies_between].
    fn move_copies(&mut self, fraction: f64) {
        let mut last: Option<(usize, Xform)> = None;
        for copy in &mut self.copies {
            let off = match last {
                Some((part, off)) if part == copy.part => off,
                _ => {
                    let (Some(body), Some((from, to))) =
                        (self.bodies.get(copy.part), self.between.get(copy.part))
                    else {
                        continue;
                    };
                    if !body.is_instance_valid() {
                        continue;
                    }
                    let drawn = from_godot(&interpolated(from, to, fraction));
                    from_godot(&body.get_global_transform())
                        .affine_inverse()
                        .mul(&drawn)
                }
            };
            last = Some((copy.part, off));
            if copy.mesh.is_instance_valid() {
                copy.mesh.set_transform(to_godot(&off.mul(&copy.rest)));
            }
        }
    }

    fn landing_speed(&self) -> f64 {
        self.fall.as_ref().map_or(0.0, |f| f.clock.land_was)
    }

    fn rested(&self) -> f64 {
        self.fall.as_ref().map_or(0.0, |f| f.clock.still_for)
    }
}

#[godot_api]
impl GSSimRagdollPose {
    /// Plans the writes. Entry `i` of [param bones], [param offsets] and [param part_of] is one
    /// part's carried bone (parts in order, each part's bones in order), [param part_of] its index
    /// into [param bodies]; [param order] is the write order (parents first). Returns how many
    /// bones each [method pose] writes.
    #[func]
    fn plan(
        &mut self,
        bodies: Array<Gd<Node3D>>,
        part_of: PackedInt32Array,
        bones: PackedInt32Array,
        offsets: Array<Transform3D>,
        order: PackedInt32Array,
    ) -> i32 {
        crate::calls::hit("GSSimRagdollPose.plan");
        self.bodies = bodies.iter_shared().collect();
        self.at = vec![None; self.bodies.len()];
        let parts = part_of.as_slice();
        let picked = write_plan(bones.as_slice(), order.as_slice());
        self.writes = picked
            .into_iter()
            .filter_map(|e| {
                let part = usize::try_from(*parts.get(e)?).ok()?;
                if part >= self.bodies.len() {
                    return None;
                }
                Some(Write {
                    bone: bones.as_slice()[e],
                    part,
                    offset: from_godot(&offsets.get(e)?),
                })
            })
            .collect();
        self.fall = None;
        self.bends.clear();
        self.cones.clear();
        self.reach = None;
        self.between.clear();
        self.copies.clear();
        self.writes.len() as i32
    }

    /// [method plan] from the body's parts: fills `bodies` and `offsets`, the script's own lists, in place.
    #[func]
    pub(super) fn plan_parts(
        &mut self,
        parts: godot::builtin::AnyArray,
        mut bodies: Array<Gd<Node3D>>,
        mut offsets: Array<Transform3D>,
        order: PackedInt32Array,
    ) -> i32 {
        crate::calls::hit("GSSimRagdollPose.plan_parts");
        bodies.clear();
        offsets.clear();
        let mut part_of = PackedInt32Array::new();
        let mut bones = PackedInt32Array::new();
        for (p, part) in parts.iter_shared().enumerate() {
            let Ok(part) = part.try_to::<Gd<godot::classes::Object>>() else {
                continue;
            };
            let Ok(body) = part.get("body").try_to::<Gd<Node3D>>() else {
                continue;
            };
            bodies.push(&body);
            let carried: PackedInt32Array = part.get("bones").try_to().unwrap_or_default();
            let at: Array<Transform3D> = part.get("bone_offsets").try_to().unwrap_or_default();
            for (i, &bone) in carried.as_slice().iter().enumerate() {
                part_of.push(p as i32);
                bones.push(bone);
                offsets.push(at.get(i).unwrap_or_default());
            }
        }
        self.plan(bodies, part_of, bones, offsets, order)
    }

    /// Readies the planned parts for [method step]. [param skeleton] may be null (a body of rigid
    /// meshes); [param anchor] is where a part is taken to have been before its first step;
    /// [param hold_walls] and [param mask] are the wall check's. [param limits]: settle speed,
    /// settle time, longest simulation, landing speed, a plank's stall seconds and give-up age.
    /// [param still_for] carries the rest clock over from the body's last parts. False when
    /// [param limits] is not those six.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn arm(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        base_inverse: Transform3D,
        anchor: Vector3,
        hold_walls: bool,
        mask: u32,
        limits: PackedFloat64Array,
        still_for: f64,
    ) -> bool {
        crate::calls::hit("GSSimRagdollPose.arm");
        let Some(clock) = Clock::new(limits.as_slice(), still_for) else {
            self.fall = None;
            return false;
        };
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collision_mask(mask);
        self.fall = Some(Fall {
            skeleton,
            base_inverse,
            anchor,
            hold_walls,
            ray,
            parts: self
                .bodies
                .iter()
                .map(|b| Falling {
                    body: b.clone().try_cast::<RigidBody3D>().ok(),
                    last_pos: None,
                    last_speed: None,
                })
                .collect(),
            clock,
        });
        true
    }

    /// One physics step: walls held, motion watched, bones posed. [param simulated] is how long the
    /// body has moved since it was built or woken, [param plank] whether it turns jointed when it
    /// lands. 0 when that was all; otherwise the bones are not posed yet and the script acts first:
    /// 1 for a landing (see [method land_was]), 2 for a stalled plank or a body at rest, or both.
    #[func]
    fn step(&mut self, delta: f64, age: f64, simulated: f64, landed: bool, plank: bool) -> i32 {
        crate::calls::hit("GSSimRagdollPose.step");
        self.advance(delta, age, simulated, landed, plank)
    }

    /// Hands over the body's elbows and knees for [method brake], one entry of each array a bend:
    /// the two parts, the axis in the upper one, the rest turn, and in [param stops] the angle it
    /// was built at, its least and its most. False (and none kept) when the sizes do not match.
    #[func]
    pub(super) fn bends(
        &mut self,
        uppers: Array<Gd<RigidBody3D>>,
        lowers: Array<Gd<RigidBody3D>>,
        axes: PackedVector3Array,
        rests: Array<Basis>,
        stops: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimRagdollPose.bends");
        self.bends.clear();
        let n = uppers.len();
        if lowers.len() != n || axes.len() != n || rests.len() != n || stops.len() != n * 3 {
            return false;
        }
        let parts = uppers.iter_shared().zip(lowers.iter_shared());
        let numbers = axes.as_slice().iter().zip(rests.iter_shared());
        self.bends = parts
            .zip(numbers.zip(stops.as_slice().as_chunks::<3>().0))
            .map(|((upper, lower), ((axis, rest), stop))| Bend {
                upper,
                lower,
                hinge: Hinge {
                    axis: vec3(*axis),
                    rest: from_godot(&Transform3D::new(rest, Vector3::ZERO)),
                    start: stop[0],
                    least: stop[1],
                    most: stop[2],
                },
            })
            .collect();
        true
    }

    /// the hinge brake: slows each lower limb that would turn past its stop within [param delta].
    #[func]
    fn brake(&mut self, delta: f64) {
        crate::calls::hit("GSSimRagdollPose.brake");
        if delta <= 0.0 {
            return;
        }
        for b in &mut self.bends {
            if !b.upper.is_instance_valid() || !b.lower.is_instance_valid() {
                continue;
            }
            let slowed = b.hinge.braked(
                &from_godot(&b.upper.get_global_transform()),
                &from_godot(&b.lower.get_global_transform()),
                vec3(b.upper.get_angular_velocity()),
                vec3(b.lower.get_angular_velocity()),
                delta,
            );
            if let Some(spin) = slowed {
                b.lower.set_angular_velocity(vector3(spin));
            }
        }
    }

    /// Hands over the body's cones for [method brake_cones], one entry of each array a joint: the
    /// two parts, the cone's axis in the first, the second's long axis, the rest turn, and in
    /// [param spans] its swing and its twist. False (and none kept) when the sizes do not match.
    #[func]
    pub(super) fn cones(
        &mut self,
        parents: Array<Gd<RigidBody3D>>,
        children: Array<Gd<RigidBody3D>>,
        axes: PackedVector3Array,
        alongs: PackedVector3Array,
        rests: Array<Basis>,
        spans: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimRagdollPose.cones");
        self.cones.clear();
        let n = parents.len();
        let sizes = [children.len(), axes.len(), alongs.len(), rests.len()];
        if sizes != [n; 4] || spans.len() != n * 2 {
            return false;
        }
        let (axes, alongs, spans) = (axes.as_slice(), alongs.as_slice(), spans.as_slice());
        let parts = parents.iter_shared().zip(children.iter_shared());
        self.cones = parts
            .zip(rests.iter_shared())
            .enumerate()
            .map(|(i, ((parent, child), rest))| Cone {
                parent,
                child,
                limit: ConeLimit {
                    axis: vec3(axes[i]),
                    along: vec3(alongs[i]),
                    rest: from_godot(&Transform3D::new(rest, Vector3::ZERO)),
                    swing: spans[i * 2],
                    twist: spans[i * 2 + 1],
                },
            })
            .collect();
        true
    }

    /// the cone brake: slows each part that would swing or twist past its cone within [param delta].
    #[func]
    fn brake_cones(&mut self, delta: f64) {
        crate::calls::hit("GSSimRagdollPose.brake_cones");
        if delta <= 0.0 {
            return;
        }
        for c in &mut self.cones {
            if !c.parent.is_instance_valid() || !c.child.is_instance_valid() {
                continue;
            }
            let slowed = c.limit.braked(
                &from_godot(&c.parent.get_global_transform()),
                &from_godot(&c.child.get_global_transform()),
                vec3(c.parent.get_angular_velocity()),
                vec3(c.child.get_angular_velocity()),
                delta,
            );
            if let Some(spin) = slowed {
                c.child.set_angular_velocity(vector3(spin));
            }
        }
    }

    /// Hands over the planned parts' boxes for [method hold_reach], one entry of each array a part
    /// in the order of [method plan]'s bodies: its size, its middle in the part's frame, and 1 for a
    /// wide one (the trunk, the head, a thick limb). [param mask] is the wall check's. False (and none kept) when the sizes do not match.
    #[func]
    pub(super) fn reaches(
        &mut self,
        sizes: PackedVector3Array,
        centres: PackedVector3Array,
        wide: PackedByteArray,
        mask: u32,
    ) -> bool {
        crate::calls::hit("GSSimRagdollPose.reaches");
        self.reach = None;
        if [sizes.len(), centres.len(), wide.len()] != [self.bodies.len(); 3] {
            return false;
        }
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collision_mask(mask);
        let boxes = sizes.as_slice().iter().zip(centres.as_slice());
        let parts = self.bodies.iter().zip(boxes.zip(wide.as_slice()));
        self.reach = Some(Reach {
            ray,
            parts: parts
                .map(|(body, ((&size, &centre), &wide))| Reaching {
                    body: body.clone().try_cast::<RigidBody3D>().ok(),
                    centre: vec3(centre),
                    ends: reach_ends(vec3(size), vec3(centre), wide != 0),
                })
                .collect(),
        });
        true
    }

    /// the reach pass: moves each part back whose end is through a wall its middle is in front of.
    #[func]
    fn hold_reach(&mut self) {
        crate::calls::hit("GSSimRagdollPose.hold_reach");
        if let Some(reach) = &mut self.reach {
            reach.hold(EndTurn::All);
        }
    }

    /// [method hold_reach] over half of each part's ends, the other half when [param turn] is odd: a
    /// counter passed in sees every end in two steps for half the rays. A negative turn looks at all.
    #[func]
    fn hold_reach_turn(&mut self, turn: i64) {
        crate::calls::hit("GSSimRagdollPose.hold_reach_turn");
        if let Some(reach) = &mut self.reach {
            reach.hold(EndTurn::of(turn));
        }
    }

    /// How fast the plank was moving the step before it landed.
    #[func]
    fn land_was(&self) -> f64 {
        crate::calls::hit("GSSimRagdollPose.land_was");
        self.landing_speed()
    }

    /// Part [param part]'s speed at the last step, or -1 before its first.
    #[func]
    pub(super) fn last_speed(&self, part: i32) -> f64 {
        crate::calls::hit("GSSimRagdollPose.last_speed");
        usize::try_from(part)
            .ok()
            .and_then(|i| self.fall.as_ref()?.parts.get(i)?.last_speed)
            .unwrap_or(-1.0)
    }

    /// Seconds every part has been slower than the settle speed.
    #[func]
    pub(super) fn still_for(&self) -> f64 {
        crate::calls::hit("GSSimRagdollPose.still_for");
        self.rested()
    }

    /// The fastest part's speed at the last step.
    #[func]
    fn fastest(&self) -> f64 {
        crate::calls::hit("GSSimRagdollPose.fastest");
        self.fall.as_ref().map_or(0.0, |f| f.clock.fastest)
    }

    /// Starts the rest clock again (the script's `_still_for = 0.0`).
    #[func]
    pub(super) fn stir(&mut self) {
        crate::calls::hit("GSSimRagdollPose.stir");
        if let Some(fall) = &mut self.fall {
            fall.clock.still_for = 0.0;
        }
    }

    /// The box round [param points] moved by [param to_local], the outer 5 % (3 % in height)
    /// trimmed off unless [param whole]. Empty for no points.
    #[func]
    pub(super) fn trimmed(
        &self,
        points: PackedVector3Array,
        to_local: Transform3D,
        whole: bool,
    ) -> Aabb {
        crate::calls::hit("GSSimRagdollPose.trimmed");
        let to_local = from_godot(&to_local);
        let local: Vec<Vec3> = points
            .as_slice()
            .iter()
            .map(|p| to_local.xform(vec3(*p)))
            .collect();
        let Some((lo, hi)) = trimmed(&local, whole) else {
            return Aabb::default();
        };
        Aabb::new(vector3(lo), vector3(hi - lo))
    }

    /// Writes every planned bone's global pose into [param skeleton], parts read where they are
    /// now; [param base_inverse] is the inverse of the skeleton's transform when built.
    #[func]
    pub(super) fn pose(&mut self, skeleton: Option<Gd<Skeleton3D>>, base_inverse: Transform3D) {
        crate::calls::hit("GSSimRagdollPose.pose");
        let Some(mut skeleton) = skeleton else {
            return;
        };
        self.write_bones(&mut skeleton, &from_godot(&base_inverse));
    }

    /// Notes where a physics step left the parts, for [method pose_between]. The first note since the plan or
    /// [method forget_between] has no step before it. A part that is freed or not finite keeps its last place.
    #[func]
    fn note_between(&mut self) {
        crate::calls::hit("GSSimRagdollPose.note_between");
        let first = self.between.len() != self.bodies.len();
        if first {
            self.between = vec![(Transform3D::IDENTITY, Transform3D::IDENTITY); self.bodies.len()];
        }
        for ((from, to), body) in self.between.iter_mut().zip(&self.bodies) {
            let now = body
                .is_instance_valid()
                .then(|| body.get_global_transform());
            if first {
                let now = now.unwrap_or(Transform3D::IDENTITY);
                (*from, *to) = (now, now);
                continue;
            }
            *from = *to;
            if let Some(now) = now.filter(Transform3D::is_finite) {
                *to = now;
            }
        }
    }

    /// Gives every part a last step before its first note, [param from] to [param to] in the order planned, so the
    /// first [method note_between] has a step to draw within. Ignored unless there is one of each for every part.
    #[func]
    pub(super) fn seed_between(&mut self, from: Array<Transform3D>, to: Array<Transform3D>) {
        crate::calls::hit("GSSimRagdollPose.seed_between");
        if from.len() != self.bodies.len() || to.len() != self.bodies.len() {
            return;
        }
        self.between = from.iter_shared().zip(to.iter_shared()).collect();
    }

    /// Drops what [method note_between] kept.
    #[func]
    pub(super) fn forget_between(&mut self) {
        crate::calls::hit("GSSimRagdollPose.forget_between");
        self.between.clear();
    }

    /// [method pose] with every part [param fraction] of the way through the last noted step, the parts untouched.
    /// False, and nothing written, before the first [method note_between].
    #[func]
    pub(crate) fn pose_between(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        base_inverse: Transform3D,
        fraction: f64,
    ) -> bool {
        crate::calls::hit("GSSimRagdollPose.pose_between");
        skeleton.is_some_and(|mut s| self.draw_between(&mut s, &base_inverse, fraction))
    }

    /// Part [param part]'s transform [param fraction] of the way through the last noted step, for the rigid meshes
    /// the script moves itself; the identity for a part never noted.
    #[func]
    pub(super) fn between_at(&self, part: i32, fraction: f64) -> Transform3D {
        crate::calls::hit("GSSimRagdollPose.between_at");
        usize::try_from(part)
            .ok()
            .and_then(|p| self.between.get(p))
            .map_or(Transform3D::IDENTITY, |(from, to)| {
                interpolated(from, to, fraction)
            })
    }

    /// Takes the rigid meshes that hang on the parts, for [method copies_between]: mesh `i` of [param meshes] is
    /// part [param part_of]`[i]`'s, at [param rest]`[i]` in it. One part's meshes come one after another.
    #[func]
    pub(super) fn plan_copies(
        &mut self,
        part_of: PackedInt32Array,
        meshes: Array<Gd<Node3D>>,
        rest: Array<Transform3D>,
    ) {
        crate::calls::hit("GSSimRagdollPose.plan_copies");
        self.copies = part_of
            .as_slice()
            .iter()
            .zip(meshes.iter_shared())
            .zip(rest.iter_shared())
            .filter_map(|((&part, mesh), rest)| {
                Some(Copied {
                    part: usize::try_from(part).ok()?,
                    mesh,
                    rest: from_godot(&rest),
                })
            })
            .collect();
    }

    /// The script's `_copies_between`: every planned mesh moved within its part to where the part is drawn
    /// [param fraction] of the way through the last noted step.
    #[func]
    pub(crate) fn copies_between(&mut self, fraction: f64) {
        crate::calls::hit("GSSimRagdollPose.copies_between");
        self.move_copies(fraction);
    }
}

/// The engine's own `from.interpolate_with(to, fraction)`, called rather than repeated so it is the script's to the bit.
fn interpolated(from: &Transform3D, to: &Transform3D, fraction: f64) -> Transform3D {
    from.to_variant()
        .call(
            "interpolate_with",
            &[to.to_variant(), fraction.to_variant()],
        )
        .to()
}

impl GSSimRagdollPose {
    fn write_bones(&mut self, skeleton: &mut Gd<Skeleton3D>, base_inverse: &Xform) {
        for (at, body) in self.at.iter_mut().zip(&self.bodies) {
            // A freed part writes nothing: its bones keep their last pose.
            *at = body
                .is_instance_valid()
                .then(|| base_inverse.mul(&from_godot(&body.get_global_transform())));
        }
        self.write_planned(skeleton);
    }

    /// Writes the planned bones from the parts' places in `at`.
    fn write_planned(&self, skeleton: &mut Gd<Skeleton3D>) {
        for w in &self.writes {
            if let Some(at) = &self.at[w.part] {
                skeleton.set_bone_global_pose(w.bone, to_godot(&at.mul(&w.offset)));
            }
        }
    }
}

/// What lies between two points, from either end: a ray meeting the back of a one-sided triangle
/// reports nothing, so one cast misses a wall crossed the wrong way.
fn crossing(
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    ray: &mut Gd<PhysicsRayQueryParameters3D>,
    a: Vector3,
    b: Vector3,
) -> Option<(Vector3, Vector3)> {
    first_hit(space, ray, a, b).or_else(|| first_hit(space, ray, b, a))
}

/// Where a ray from [param from] to [param to] first hits, and the normal there.
fn first_hit(
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    ray: &mut Gd<PhysicsRayQueryParameters3D>,
    from: Vector3,
    to: Vector3,
) -> Option<(Vector3, Vector3)> {
    ray.set_from(from);
    ray.set_to(to);
    let hit = space.intersect_ray(&*ray);
    if hit.is_empty() {
        return None;
    }
    Some((hit.get("position")?.to(), hit.get("normal")?.to()))
}

/// Where a part that crossed a wall at [param at] goes, and the wall's normal turned to the side
/// it came from; [param way] is from where it is to where it was.
fn put_back(at: Vec3, normal: Vec3, way: Vec3) -> (Vec3, Vec3) {
    let turned = if normal.dot(way) < 0.0 {
        -normal
    } else {
        normal
    };
    (at + turned.scale(0.08), turned)
}

fn trimmed(points: &[Vec3], whole: bool) -> Option<(Vec3, Vec3)> {
    if points.is_empty() {
        return None;
    }
    let axis = |of: fn(&Vec3) -> f32, cut: f64| {
        let mut values: Vec<f32> = points.iter().map(of).collect();
        let cut = if whole { 0.0 } else { cut };
        (quantile(&mut values, cut), quantile(&mut values, 1.0 - cut))
    };
    let (x0, x1) = axis(|p| p.x, 0.05);
    let (y0, y1) = axis(|p| p.y, 0.03);
    let (z0, z1) = axis(|p| p.z, 0.05);
    Some((Vec3::new(x0, y0, z0), Vec3::new(x1, y1, z1)))
}

/// The value [param q] of the way up the sorted [param values], which must not be empty.
fn quantile(values: &mut [f32], q: f64) -> f32 {
    let last = values.len() - 1;
    let at = clampf((q * last as f64).trunc(), 0.0, last as f64) as usize;
    *values.select_nth_unstable_by(at, f32::total_cmp).1
}

fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn vector3(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// For each bone of [param order] that an entry carries, the last such entry, in write order.
fn write_plan(bones: &[i32], order: &[i32]) -> Vec<usize> {
    let mut last = std::collections::HashMap::with_capacity(bones.len());
    for (e, &b) in bones.iter().enumerate() {
        last.insert(b, e);
    }
    order.iter().filter_map(|b| last.get(b).copied()).collect()
}

fn from_godot(t: &Transform3D) -> Xform {
    let v = |v: Vector3| Vec3::new(v.x, v.y, v.z);
    Xform {
        rows: [v(t.basis.rows[0]), v(t.basis.rows[1]), v(t.basis.rows[2])],
        origin: v(t.origin),
    }
}

fn to_godot(t: &Xform) -> Transform3D {
    let v = |v: Vec3| Vector3::new(v.x, v.y, v.z);
    Transform3D {
        basis: Basis {
            rows: [v(t.rows[0]), v(t.rows[1]), v(t.rows[2])],
        },
        origin: v(t.origin),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Clock, ConeLimit, Hinge, pushed_out, put_back, quantile, reach_ends, trimmed, write_plan,
    };
    use gs_sim_math::{Vec3, Xform};

    #[test]
    fn a_limb_is_slowed_to_its_stop_and_eased_back_from_past_it() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let hinge = Hinge {
            axis: x,
            rest: Xform::IDENTITY,
            start: 0.0,
            least: 0.0,
            most: 1.0,
        };
        let still = Vec3::default();
        let up = Xform::IDENTITY;
        let spun = |angle: f32, rate: f32| {
            let low = Xform::from_axis_angle(x, angle);
            hinge.braked(&up, &low, still, Vec3::new(rate, 0.0, 0.0), 0.1)
        };
        assert!((hinge.angle(&up, &Xform::from_axis_angle(x, 0.75)) - 0.75).abs() < 1e-6);
        // Inside its stops, or hardly turning, it is left alone.
        assert!(spun(0.5, 2.0).is_none());
        assert!(spun(1.5, 0.4).is_none());
        // 0.25 short of the stop in 0.1 s is 2.5 a second, not 10.
        assert!((spun(0.75, 10.0).unwrap().x - 2.5).abs() < 1e-4);
        // 0.5 past it: sent back 0.3 of the way.
        assert!((spun(1.5, 10.0).unwrap().x + 1.5).abs() < 1e-4);
        assert!((spun(-0.5, -10.0).unwrap().x - 1.5).abs() < 1e-4);
    }

    #[test]
    fn a_part_is_slowed_before_it_swings_or_twists_past_its_cone() {
        let (y, z) = (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let cone = ConeLimit {
            axis: y,
            along: y,
            rest: Xform::IDENTITY,
            swing: 1.0,
            twist: 0.5,
        };
        let up = Xform::IDENTITY;
        let spun = |about: Vec3, angle: f32, rate: f64| {
            let low = Xform::from_axis_angle(about, angle);
            cone.braked(&up, &low, Vec3::default(), about.scale(rate), 0.1)
        };
        // Well inside, or on the way back in, it is left alone.
        assert!(spun(z, 0.5, 2.0).is_none());
        assert!(spun(z, 0.5, -20.0).is_none());
        assert!(spun(y, 0.2, 1.0).is_none());
        // 0.2 short of the 0.9 it may use, in 0.1 s, is 2 a second.
        assert!((spun(z, 0.7, 10.0).unwrap().z - 2.0).abs() < 1e-3);
        // Twisted 0.35 of the 0.45 it may use: 1 a second, either way round.
        assert!((spun(y, 0.35, 10.0).unwrap().y - 1.0).abs() < 1e-3);
        assert!((spun(y, -0.35, -10.0).unwrap().y + 1.0).abs() < 1e-3);
        // Past the cone it is sent back 0.3 of the way, never faster than 5 a second.
        assert!((spun(z, 1.4, 10.0).unwrap().z + 1.5).abs() < 1e-3);
        assert!((spun(z, 2.9, 10.0).unwrap().z + 5.0).abs() < 1e-3);
    }

    #[test]
    fn a_limb_reaches_along_its_length_and_a_wide_part_to_its_corners() {
        let centre = Vec3::new(1.0, 0.0, 0.0);
        let limb = reach_ends(Vec3::new(0.2, 0.6, 0.2), centre, false);
        assert_eq!(limb, [Vec3::new(1.0, 0.3, 0.0), Vec3::new(1.0, -0.3, 0.0)]);
        let wide = reach_ends(Vec3::new(0.2, 0.4, 0.6), centre, true);
        assert_eq!(wide.len(), 8);
        // x turns over first, then y, then z: the script's order.
        assert_eq!(wide[0], centre + Vec3::new(-0.1, -0.2, -0.3));
        assert_eq!(wide[1], centre + Vec3::new(0.1, -0.2, -0.3));
        assert_eq!(wide[6], centre + Vec3::new(-0.1, 0.2, 0.3));
        // Equal sides: the script's max_axis_index takes the first.
        assert_eq!(
            reach_ends(Vec3::new(0.2, 0.2, 0.2), centre, false),
            [Vec3::new(1.1, 0.0, 0.0), Vec3::new(0.9, 0.0, 0.0)]
        );
    }

    #[test]
    fn an_end_through_a_wall_comes_out_on_the_middles_side() {
        let (hit, tip) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.2, 0.0, 0.0));
        let normal = Vec3::new(1.0, 0.0, 0.0);
        let (out, turned) = pushed_out(hit, normal, Vec3::default(), tip);
        assert_eq!(turned, -normal);
        assert!((out.x + 0.21).abs() < 1e-6);
    }

    #[test]
    fn a_part_goes_back_to_the_side_it_came_from() {
        // It was at x = 1 and is at x = -1; the wall at x = 0 reports either normal.
        let way = Vec3::new(2.0, 0.0, 0.0);
        for n in [1.0, -1.0] {
            let (back, turned) = put_back(Vec3::new(0.0, 0.5, 0.0), Vec3::new(n, 0.0, 0.0), way);
            assert_eq!((back.x, back.y, turned.x), (0.08, 0.5, 1.0));
        }
    }

    #[test]
    fn the_rest_clock_asks_for_the_script_only_when_there_is_something_to_do() {
        let mut c = Clock::new(&[0.5, 1.0, 6.0, 2.0, 0.25, 3.0], 0.0).unwrap();
        assert!(!c.rest(0.2, 0.1, 0.2, 0.2, true));
        assert!(!c.rest(0.2, 0.9, 0.4, 0.4, true));
        assert_eq!(c.still_for, 0.0);
        assert!(!c.rest(0.2, 0.1, 0.6, 0.6, true));
        // A plank stalls after a quarter second; a jointed body needs its whole settle time.
        assert!(c.rest(0.2, 0.1, 0.8, 0.8, true));
        assert!(!c.rest(0.2, 0.1, 1.0, 1.0, false));
        assert!(c.rest(0.4, 0.1, 1.4, 1.4, false));
        c.still_for = 0.0;
        // Never still: the plank's give-up age, then the longest simulation.
        assert!(c.rest(0.1, 9.0, 3.0, 3.0, true));
        assert!(!c.rest(0.1, 9.0, 3.1, 3.1, false));
        assert!(c.rest(0.1, 9.0, 6.0, 6.0, false));
        assert!(Clock::new(&[1.0], 0.0).is_none());
    }

    #[test]
    fn a_box_is_trimmed_at_the_scripts_ranks() {
        // 0..=100 shuffled: the script takes int(q * 100) of the sorted values.
        let points: Vec<Vec3> = (0..=100)
            .map(|i| ((i * 37) % 101) as f32)
            .map(|v| Vec3::new(v, v, -v))
            .collect();
        let (lo, hi) = trimmed(&points, false).unwrap();
        assert_eq!((lo.x, lo.y, lo.z), (5.0, 3.0, -95.0));
        assert_eq!((hi.x, hi.y, hi.z), (95.0, 97.0, -5.0));
        let (lo, hi) = trimmed(&points, true).unwrap();
        assert_eq!((lo.x, hi.x), (0.0, 100.0));
        assert!(trimmed(&[], true).is_none());
        assert_eq!(quantile(&mut [2.0], 0.95), 2.0);
    }

    #[test]
    fn writes_follow_the_order_and_the_last_carrier_wins() {
        // Entries: bone 3 (part 0), bone 1 (part 0), bone 3 again (part 1), bone 5 (part 1).
        // Order 0..6 writes bone 1 from entry 1, bone 3 from entry 2 (the later part), bone 5 from 3.
        assert_eq!(
            write_plan(&[3, 1, 3, 5], &[0, 1, 2, 3, 4, 5]),
            vec![1, 2, 3]
        );
        // A bone outside the order is never written.
        assert_eq!(write_plan(&[3, 1], &[1]), vec![1]);
        assert!(write_plan(&[], &[0, 1]).is_empty());
    }
}
