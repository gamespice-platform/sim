//! `GSSimAirPose`: the legs of a body off the floor (`gs_sim_figure::air_pose`), for each key of an air clip
//! as GameSpice Player Char's `GSHumanoidPoseMath._air_pose` makes it. Clips are made on a worker, so an
//! object is made there and kept to it. Drawing only.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_figure::air_pose::{Leg, air_pose};
use gs_sim_math::{Vec3, Xform};

use crate::figure::xf;

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimAirPose {}

fn gd(t: &Xform) -> Transform3D {
    let v = |v: Vec3| Vector3::new(v.x, v.y, v.z);
    let [a, b, c] = t.rows;
    Transform3D::new(Basis::from_rows(v(a), v(b), v(c)), v(t.origin))
}

/// Every element as a transform, or `None` when one is something else.
fn poses(list: &AnyArray) -> Option<Vec<Xform>> {
    list.iter_shared()
        .map(|v| v.try_to::<Transform3D>().ok().map(|t| xf(&t)))
        .collect()
}

#[godot_api]
impl GSSimAirPose {
    /// The local poses [param locals] with the legs at [param degrees] (left thigh and shin, right thigh and shin,
    /// from straight down, ahead positive) and the feet turned with [param toes] of the shins' lean.
    /// [param rest] is the skeleton-space rest pose, [param parents] each bone's parent, [param bones] the thigh,
    /// knee, foot and pole of the left leg then the right, -1 for one the rig lacks. Empty when the lists do not fit.
    #[func]
    fn pose(
        &self,
        locals: AnyArray,
        rest: AnyArray,
        parents: PackedInt32Array,
        bones: PackedInt32Array,
        degrees: Vector4,
        toes: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimAirPose.pose");
        let (Some(locals), Some(rest)) = (poses(&locals), poses(&rest)) else {
            return VarArray::new();
        };
        let (parents, bones) = (parents.as_slice(), bones.as_slice());
        let count = locals.len();
        let known = |&b: &i32| usize::try_from(b).map_or(true, |b| b < count);
        let &[lt, lk, lf, lp, rt, rk, rf, rp] = bones else {
            return VarArray::new();
        };
        if rest.len() != count
            || parents.len() != count
            || !parents.iter().all(known)
            || !bones.iter().all(known)
        {
            return VarArray::new();
        }
        let leg = |[thigh, knee, foot, pole]: [i32; 4], thigh_deg: f32, shin_deg: f32| Leg {
            thigh,
            knee,
            foot,
            pole,
            thigh_deg,
            shin_deg,
        };
        let legs = [
            leg([lt, lk, lf, lp], degrees.x, degrees.y),
            leg([rt, rk, rf, rp], degrees.z, degrees.w),
        ];
        air_pose(&locals, &rest, parents, &legs, toes)
            .iter()
            .map(|t| gd(t).to_variant())
            .collect()
    }
}
