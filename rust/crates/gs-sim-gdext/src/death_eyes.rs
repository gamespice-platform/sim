//! `GSSimDeathEyes`: the view from a dead body's eyes, one call a frame while its player looks through them.

use godot::classes::{Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};

/// How short of a wall or floor the eye stops, metres.
const MARGIN: f64 = 0.12;
/// The lowest the eye lies over the ground, metres: a head that has sunk into the floor saw the sky.
const CLEAR: f32 = 0.2;
/// Under this height over the ground the view is levelled, so a face-down body looks along the floor.
const LOW: f32 = 0.45;
/// How far over the eye the ground is looked for from: the deepest a head sinks.
const SINK: f32 = 0.35;
/// The furthest down the view points (the look direction's y) with the eye at [`CLEAR`].
const DOWN_AT_CLEAR: f32 = -0.25;
/// How close to the line of its own body's trunk a severed head's eye comes, metres: nearer it looked
/// out from inside the chest or the pack.
const TRUNK: f32 = 0.3;

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn from_godot(t: &Transform3D) -> Xform {
    Xform {
        rows: [
            v3(t.basis.rows[0]),
            v3(t.basis.rows[1]),
            v3(t.basis.rows[2]),
        ],
        origin: v3(t.origin),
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

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeathEyes {
    /// The body a severed head's eye stays out of: its skeleton, hips and neck.
    trunk: Option<(Gd<Skeleton3D>, i32, i32)>,
}

#[godot_api]
impl GSSimDeathEyes {
    /// Keeps the eye of a severed head out of the trunk of [param body], from its `Hips` to its `Neck`.
    #[func]
    fn keep_out(&mut self, body: Option<Gd<Skeleton3D>>) {
        self.trunk = body.and_then(|skeleton| {
            let hips = skeleton.find_bone("Hips");
            let neck = skeleton.find_bone("Neck");
            (hips >= 0 && neck >= 0).then_some((skeleton, hips, neck))
        });
    }

    /// The eye: [param offset] from [param anchor]'s [param bone], or with [param bone] below 0 from
    /// [param fraction] of the way from [param before] to [param last] (a body's last two physics
    /// steps). Kept out of whatever [param query]'s ray finds between the head and the eye, off the
    /// ground under it, and looking along that ground rather than into it.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn eye(
        &self,
        anchor: Gd<Node3D>,
        bone: i64,
        offset: Transform3D,
        before: Transform3D,
        last: Transform3D,
        fraction: f64,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        mut query: Gd<PhysicsRayQueryParameters3D>,
    ) -> Transform3D {
        crate::calls::hit("GSSimDeathEyes.eye");
        let at = if bone >= 0 {
            match anchor.try_cast::<Skeleton3D>() {
                Ok(skeleton) => from_godot(&skeleton.get_global_transform())
                    .mul(&from_godot(&skeleton.get_bone_global_pose(bone as i32))),
                Err(node) => from_godot(&node.get_global_transform()),
            }
        } else {
            // The engine's own, so it is the script's to the bit.
            let drawn: Transform3D = before
                .to_variant()
                .call(
                    "interpolate_with",
                    &[last.to_variant(), fraction.to_variant()],
                )
                .to();
            from_godot(&drawn)
        };
        let mut out = to_godot(&at.mul(&from_godot(&offset)));
        let from = to_godot(&at).origin;
        if let Some((skeleton, hips, neck)) = &self.trunk {
            if skeleton.is_instance_valid() {
                let to_world = skeleton.get_global_transform();
                let low = to_world * skeleton.get_bone_global_pose(*hips).origin;
                let high = to_world * skeleton.get_bone_global_pose(*neck).origin;
                out.origin = out_of(out.origin, low, high);
            }
        }
        query.set_from(from);
        query.set_to(out.origin);
        let hit = space.intersect_ray(&query);
        if let Some(point) = hit.get("position") {
            let point: Vector3 = point.to();
            let way = v3(out.origin - from);
            let reach = (f64::from(v3(point - from).length()) - MARGIN).max(0.0);
            let step = way.normalized().scale(reach);
            out.origin = from + Vector3::new(step.x, step.y, step.z);
        }
        off_the_ground(out, &mut space, &mut query)
    }
}

/// [param eye], or the nearest point [`TRUNK`] from the line from [param low] to [param high].
fn out_of(eye: Vector3, low: Vector3, high: Vector3) -> Vector3 {
    let along = high - low;
    let t = if along.length_squared() > 1e-6 {
        ((eye - low).dot(along) / along.length_squared()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let nearest = low + along * t;
    let away = eye - nearest;
    if away.length() >= TRUNK {
        return eye;
    }
    // On the line itself there is no way out of its own: up.
    let way = if away.length_squared() > 1e-8 {
        away.normalized()
    } else {
        Vector3::UP
    };
    nearest + way * TRUNK
}

fn off_the_ground(
    mut out: Transform3D,
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    query: &mut Gd<PhysicsRayQueryParameters3D>,
) -> Transform3D {
    query.set_from(out.origin + Vector3::UP * SINK);
    query.set_to(out.origin - Vector3::UP * LOW);
    let Some(point) = space.intersect_ray(&*query).get("position") else {
        return out;
    };
    let ground = point.to::<Vector3>().y;
    out.origin.y = out.origin.y.max(ground + CLEAR);
    let height = ((out.origin.y - ground - CLEAR) / (LOW - CLEAR)).clamp(0.0, 1.0);
    let limit = DOWN_AT_CLEAR + (-1.0 - DOWN_AT_CLEAR) * height;
    let ahead = -out.basis.col_c();
    if ahead.y >= limit {
        return out;
    }
    // About the level axis across the view; looking straight down there is none, so the eye's own.
    let across = ahead.cross(Vector3::UP);
    let axis = if across.length_squared() > 1e-6 {
        across.normalized()
    } else {
        let right = out.basis.col_a();
        Vector3::new(right.x, 0.0, right.z).normalized()
    };
    if axis.is_normalized() {
        let turn = limit.asin() - ahead.y.clamp(-1.0, 1.0).asin();
        out.basis = Basis::from_axis_angle(axis, turn) * out.basis;
    }
    out
}
