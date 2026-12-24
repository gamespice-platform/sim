//! `GSSimCreaturePose` and `GSSimBugPose`: one drawn creature's procedural pose, worked out and set.
//!
//! The twins of zz-historical-monsters' `zhm_pose.gd` with the bone loop of `zhm_view.gd`, and of
//! npc-bugged-up's `bug_view.gd` `apply`. The kernel is `gs_sim_creature`. The script binds a body
//! once and says each frame what it does; its clocks and what plays stay the script's. Drawing only.

use godot::classes::{Node3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_creature::beast::{Act, BONES, Kind, Pose, Rest, pose};
use gs_sim_creature::bug;
use gs_sim_math::Vec3;

use crate::figure::xf;

fn vector(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCreaturePose {
    skeleton: Option<Gd<Skeleton3D>>,
    kind: Option<Kind>,
    rests: Vec<Rest>,
    last: Pose,
}

#[godot_api]
impl GSSimCreaturePose {
    #[constant]
    const API: i64 = 1;

    /// A body as measured, one entry per bone of [param skeleton]: its name, its local rest, its
    /// rest in the model's axes and that basis inverted. [param archetype] is 0 for the T-Rex's
    /// pose, 1 for the cat's, 2 for the bear's. False (and nothing is posed) for anything else.
    #[func]
    fn bind(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        archetype: i64,
        names: PackedStringArray,
        locals: Array<Transform3D>,
        globals: Array<Basis>,
        inverses: Array<Basis>,
    ) -> bool {
        crate::calls::hit("GSSimCreaturePose.bind");
        self.kind = Kind::from_index(archetype);
        let bones = names.len();
        if locals.len() != bones || globals.len() != bones || inverses.len() != bones {
            self.kind = None;
        }
        let rows = |basis: Basis| xf(&Transform3D::new(basis, Vector3::ZERO)).rows;
        self.rests = names
            .as_slice()
            .iter()
            .zip(locals.iter_shared())
            .zip(globals.iter_shared().zip(inverses.iter_shared()))
            .map(|((name, local), (global, inverse))| {
                let name = name.to_string();
                Rest {
                    slot: BONES.iter().position(|bone| *bone == name),
                    local: xf(&local).rows,
                    global: rows(global),
                    inverse: rows(inverse),
                }
            })
            .collect();
        self.skeleton = skeleton;
        self.kind.is_some() && self.skeleton.is_some()
    }

    /// Works the pose out and turns every bone. False when there is no body to turn.
    #[func]
    fn apply(&mut self, anim: i64, t: f64, phase: f64, speed: f64, variant: i64) -> bool {
        crate::calls::hit("GSSimCreaturePose.apply");
        let (Some(kind), Some(skeleton)) = (self.kind, self.skeleton.as_mut()) else {
            return false;
        };
        if !skeleton.is_instance_valid() {
            return false;
        }
        self.last = pose(
            kind,
            &Act {
                anim,
                t,
                phase,
                speed,
                variant,
            },
        );
        for (bone, rest) in (0_i32..).zip(&self.rests) {
            let [x, y, z, w] = rest.rotation(&self.last);
            skeleton.set_bone_pose_rotation(bone, Quaternion::new(x, y, z, w));
        }
        true
    }

    /// The whole body's tip of the last pose, degrees.
    #[func]
    fn root(&self) -> Vector3 {
        crate::calls::hit("GSSimCreaturePose.root");
        vector(self.last.root)
    }

    /// How far the last pose lifts the body, as a fraction of its height.
    #[func]
    fn lift(&self) -> f64 {
        crate::calls::hit("GSSimCreaturePose.lift");
        self.last.lift
    }

    /// How far the last pose throws the body forward, as a fraction of its length.
    #[func]
    fn lunge(&self) -> f64 {
        crate::calls::hit("GSSimCreaturePose.lunge");
        self.last.lunge
    }
}

struct Pivot {
    node: Gd<Node3D>,
    slot: usize,
    rest: gs_sim_math::Xform,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBugPose {
    pivots: Vec<Pivot>,
    fall: f64,
}

#[godot_api]
impl GSSimBugPose {
    #[constant]
    const API: i64 = 1;

    /// Another pivot, at its rest now: per side (left first) three legs, three shins, the feeler,
    /// the mandible and the wing, then the abdomen, the stinger, the head and the body.
    #[func]
    fn add_pivot(&mut self, slot: i64, node: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimBugPose.add_pivot");
        let (Some(node), Ok(slot)) = (node, usize::try_from(slot)) else {
            return;
        };
        if slot < bug::PIVOTS {
            let rest = xf(&node.get_transform());
            self.pivots.push(Pivot { node, slot, rest });
        }
    }

    /// Works the pose out and moves every pivot; returns how far over a dead bug has gone, 0 to 1.
    #[func]
    fn apply(&mut self, anim: i64, t: f64, phase: f64, clock: f64) -> f64 {
        crate::calls::hit("GSSimBugPose.apply");
        let act = bug::Act {
            anim,
            t,
            phase,
            clock,
        };
        let pose = bug::pose(&act, &mut self.fall);
        for pivot in &mut self.pivots {
            if !pivot.node.is_instance_valid() {
                continue;
            }
            let rows = bug::turned(&pivot.rest.rows, pose.turns[pivot.slot]);
            let mut origin = pivot.rest.origin;
            if pivot.slot == bug::BODY {
                origin = origin + pose.body;
            }
            let basis = Basis::from_rows(vector(rows[0]), vector(rows[1]), vector(rows[2]));
            pivot
                .node
                .set_transform(Transform3D::new(basis, vector(origin)));
        }
        self.fall
    }
}
