//! `GSSimDeathEyes`: the view from a dead body's eyes, one call a frame while its player looks through them.

pub(crate) mod anchor;
use godot::classes::{
    ISkeletonModifier3D, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
    Skeleton3D, SkeletonModifier3D,
};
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
/// How far that line runs on past the `Neck`, metres: the collar stands open where the head came off,
/// and an eye just over it looked down inside the body.
const COLLAR: f32 = 0.2;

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

/// What is left of a hidden head, a share of its size: at 0 the bone has no inverse.
const HIDDEN: f32 = 0.001;

/// Shrinks one bone, and all that is skinned to it, after the body is posed: a view from the eyes is inside the head.
#[derive(GodotClass)]
#[class(base = SkeletonModifier3D, init)]
pub struct GSSimHideHead {
    #[var]
    #[init(val = -1)]
    bone: i32,
    _base: Base<SkeletonModifier3D>,
}

#[godot_api]
impl ISkeletonModifier3D for GSSimHideHead {
    fn process_modification(&mut self) {
        if self.bone >= 0
            && let Some(mut skeleton) = self.base().get_skeleton()
        {
            skeleton.set_bone_pose_scale(self.bone, Vector3::ONE * HIDDEN);
        }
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
        crate::calls::hit("GSSimDeathEyes.keep_out");
        self.trunk = body.and_then(|skeleton| {
            let hips = skeleton.find_bone("Hips");
            let neck = skeleton.find_bone("Neck");
            (hips >= 0 && neck >= 0).then_some((skeleton, hips, neck))
        });
    }

    /// [method eye] for `view` (fc_death_eyes.gd), a ragdoll's last two physics steps kept in it.
    #[func]
    pub(crate) fn pose(&self, mut view: Gd<Object>, mask: i64) -> Transform3D {
        crate::calls::hit("GSSimDeathEyes.pose");
        let get = |view: &Gd<Object>, name: &str| view.get(name);
        let mut query = get(&view, "_query").to::<Gd<PhysicsRayQueryParameters3D>>();
        query.set_collision_mask(mask as u32);
        let space = get(&view, "_space").to::<Gd<PhysicsDirectSpaceState3D>>();
        let anchor = get(&view, "_anchor").to::<Gd<Node3D>>();
        let bone: i64 = get(&view, "_bone").to();
        let mut fraction = 0.0;
        if bone < 0 {
            let engine = godot::classes::Engine::singleton();
            let step = engine.get_physics_frames() as i64;
            if step != get(&view, "_step").to::<i64>() {
                view.set("_step", &step.to_variant());
                let last = get(&view, "_last");
                view.set("_before", &last);
                view.set("_last", &anchor.get_global_transform().to_variant());
            }
            fraction = engine.get_physics_interpolation_fraction();
        }
        let offset = get(&view, "_offset").to();
        let before = get(&view, "_before").to();
        let last = get(&view, "_last").to();
        self.eye(anchor, bone, offset, before, last, fraction, space, query)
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
        if let Some((skeleton, hips, neck)) = &self.trunk
            && skeleton.is_instance_valid()
        {
            let to_world = skeleton.get_global_transform();
            let low = to_world * skeleton.get_bone_global_pose(*hips).origin;
            let high = to_world * skeleton.get_bone_global_pose(*neck).origin;
            let collar = (high - low).normalized_or_zero() * COLLAR;
            out.origin = out_of(out.origin, low, high + collar);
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
    // Under a shelf or a stair the ground is looked for from under it, not from on top of it. A head
    // sunk into the floor starts inside it, which the ray up does not report.
    query.set_from(out.origin);
    query.set_to(out.origin + Vector3::UP * SINK);
    let roof = space.intersect_ray(&*query).get("position");
    let from = roof.map_or(out.origin + Vector3::UP * SINK, |point| {
        point.to::<Vector3>() - Vector3::UP * 0.01
    });
    query.set_from(from);
    query.set_to(out.origin - Vector3::UP * LOW);
    let Some(point) = space.intersect_ray(&*query).get("position") else {
        return out;
    };
    let ground = point.to::<Vector3>().y;
    out.origin.y = out.origin.y.max(ground + CLEAR);
    let height = ((out.origin.y - ground - CLEAR) / (LOW - CLEAR)).clamp(0.0, 1.0);
    let limit = DOWN_AT_CLEAR + (-1.0 - DOWN_AT_CLEAR) * height;
    out.basis = levelled(out.basis, limit);
    out
}

/// [param view] looking no further down than [param limit] (the look direction's y), its roll kept.
fn levelled(view: Basis, limit: f32) -> Basis {
    let right = view.col_a();
    let ahead = -view.col_c();
    if ahead.y >= limit {
        return view;
    }
    let level = |v: Vector3| Vector3::new(v.x, 0.0, v.z);
    // Past straight down the look itself points backwards: the heading then comes from the eye's
    // right side, which tipping forward does not turn.
    let flat = level(ahead);
    let steady = Vector3::UP.cross(right) + flat * (1.0 - level(right).length_squared()).max(0.0);
    let weight = ((limit - ahead.y) / 0.3)
        .max((-ahead.y - 0.7) / 0.2)
        .clamp(0.0, 1.0);
    let mut heading =
        flat.normalized_or_zero() * (1.0 - weight) + steady.normalized_or_zero() * weight;
    if heading.length_squared() < 1e-6 {
        // On its side and looking straight down: the way the crown points.
        heading = level(view.col_b());
    }
    if heading.length_squared() < 1e-6 {
        return view;
    }
    let look = heading.normalized() * (1.0 - limit * limit).max(0.0).sqrt() + Vector3::UP * limit;
    let side = right - look * right.dot(look);
    if side.length_squared() < 1e-6 {
        return view;
    }
    let side = side.normalized();
    Basis::from_cols(side, (-look).cross(side), -look)
}
