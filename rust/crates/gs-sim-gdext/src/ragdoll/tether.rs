//! The twins of `GSPlayerRagdoll`'s per-step passes over its own parts (gs-player-char):
//! the joint pass (`links`, `keep_joined`), the clip drive (`drives`, `drive`),
//! the spin cap (`cap_spins`) and the push of `_keep_tipping` (`tip_plank`).
//!
//! Each reads and writes the engine in the script's order, in the engine's `f32` with the script's
//! `f64` scalars rounded where the script's are, so every body is left as the script leaves it.

use godot::classes::{PhysicsRayQueryParameters3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform, clampf, quat_mul, quat_slerp, rotation_quaternion};

use super::{GSSimRagdollPose, crossing, from_godot, vec3, vector3};

/// The furthest a joint may open before the part is brought back (the script's `JOINT_GIVE`).
const JOINT_GIVE: f64 = 0.04;
/// How far ahead of a pulled part a wall is looked for (the script's `PART_HALF`).
const PART_HALF: f64 = 0.08;
/// Seconds between two poses of a driven joint (the script's `DRIVE_STEP`).
const DRIVE_STEP: f64 = 1.0 / 15.0;
/// Seconds a driven joint would take to close its gap (the script's `DRIVE_REACH`).
const DRIVE_REACH: f64 = 0.07;
/// The fastest a driven joint turns, radians a second (the script's `DRIVE_SPIN_MAX`).
const DRIVE_SPIN_MAX: f64 = 9.0;
/// The least a tipping plank turns, radians a second (the script's `PLANK_MIN_SPIN`).
const PLANK_MIN_SPIN: f64 = 1.6;

/// A joint as `keep_joined` sees it: the script's `Link`.
pub(super) struct Link {
    parent: Gd<RigidBody3D>,
    child: Gd<RigidBody3D>,
    in_parent: Vec3,
    in_child: Vec3,
}

/// A joint turned toward its death clip: the script's `Driven`.
pub(super) struct Driven {
    parent: Gd<RigidBody3D>,
    child: Gd<RigidBody3D>,
    poses: Vec<[f32; 4]>,
    hinge: Vec3,
    /// The joint and the child's middle, both in the child's frame.
    pivot: Vec3,
    centre: Vec3,
    share: f64,
}

fn at(body: &Gd<RigidBody3D>) -> Xform {
    from_godot(&body.get_global_transform())
}

/// `Vector3.limit_length`.
fn limit_length(v: Vec3, most: f64) -> Vec3 {
    let length = v.length();
    let most = most as f32;
    if length > 0.0 && most < length {
        v.div_scalar(f64::from(length)).scale(f64::from(most))
    } else {
        v
    }
}

/// The turn a free joint wants, as a spin: `off.get_axis() * off.get_angle() / DRIVE_REACH`.
fn wanted_spin(off: [f32; 4]) -> Vec3 {
    let [x, y, z, w] = off;
    if f64::from(w) >= 0.99999 {
        return Vec3::default();
    }
    let r = 1.0 / (1.0 - w * w).sqrt();
    let axis = if w.abs() > 1.0 - 0.00001 {
        Vec3::new(x, y, z)
    } else {
        Vec3::new(x * r, y * r, z * r)
    };
    let angle = if w < -1.0 {
        2.0 * std::f32::consts::PI
    } else if w > 1.0 {
        0.0
    } else {
        2.0 * w.acos()
    };
    limit_length(
        axis.scale(f64::from(angle)).div_scalar(DRIVE_REACH),
        DRIVE_SPIN_MAX,
    )
}

fn bodies(list: &Array<Gd<RigidBody3D>>) -> Vec<Gd<RigidBody3D>> {
    list.iter_shared().collect()
}

#[godot_api(secondary)]
impl GSSimRagdollPose {
    /// Hands over the joints for [method keep_joined], the trunk's own first: each parent and
    /// child and where the joint sits in each. False (and none kept) when the sizes differ.
    #[func]
    pub(super) fn links(
        &mut self,
        parents: Array<Gd<RigidBody3D>>,
        children: Array<Gd<RigidBody3D>>,
        in_parent: PackedVector3Array,
        in_child: PackedVector3Array,
    ) -> bool {
        crate::calls::hit("GSSimRagdollPose.links");
        self.links.clear();
        let n = parents.len();
        if [children.len(), in_parent.len(), in_child.len()] != [n; 3] {
            return false;
        }
        let pairs = bodies(&parents).into_iter().zip(bodies(&children));
        self.links = pairs
            .enumerate()
            .map(|(i, (parent, child))| Link {
                parent,
                child,
                in_parent: vec3(in_parent[i]),
                in_child: vec3(in_child[i]),
            })
            .collect();
        true
    }

    /// the joint pass: brings parts back to the ones they hang from, trunk outwards. True if any moved.
    #[func]
    pub(super) fn keep_joined(&mut self, hold_walls: bool, mask: u32) -> bool {
        crate::calls::hit("GSSimRagdollPose.keep_joined");
        let mut moved = false;
        for i in 0..self.links.len() {
            let link = &self.links[i];
            if !link.parent.is_instance_valid() || !link.child.is_instance_valid() {
                continue;
            }
            let (parent, mut child) = (link.parent.clone(), link.child.clone());
            let arm = at(&child).basis_xform(link.in_child);
            let socket = at(&parent).basis_xform(link.in_parent);
            let place = vec3(child.get_global_position());
            let apart = place + arm - vec3(parent.get_global_position()) - socket;
            let gap = f64::from(apart.length());
            if gap <= JOINT_GIVE || !gap.is_finite() {
                continue;
            }
            let out = apart.div_scalar(gap);
            let pull = out.scale(gap - JOINT_GIVE);
            if hold_walls && self.pulled_into_wall(&child, place, pull, mask) {
                self.bring_rest(i, pull);
                moved = true;
                continue;
            }
            child.set_global_position(vector3(place - pull));
            let speed = vec3(child.get_linear_velocity());
            let leaving = (speed + vec3(child.get_angular_velocity()).cross(arm)
                - vec3(parent.get_linear_velocity())
                - vec3(parent.get_angular_velocity()).cross(socket))
            .dot(out);
            if leaving > 0.0 {
                child.set_linear_velocity(vector3(speed - out.scale(f64::from(leaving))));
            }
            moved = true;
        }
        moved
    }

    /// Hands over the joints for [method drive], one entry of each array a joint; [param poses] is
    /// every joint's quaternions end to end, [param counts] how many each has. False when they differ.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn drives(
        &mut self,
        parents: Array<Gd<RigidBody3D>>,
        children: Array<Gd<RigidBody3D>>,
        hinges: PackedVector3Array,
        pivots: PackedVector3Array,
        centres: PackedVector3Array,
        shares: PackedFloat64Array,
        counts: PackedInt32Array,
        poses: PackedFloat32Array,
    ) -> bool {
        crate::calls::hit("GSSimRagdollPose.drives");
        self.driven.clear();
        let n = parents.len();
        let sizes = [
            children.len(),
            hinges.len(),
            pivots.len(),
            centres.len(),
            shares.len(),
            counts.len(),
        ];
        let total: i64 = counts.as_slice().iter().map(|&c| i64::from(c)).sum();
        if sizes != [n; 6]
            || counts.as_slice().iter().any(|&c| c < 1)
            || total * 4 != poses.len() as i64
        {
            return false;
        }
        let mut read = poses.as_slice().as_chunks::<4>().0.iter();
        let pairs = bodies(&parents).into_iter().zip(bodies(&children));
        for (i, (parent, child)) in pairs.enumerate() {
            let poses = read.by_ref().take(counts[i] as usize).copied().collect();
            self.driven.push(Driven {
                parent,
                child,
                poses,
                hinge: vec3(hinges[i]),
                pivot: vec3(pivots[i]),
                centre: vec3(centres[i]),
                share: shares[i],
            });
        }
        true
    }

    /// the clip drive's joints: each turns toward its clip's pose at [param age], closing
    /// [param grip] of the way, and the parent gives back what the child gains.
    #[func]
    pub(super) fn drive(&mut self, age: f64, grip: f64) {
        crate::calls::hit("GSSimRagdollPose.drive");
        let time = age / DRIVE_STEP;
        let index = time as i64;
        let weight = (time - index as f64) as f32;
        for joint in &mut self.driven {
            if !joint.parent.is_instance_valid() || !joint.child.is_instance_valid() {
                continue;
            }
            let last = joint.poses.len() as i64 - 1;
            let pose = |i: i64| joint.poses[i.clamp(0, last) as usize];
            let aim = quat_slerp(pose(index), pose(index + 1), weight);
            let (parent_at, child_at) = (at(&joint.parent), at(&joint.child));
            let [x, y, z, w] = rotation_quaternion(&child_at.rows);
            let frame = rotation_quaternion(&parent_at.rows);
            let mut off = quat_mul(quat_mul(frame, aim), [-x, -y, -z, w]);
            if off[3] < 0.0 {
                off = off.map(|c| -c);
            }
            let spin = vec3(joint.child.get_angular_velocity())
                - vec3(joint.parent.get_angular_velocity());
            let change = if joint.hinge != Vec3::default() {
                let axis = parent_at.basis_xform(joint.hinge);
                let turn = f64::from(Vec3::new(off[0], off[1], off[2]).dot(axis));
                let bend = 2.0 * turn.atan2(f64::from(off[3]));
                let rate = clampf(bend / DRIVE_REACH, -DRIVE_SPIN_MAX, DRIVE_SPIN_MAX)
                    - f64::from(spin.dot(axis));
                axis.scale(rate).scale(grip)
            } else {
                (wanted_spin(off) - spin).scale(grip)
            };
            let gained = change.scale(joint.share);
            let turning = vec3(joint.child.get_angular_velocity());
            joint.child.set_angular_velocity(vector3(turning + gained));
            let turning = vec3(joint.parent.get_angular_velocity());
            joint
                .parent
                .set_angular_velocity(vector3(turning - (change - gained)));
            let arm = at(&joint.child).basis_xform(joint.centre - joint.pivot);
            let push = gained.cross(arm);
            let speed = vec3(joint.child.get_linear_velocity());
            joint.child.set_linear_velocity(vector3(speed + push));
            let speed = vec3(joint.parent.get_linear_velocity());
            let back = push
                .scale(f64::from(joint.child.get_mass()))
                .div_scalar(f64::from(joint.parent.get_mass()));
            joint.parent.set_linear_velocity(vector3(speed - back));
        }
    }

    /// the spin cap: every planned part but the first turns no faster than [param ceiling].
    #[func]
    pub(super) fn cap_spins(&mut self, ceiling: f64) {
        crate::calls::hit("GSSimRagdollPose.cap_spins");
        for part in self.bodies.iter().skip(1) {
            if !part.is_instance_valid() {
                continue;
            }
            let Ok(mut body) = part.clone().try_cast::<RigidBody3D>() else {
                continue;
            };
            let spin = vec3(body.get_angular_velocity());
            if f64::from(spin.length_squared()) > ceiling * ceiling {
                body.set_angular_velocity(vector3(limit_length(spin, ceiling)));
            }
        }
    }

    /// `_keep_tipping`'s push of the one-piece plank of [param size] with its middle at [param
    /// middle]: tops up its spin about [param axis] through [param pivot]. False once it is past
    /// the angle it falls by itself from, and the push is over.
    #[func]
    fn tip_plank(&mut self, size: Vector3, middle: Vector3, axis: Vector3, pivot: Vector3) -> bool {
        crate::calls::hit("GSSimRagdollPose.tip_plank");
        self.tip(size, middle, axis, pivot)
    }
}

impl GSSimRagdollPose {
    /// [method tip_plank], for the native step.
    pub(super) fn tip(
        &mut self,
        size: Vector3,
        middle: Vector3,
        axis: Vector3,
        pivot: Vector3,
    ) -> bool {
        let Some(first) = self.bodies.first().filter(|b| b.is_instance_valid()) else {
            return false;
        };
        let Ok(mut body) = first.clone().try_cast::<RigidBody3D>() else {
            return false;
        };
        let held = at(&body);
        let up = f64::from(held.rows[1].y);
        let tilt = clampf(up, -1.0, 1.0).acos();
        let tipping = f64::from(size.z).atan2(f64::from(size.y));
        if tilt > tipping + 0.2 {
            return false;
        }
        let axis = vec3(axis);
        if f64::from(vec3(body.get_angular_velocity()).dot(axis)) < PLANK_MIN_SPIN {
            let omega = axis.scale(PLANK_MIN_SPIN);
            body.set_angular_velocity(vector3(omega));
            let arm = held.xform(vec3(middle)) - vec3(pivot);
            body.set_linear_velocity(vector3(omega.cross(arm)));
        }
        true
    }
}

impl GSSimRagdollPose {
    /// `_bring_rest`: moves all of the body but what hangs from joint [param torn] by [param by].
    fn bring_rest(&self, torn: usize, by: Vec3) {
        let bring = |body: &Gd<RigidBody3D>| {
            if body.is_instance_valid() {
                let mut body = body.clone();
                let place = vec3(body.get_global_position());
                body.set_global_position(vector3(place + by));
            }
        };
        bring(&self.links[0].parent);
        let mut hanging = vec![self.links[torn].child.instance_id()];
        for (i, link) in self.links.iter().enumerate() {
            if hanging.contains(&link.parent.instance_id()) {
                hanging.push(link.child.instance_id());
            } else if i != torn {
                bring(&link.child);
            }
        }
    }

    /// `_pulled_into_wall`: whether bringing [param part] back by [param pull] puts it in a wall the
    /// trunk (the first joint's parent) is in front of too.
    fn pulled_into_wall(&self, part: &Gd<RigidBody3D>, place: Vec3, pull: Vec3, mask: u32) -> bool {
        let Some(mut space) = part.get_world_3d().and_then(|w| w.get_direct_space_state()) else {
            return false;
        };
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collision_mask(mask);
        let ahead = place - pull - pull.normalized().scale(PART_HALF);
        if crossing(&mut space, &mut ray, vector3(place), vector3(ahead)).is_none() {
            return false;
        }
        let trunk = self.links[0].parent.get_global_position();
        crossing(&mut space, &mut ray, trunk, vector3(place)).is_none()
    }
}
