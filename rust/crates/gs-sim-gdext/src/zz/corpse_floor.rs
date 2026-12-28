//! Keeps a body playing a death clip on the floor.
//!
//! The clips were made on one body: a longer neck, a fatter trunk or a bigger head ends up to 80 cm under the ground
//! with them. Each clip frame the model is lifted until the trunk is on the floor, and neck, head, arms and legs are
//! swung clear.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use godot::classes::mesh::ArrayType;
use godot::classes::{BoneAttachment3D, MeshInstance3D, Skeleton3D, Skin};
use godot::obj::{EngineEnum, InstanceId};
use godot::prelude::*;

use super::bones::{Bones, relative, turn_of};

/// How far under the floor skin may rest, metres.
const SINK: f32 = 0.04;
/// An item hung off a bone taller than this (the shield) is not part of the body to keep out of the floor.
const ITEM_HEIGHT: f32 = 0.7;
/// The most the body is lifted again for a head that no turn of its neck can get clear.
const HEAD_LIFT: f32 = 0.12;
/// What is swung clear, in this order: each takes everything below its bone with it.
const SWUNG: [&str; 10] = [
    "Neck",
    "Head",
    "UpperArm.L",
    "LowerArm.L",
    "UpperArm.R",
    "LowerArm.R",
    "UpperLeg.L",
    "LowerLeg.L",
    "UpperLeg.R",
    "LowerLeg.R",
];

/// The outermost vertices of the skin each bone carries, in the bone's space.
type Points = HashMap<i32, Vec<Vector3>>;

thread_local! {
    /// By mesh: the crowd shares a few dozen.
    static SKINS: RefCell<HashMap<InstanceId, Rc<Points>>> = RefCell::new(HashMap::new());
}

/// A foot that hangs off no leg (the rig solves them apart).
struct Foot {
    bone: i32,
    lower: i32,
    /// The ankle in the lower leg's space.
    ankle: Vector3,
}

struct Pivot {
    bone: i32,
    /// The bone and everything below it.
    under: Vec<i32>,
}

/// What was last worked out, put back as is once the body has stopped moving.
struct Rested {
    turns: Vec<Quaternion>,
    feet: Vec<Vector3>,
    model: Vector3,
}

pub(super) struct CorpseFloor {
    view: Gd<Node3D>,
    model: Gd<Node3D>,
    skeleton: Gd<Skeleton3D>,
    base: Vector3,
    points: Points,
    trunk: Vec<i32>,
    pivots: Vec<Pivot>,
    head: Vec<i32>,
    feet: Vec<Foot>,
    bones: Bones,
    to_view: Transform3D,
    rested: Option<Rested>,
}

impl CorpseFloor {
    /// Measures the body [param view] draws; `None` when [param skeleton] is not under it.
    pub fn new(view: &Gd<Node3D>, skeleton: &Gd<Skeleton3D>) -> Option<Self> {
        let mut model = skeleton.clone().upcast::<Node3D>();
        loop {
            let up = model.get_parent()?;
            if up.instance_id() == view.instance_id() {
                break;
            }
            model = up.try_cast::<Node3D>().ok()?;
        }

        let mut trunk = Vec::new();
        let neck = skeleton.find_bone("Neck");
        let mut walk = if neck >= 0 {
            skeleton.get_bone_parent(neck)
        } else {
            skeleton.find_bone("Torso")
        };
        while walk >= 0 {
            trunk.push(walk);
            walk = skeleton.get_bone_parent(walk);
        }
        let hips = skeleton.find_bone("Hips");
        if hips >= 0 && !trunk.contains(&hips) {
            trunk.push(hips);
        }

        let mut feet = Vec::new();
        for side in [".L", ".R"] {
            let lower = skeleton.find_bone(&format!("LowerLeg{side}"));
            let bone = skeleton.find_bone(&format!("Foot{side}"));
            if lower >= 0 && bone >= 0 && skeleton.get_bone_parent(bone) != lower {
                let ankle = skeleton.get_bone_global_rest(lower).affine_inverse()
                    * skeleton.get_bone_global_rest(bone).origin;
                feet.push(Foot { bone, lower, ankle });
            }
        }

        let mut pivots = Vec::new();
        let mut head = Vec::new();
        for name in SWUNG {
            let bone = skeleton.find_bone(name);
            if bone < 0 {
                continue;
            }
            let mut under = vec![bone];
            let mut i = 0;
            while i < under.len() {
                under.extend_from_slice(skeleton.get_bone_children(under[i]).as_slice());
                i += 1;
            }
            if name == "Head" {
                head.clone_from(&under);
            }
            pivots.push(Pivot { bone, under });
        }

        let mut out = Self {
            view: view.clone(),
            base: model.get_position(),
            model,
            skeleton: skeleton.clone(),
            points: Points::new(),
            trunk,
            pivots,
            head,
            feet,
            bones: Bones::default(),
            to_view: Transform3D::IDENTITY,
            rested: None,
        };
        out.gather();
        Some(out)
    }

    /// Puts the body on a floor [param floor_y] high in the view's space. Call after the clip and the look's shapes
    /// have posed the bones. A body [param resting] has stopped moving.
    pub fn settle(&mut self, floor_y: f32, resting: bool) {
        if !self.model.is_instance_valid() || !self.skeleton.is_instance_valid() {
            return;
        }
        if resting && let Some(rested) = &self.rested {
            for (pivot, turn) in self.pivots.iter().zip(&rested.turns) {
                self.skeleton.set_bone_pose_rotation(pivot.bone, *turn);
            }
            for (foot, at) in self.feet.iter().zip(&rested.feet) {
                self.skeleton.set_bone_pose_position(foot.bone, *at);
            }
            self.model.set_position(rested.model);
            return;
        }

        self.bones.read(&self.skeleton);
        let floor_at = floor_y - SINK;
        let mut stands = self.base;
        self.model.set_position(stands);
        self.to_view = relative(&self.skeleton.clone().upcast(), &self.view);

        let low = self.lowest(&self.trunk).y;
        if low < floor_at {
            stands.y += floor_at - low;
            self.to_view.origin.y += floor_at - low;
        }

        let ankles: Vec<Vector3> = self
            .feet
            .iter()
            .map(|foot| self.bones.global(foot.lower) * foot.ankle)
            .collect();
        for i in 0..self.pivots.len() {
            self.swing(i, floor_at);
        }
        for (i, was) in ankles.into_iter().enumerate() {
            self.follow(i, was, floor_at);
        }

        let head = self.lowest(&self.head).y;
        if head < floor_at {
            stands.y += (floor_at - head).min(HEAD_LIFT);
        }

        for pivot in &self.pivots {
            self.skeleton
                .set_bone_pose_rotation(pivot.bone, self.bones.get(pivot.bone).turn);
        }
        for foot in &self.feet {
            self.skeleton
                .set_bone_pose_position(foot.bone, self.bones.get(foot.bone).at);
        }
        self.model.set_position(stands);
        self.rested = resting.then(|| Rested {
            turns: self
                .pivots
                .iter()
                .map(|p| self.bones.get(p.bone).turn)
                .collect(),
            feet: self
                .feet
                .iter()
                .map(|f| self.bones.get(f.bone).at)
                .collect(),
            model: stands,
        });
    }

    /// The lowest skin [param bones] carry, in the view's space; y is infinite when they carry none.
    fn lowest(&self, bones: &[i32]) -> Vector3 {
        let mut out = Vector3::new(0.0, f32::INFINITY, 0.0);
        for bone in bones {
            let Some(points) = self.points.get(bone) else {
                continue;
            };
            let at = self.to_view * self.bones.global(*bone);
            for point in points {
                let here = at * *point;
                if here.y < out.y {
                    out = here;
                }
            }
        }
        out
    }

    fn swing(&mut self, i: usize, floor_at: f32) {
        let bone = self.pivots[i].bone;
        let to_skeleton = self.to_view.affine_inverse();

        // A few goes: the lowest point changes as the limb turns.
        for _ in 0..3 {
            let sunk = self.lowest(&self.pivots[i].under);
            if sunk.y >= floor_at - 0.005 {
                return;
            }
            let at_pivot = self.to_view * self.bones.global(bone).origin;
            let reach = at_pivot.distance_to(sunk);
            if reach < 0.01 {
                return;
            }
            let drop = (at_pivot.y - floor_at).clamp(-reach, reach);
            let mut flat = Vector3::new(sunk.x - at_pivot.x, 0.0, sunk.z - at_pivot.z);
            if flat.length_squared() < 0.0001 {
                flat = Vector3::FORWARD;
            }
            let out = (reach * reach - drop * drop).max(0.0).sqrt();
            let target = at_pivot + flat.normalized() * out + Vector3::DOWN * drop;
            let pivot = to_skeleton * at_pivot;
            let from = to_skeleton * sunk - pivot;
            let to = to_skeleton * target - pivot;
            if from.length_squared() < 1e-12 || to.length_squared() < 1e-12 {
                return;
            }
            let turn = Quaternion::from_rotation_arc(from.normalized(), to.normalized());
            let above = turn_of(&self.bones.global(self.bones.get(bone).parent).basis);
            let posed = &mut self.bones.get_mut(bone).turn;
            *posed = (above.inverse() * turn * above * *posed).normalized();
        }
    }

    /// Takes a loose foot along with its ankle (which was at [param was]), and up to the floor if it is still under it.
    fn follow(&mut self, i: usize, was: Vector3, floor_at: f32) {
        let Foot { bone, lower, ankle } = self.feet[i];
        let moved = self.bones.global(lower) * ankle - was;
        let into = self
            .bones
            .global(self.bones.get(bone).parent)
            .basis
            .inverse();
        self.bones.get_mut(bone).at += into * moved;
        let low = self.lowest(&[bone]).y;
        if low < floor_at {
            let up = self.to_view.basis.inverse() * Vector3::new(0.0, floor_at - low, 0.0);
            self.bones.get_mut(bone).at += into * up;
        }
    }

    fn gather(&mut self) {
        let found = self
            .model
            .find_children_ex("*")
            .type_("MeshInstance3D")
            .recursive(true)
            .owned(false)
            .done();
        for node in found.iter_shared() {
            let Ok(shape) = node.try_cast::<MeshInstance3D>() else {
                continue;
            };
            let Some(mesh) = shape.get_mesh() else {
                continue;
            };
            if let Some(skin) = shape.get_skin() {
                let mine = shape
                    .get_node_or_null(&shape.get_skeleton_path())
                    .is_some_and(|n| n.instance_id() == self.skeleton.instance_id());
                if mine {
                    let points = self.skinned(&mesh, &skin);
                    for (bone, points) in points.iter() {
                        self.points.entry(*bone).or_default().extend(points);
                    }
                }
                continue;
            }
            let Some(mount) = shape
                .get_parent()
                .and_then(|n| n.try_cast::<BoneAttachment3D>().ok())
            else {
                continue;
            };
            let tall = mesh.get_aabb().size.y
                * shape.get_scale().y
                * relative(&mount.clone().upcast(), &self.view)
                    .basis
                    .get_scale()
                    .y;
            let bone = self.skeleton.find_bone(&mount.get_bone_name().to_string());
            if tall > ITEM_HEIGHT || bone < 0 {
                continue;
            }
            let hung = shape.get_transform();
            let points: Vec<Vector3> = mesh
                .get_faces()
                .as_slice()
                .iter()
                .map(|p| hung * *p)
                .collect();
            self.points
                .entry(bone)
                .or_default()
                .extend(outermost(&points));
        }
    }

    /// The outermost skin vertices each bone has the most say over, in its own space.
    fn skinned(&self, mesh: &Gd<godot::classes::Mesh>, skin: &Gd<Skin>) -> Rc<Points> {
        let id = mesh.instance_id();
        if let Some(kept) = SKINS.with_borrow(|all| all.get(&id).cloned()) {
            return kept;
        }
        // A bind's bone and rest, looked up once.
        let binds: Vec<(i32, Transform3D)> = (0..skin.get_bind_count())
            .map(|bind| {
                let mut bone = skin.get_bind_bone(bind);
                if bone < 0 {
                    bone = self
                        .skeleton
                        .find_bone(&skin.get_bind_name(bind).to_string());
                }
                (bone, skin.get_bind_pose(bind))
            })
            .collect();
        let mut carried = Points::new();
        for surface in 0..mesh.get_surface_count() {
            let arrays = mesh.surface_get_arrays(surface);
            let part = |at: ArrayType| arrays.get(at.ord() as usize).unwrap_or_default();
            let (Ok(at), Ok(joints), Ok(weights)) = (
                part(ArrayType::VERTEX).try_to::<PackedVector3Array>(),
                part(ArrayType::BONES).try_to::<PackedInt32Array>(),
                part(ArrayType::WEIGHTS).try_to::<PackedFloat32Array>(),
            ) else {
                continue;
            };
            let per = joints.len() / at.len().max(1);
            if per == 0 {
                continue;
            }
            for ((point, joints), weights) in at
                .as_slice()
                .iter()
                .zip(joints.as_slice().chunks_exact(per))
                .zip(weights.as_slice().chunks_exact(per))
            {
                let mut top = 0;
                for slot in 1..per {
                    if weights[slot] > weights[top] {
                        top = slot;
                    }
                }
                if let Some((bone, rest)) = binds.get(joints[top] as usize)
                    && *bone >= 0
                {
                    carried.entry(*bone).or_default().push(*rest * *point);
                }
            }
        }
        for points in carried.values_mut() {
            *points = outermost(points);
        }
        let made = Rc::new(carried);
        SKINS.with_borrow_mut(|all| all.insert(id, made.clone()));
        made
    }
}

/// The furthest of [param points] in each of 98 directions: enough to find the lowest however the bone is turned.
fn outermost(points: &[Vector3]) -> Vec<Vector3> {
    let mut out: Vec<Vector3> = Vec::new();
    let Some(first) = points.first() else {
        return out;
    };
    for x in -2_i32..=2 {
        for y in -2_i32..=2 {
            for z in -2_i32..=2 {
                // The ways through the outside of a 5x5x5 cube.
                if x.abs().max(y.abs()).max(z.abs()) < 2 {
                    continue;
                }
                let way = Vector3::new(x as f32, y as f32, z as f32);
                let mut best = *first;
                let mut most = way.dot(best);
                for point in points {
                    let far = way.dot(*point);
                    if far > most {
                        best = *point;
                        most = far;
                    }
                }
                if !out.contains(&best) {
                    out.push(best);
                }
            }
        }
    }
    out
}
