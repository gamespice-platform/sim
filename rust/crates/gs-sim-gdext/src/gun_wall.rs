//! `GSSimGunWall`: the held gun's physics questions about the wall in front of it (fc-weapons' `AwWallSlam.probe_from`,
//! `probe_sides` and `barrel_turn`, and the view model's `_drawn_gun_world_share`), asked in one call each.
//! A gun in open air costs one sphere query instead of six rays and a sweep, or nine rays.

use godot::classes::{
    CharacterBody3D, Object, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
    PhysicsShapeQueryParameters3D, SphereShape3D,
};
use godot::prelude::*;
use gs_sim_arms::wall::{
    Turn, barrel, ignored_surface, obstruction, pitch_down, reach_of, side_offsets,
};
use gs_sim_math::{Vec3, Xform, maxf, minf};

use crate::world_hold::{gt, gv, v3, xf};

/// `AwWallSlam.BOUND_SLACK` and `BOUND_MAX`.
const BOUND_SLACK: f64 = 0.1;
const BOUND_MAX: usize = 8;

/// The dictionary keys read, made once.
struct Keys {
    position: Variant,
    normal: Variant,
    collider: Variant,
    collider_id: Variant,
    rid: Variant,
}

pub(crate) struct Tools {
    ray: Gd<PhysicsRayQueryParameters3D>,
    ball: Gd<SphereShape3D>,
    sweep: Gd<PhysicsShapeQueryParameters3D>,
    rest: Gd<PhysicsShapeQueryParameters3D>,
    keys: Keys,
}

/// What stops a probe: the layers, whether characters are walked through, and the bodies never hit.
pub(crate) struct Stops {
    pub(crate) mask: u32,
    pub(crate) ignore_characters: bool,
    pub(crate) exclude: Array<Rid>,
}

pub(crate) struct Hit {
    pub(crate) at: Vec3,
    normal: Vec3,
}

/// A gun's `wall_*` numbers, read out of the script's row.
pub(crate) struct Numbers {
    pub(crate) margin: f64,
    pub(crate) cap: f64,
    pub(crate) floor_look: f64,
    pub(crate) cast: f64,
}

/// A held gun, asked how a wall turns its barrel.
pub(crate) struct Gun {
    pub(crate) numbers: Numbers,
    pub(crate) reach: f64,
    pub(crate) spread: f64,
    pub(crate) impulse: f64,
    pub(crate) lean: f64,
    /// In the view's space.
    pub(crate) muzzle: Vec3,
    pub(crate) scale: f64,
    pub(crate) retract: f64,
    pub(crate) tilt: f64,
    pub(crate) speed: f64,
    pub(crate) aim: f64,
    /// Sideways speed for a gun whose turn also answers how it meets the wall, `None` for one that does not.
    pub(crate) strafe: Option<f64>,
}

struct Found {
    depth: f64,
    /// World space.
    normal: Vec3,
}

fn shape_query(ball: &Gd<SphereShape3D>) -> Gd<PhysicsShapeQueryParameters3D> {
    let mut q = PhysicsShapeQueryParameters3D::new_gd();
    q.set_shape(ball);
    q.set_collide_with_areas(false);
    q
}

pub(crate) fn number(row: &VarDictionary, key: &str) -> f64 {
    let value = row.get(key).unwrap_or_default();
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}

pub(crate) fn numbers(row: &VarDictionary) -> Numbers {
    Numbers {
        margin: number(row, "margin"),
        cap: number(row, "max"),
        floor_look: number(row, "floor_look"),
        cast: number(row, "cast"),
    }
}

fn is_character(body: Option<Variant>) -> bool {
    body.and_then(|b| b.try_to::<Gd<Object>>().ok())
        .is_some_and(|b| b.try_cast::<CharacterBody3D>().is_ok())
}

/// `list` and `rid`, in a list of its own.
fn with(list: &Array<Rid>, rid: Option<Variant>) -> Array<Rid> {
    let mut out = list.duplicate_shallow();
    if let Some(rid) = rid.and_then(|r| r.try_to::<Rid>().ok()) {
        out.push(rid);
    }
    out
}

impl Tools {
    pub(crate) fn new() -> Self {
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collide_with_areas(false);
        let ball = SphereShape3D::new_gd();
        Self {
            ray,
            sweep: shape_query(&ball),
            rest: shape_query(&ball),
            ball,
            keys: Keys {
                position: "position".to_variant(),
                normal: "normal".to_variant(),
                collider: "collider".to_variant(),
                collider_id: "collider_id".to_variant(),
                rid: "rid".to_variant(),
            },
        }
    }

    pub(crate) fn aim(&mut self, stops: &Stops, from: Vec3) {
        self.ray.set_from(gv(from));
        self.ray.set_collision_mask(stops.mask);
        self.ray.set_exclude(&stops.exclude);
    }

    /// The first thing on the way from the point of [method aim] to `to` that `stops` stops at, through at most `hops` bodies.
    pub(crate) fn cast(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        stops: &Stops,
        to: Vec3,
        hops: usize,
    ) -> Option<Hit> {
        self.ray.set_to(gv(to));
        let mut skip: Option<Array<Rid>> = None;
        let mut out = None;
        for _ in 0..hops {
            let found = space.intersect_ray(&self.ray);
            let (Some(at), Some(normal)) =
                (found.get(&self.keys.position), found.get(&self.keys.normal))
            else {
                break;
            };
            if stops.ignore_characters && is_character(found.get(&self.keys.collider)) {
                let more = with(
                    skip.as_ref().unwrap_or(&stops.exclude),
                    found.get(&self.keys.rid),
                );
                self.ray.set_exclude(&more);
                skip = Some(more);
                continue;
            }
            out = Some(Hit {
                at: v3(at.to()),
                normal: v3(normal.to()),
            });
            break;
        }
        if skip.is_some() {
            self.ray.set_exclude(&stops.exclude);
        }
        out
    }

    fn set_radius(&mut self, radius: f64) {
        if self.ball.get_radius() != radius as f32 {
            self.ball.set_radius(radius as f32);
        }
    }

    fn near(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        stops: &Stops,
        from: Vec3,
        radius: f64,
        most: usize,
    ) -> Array<VarDictionary> {
        self.set_radius(radius);
        self.rest
            .set_transform(Transform3D::new(Basis::IDENTITY, gv(from)));
        self.rest.set_collision_mask(stops.mask);
        self.rest.set_exclude(&stops.exclude);
        space
            .intersect_shape_ex(&self.rest)
            .max_results(most as i32)
            .done()
    }

    /// The nearest thing `stops` stops at on the way from `eye` to each of `points`, as a share of that way; 1 for none.
    pub(crate) fn world_share(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        stops: &Stops,
        eye: Vec3,
        points: &[Vec3],
    ) -> f64 {
        let reach = points
            .iter()
            .fold(0.0, |most, &p| maxf(most, f64::from(eye.distance_to(p))));
        if self
            .near(space, stops, eye, maxf(reach, 0.01), 1)
            .is_empty()
        {
            return 1.0;
        }
        let mut share = 1.0;
        self.aim(stops, eye);
        for &point in points {
            let gap = point - eye;
            let length = f64::from(gap.length());
            if length < 0.05 {
                continue;
            }
            let to = point - gap.div_scalar(length).scale(0.02);
            if let Some(hit) = self.cast(space, stops, to, 4) {
                share = minf(share, f64::from(eye.distance_to(hit.at)) / length);
            }
        }
        share
    }

    /// `AwWallSlam._open_air`: nothing a probe could stop at is within `radius`.
    fn open_air(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        stops: &Stops,
        from: Vec3,
        radius: f64,
    ) -> bool {
        let hits = self.near(space, stops, from, radius, BOUND_MAX);
        if hits.len() >= BOUND_MAX {
            return false;
        }
        if !stops.ignore_characters {
            return hits.is_empty();
        }
        hits.iter_shared()
            .all(|h| is_character(h.get(&self.keys.collider)))
    }

    /// `AwWallSlam.probe_from`: `[depth, normal x, y, z (view space), up, down, left, right]`; with `bound` one sphere
    /// answers for a gun in open air.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn probed(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        stops: &Stops,
        eye: &Xform,
        reach: f64,
        muzzle_dir: Vec3,
        w: &Numbers,
        spread: f64,
        bound: bool,
    ) -> [f64; 8] {
        let mut out = [0.0f64; 8];
        let radius = maxf(reach + w.margin, w.cast) + BOUND_SLACK;
        if reach <= 0.01 || (bound && self.open_air(space, stops, eye.origin, radius)) {
            return out;
        }
        let found = self.depth(space, stops, eye, reach, muzzle_dir, w);
        let n = eye.affine_inverse().basis_xform(found.normal);
        out[0] = found.depth;
        out[1] = f64::from(n.x);
        out[2] = f64::from(n.y);
        out[3] = f64::from(n.z);
        if spread > 0.0 {
            let sides = self.sides(space, stops, eye, reach, muzzle_dir, w, spread);
            out[4..].copy_from_slice(&sides);
        }
        out
    }

    /// `AwWallSlam._sweep`: the distance, normal (zero for none) and height above `from` of what the sphere stops at.
    fn swept(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        stops: &Stops,
        from: Vec3,
        dir: Vec3,
        length: f64,
        radius: f64,
    ) -> Option<(f64, Vec3, f64)> {
        self.set_radius(radius);
        let motion = dir.scale(maxf(length - radius, 0.0));
        self.sweep
            .set_transform(Transform3D::new(Basis::IDENTITY, gv(from)));
        self.sweep.set_motion(gv(motion));
        self.sweep.set_collision_mask(stops.mask);
        self.sweep.set_exclude(&stops.exclude);
        self.rest.set_collision_mask(stops.mask);
        self.rest.set_exclude(&stops.exclude);
        let mut skip: Option<Array<Rid>> = None;
        for _ in 0..4 {
            let parts = space.cast_motion(&self.sweep);
            let (Some(safe), Some(unsafe_part)) = (parts.get(0), parts.get(1)) else {
                return None;
            };
            if safe >= 1.0 {
                return None;
            }
            let at = from + motion.scale(f64::from(unsafe_part));
            self.rest
                .set_transform(Transform3D::new(Basis::IDENTITY, gv(at)));
            let rest = space.get_rest_info(&self.rest);
            if stops.ignore_characters && self.rests_on_character(&rest) {
                let more = with(
                    skip.as_ref().unwrap_or(&stops.exclude),
                    rest.get(&self.keys.rid),
                );
                self.sweep.set_exclude(&more);
                self.rest.set_exclude(&more);
                skip = Some(more);
                continue;
            }
            let distance = f64::from(motion.scale(f64::from(safe)).length()) + radius;
            let normal = rest
                .get(&self.keys.normal)
                .map_or(Vec3::default(), |n| v3(n.to()));
            return Some((distance, normal, f64::from(at.y) - f64::from(from.y)));
        }
        None
    }

    fn rests_on_character(&self, rest: &VarDictionary) -> bool {
        rest.get(&self.keys.collider_id)
            .and_then(|id| id.try_to::<i64>().ok())
            .and_then(InstanceId::try_from_i64)
            .and_then(|id| Gd::<Object>::try_from_instance_id(id).ok())
            .is_some_and(|b| b.try_cast::<CharacterBody3D>().is_ok())
    }

    /// `AwWallSlam.probe_from` without its side rays.
    fn depth(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        stops: &Stops,
        eye: &Xform,
        reach: f64,
        muzzle_dir: Vec3,
        w: &Numbers,
    ) -> Found {
        let from = eye.origin;
        let forward = forward_of(eye);
        let down = pitch_down(forward);
        let mut best = f64::INFINITY;
        let mut normal = Vec3::default();
        self.aim(stops, from);
        for dir in [muzzle_dir, forward] {
            let to = from + dir.scale(reach + w.margin);
            let Some(hit) = self.cast(space, stops, to, 8) else {
                continue;
            };
            let rise = f64::from(hit.at.y) - f64::from(from.y);
            let d = f64::from(from.distance_to(hit.at));
            if d < best && !ignored_surface(hit.normal, rise, down, w.floor_look) {
                best = d;
                normal = hit.normal;
            }
        }
        if w.cast > 0.001 {
            let swept = self.swept(space, stops, from, muzzle_dir, reach + w.margin, w.cast);
            if let Some((d, n, height)) = swept
                && d < best
            {
                best = d;
                if n != Vec3::default() && !ignored_surface(n, height, down, w.floor_look) {
                    normal = n;
                } else if normal == Vec3::default() {
                    best = f64::INFINITY;
                }
            }
        }
        Found {
            depth: obstruction(reach, best, w.margin, w.cap),
            normal,
        }
    }

    /// `AwWallSlam.probe_sides`: up, down, left, right.
    #[allow(clippy::too_many_arguments)]
    fn sides(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        stops: &Stops,
        eye: &Xform,
        reach: f64,
        muzzle_dir: Vec3,
        w: &Numbers,
        spread: f64,
    ) -> [f64; 4] {
        let from = eye.origin;
        let forward = forward_of(eye);
        let down = pitch_down(forward);
        self.aim(stops, from);
        side_offsets(eye).map(|offset| {
            let dir = (muzzle_dir.scale(reach) + offset.scale(spread)).normalized();
            let hit = self.cast(space, stops, from + dir.scale(reach + w.margin), 8);
            let d = hit.map_or(f64::INFINITY, |hit| {
                let rise = f64::from(hit.at.y) - f64::from(from.y);
                if ignored_surface(hit.normal, rise, down, w.floor_look) {
                    f64::INFINITY
                } else {
                    f64::from(from.distance_to(hit.at))
                }
            });
            let along = f64::from(dir.dot(forward));
            obstruction(reach * along, d * along, w.margin, w.cap)
        })
    }

    /// `AwWallSlam.barrel_turn`: the rotation (view space) a wall puts on the barrel, `None` for no wall in front.
    /// `bound`: one sphere query first, which ends it for a gun in open air.
    pub(crate) fn barrel(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        stops: &Stops,
        eye: &Xform,
        gun: &Gun,
        bound: bool,
    ) -> Option<Xform> {
        let dist = f64::from(gun.muzzle.length());
        if dist < 0.01 || gun.retract <= 0.0 {
            return None;
        }
        let w = &gun.numbers;
        let reach = reach_of(dist, gun.scale, gun.reach);
        if reach <= 0.01 {
            return None;
        }
        let radius = maxf(reach + w.margin, w.cast) + BOUND_SLACK;
        if bound && self.open_air(space, stops, eye.origin, radius) {
            return None;
        }
        let dir = eye.basis_xform(gun.muzzle).div_scalar(dist);
        let Found { depth, normal } = self.depth(space, stops, eye, reach, dir, w);
        if depth <= 0.0 {
            return None;
        }
        let (closing, lateral) = gun.strafe.map_or((0.0, 0.0), |strafe| {
            let facing = if normal == Vec3::ZERO {
                1.0
            } else {
                let n = eye.affine_inverse().basis_xform(normal);
                f64::from(n.z).clamp(0.0, 1.0)
            };
            (gun.speed * facing, strafe)
        });
        let spread = gun.spread / maxf(gun.scale, 0.1);
        let sides = if spread > 0.0 {
            self.sides(space, stops, eye, reach, dir, w, spread)
        } else {
            [0.0; 4]
        };
        Some(barrel(&Turn {
            depth,
            sides,
            muzzle: gun.muzzle,
            speed: gun.speed,
            aim: gun.aim,
            retract: gun.retract,
            tilt: gun.tilt,
            impulse: gun.impulse,
            cap: w.cap,
            lean: gun.lean,
            closing,
            lateral,
        }))
    }
}

/// `-eye.basis.z.normalized()`.
fn forward_of(eye: &Xform) -> Vec3 {
    -Vec3::new(eye.rows[0].z, eye.rows[1].z, eye.rows[2].z).normalized()
}

/// One for every gun: it keeps its queries, no state.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimGunWall {
    tools: Option<Tools>,
}

#[godot_api]
impl GSSimGunWall {
    /// `AwWallSlam.probe_from`: `[depth, normal x, y, z (view space), up, down, left, right]`. [param row] is the gun's
    /// `wall_*` numbers (margin, max, floor_look, cast); with [param bound] one sphere answers for a gun in open air.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn probe(
        &mut self,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        eye: Transform3D,
        reach: f64,
        mask: i64,
        ignore_characters: bool,
        exclude: Array<Rid>,
        muzzle_dir: Vector3,
        row: VarDictionary,
        spread: f64,
        bound: bool,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimGunWall.probe");
        let tools = self.tools.get_or_insert_with(Tools::new);
        let stops = Stops {
            mask: mask as u32,
            ignore_characters,
            exclude,
        };
        let (eye, dir, w) = (xf(eye), v3(muzzle_dir), numbers(&row));
        PackedFloat64Array::from(
            tools.probed(&mut space, &stops, &eye, reach, dir, &w, spread, bound),
        )
    }

    /// `AwWallSlam.barrel_turn` at the gun's own size: the view-space turn a wall holds the barrel at. [param pose] is
    /// `[view scale, retract scale, tilt scale, speed, aim]`, and a sixth number, the sideways speed, for a gun whose
    /// turn also answers how fast it meets the wall.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn barrel_turn(
        &mut self,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        eye: Transform3D,
        muzzle: Vector3,
        row: VarDictionary,
        pose: PackedFloat64Array,
        mask: i64,
        ignore_characters: bool,
        exclude: Array<Rid>,
        bound: bool,
    ) -> Basis {
        crate::calls::hit("GSSimGunWall.barrel_turn");
        let &[scale, retract, tilt, speed, aim, ref rest @ ..] = pose.as_slice() else {
            return Basis::IDENTITY;
        };
        let gun = Gun {
            numbers: numbers(&row),
            reach: number(&row, "reach"),
            spread: number(&row, "spread"),
            impulse: number(&row, "impulse"),
            lean: number(&row, "lean"),
            muzzle: v3(muzzle),
            scale,
            retract,
            tilt,
            speed,
            aim,
            strafe: rest.first().copied(),
        };
        let stops = Stops {
            mask: mask as u32,
            ignore_characters,
            exclude,
        };
        self.tools
            .get_or_insert_with(Tools::new)
            .barrel(&mut space, &stops, &xf(eye), &gun, bound)
            .map_or(Basis::IDENTITY, |turn| gt(turn).basis)
    }

    /// The rays of the view model's `_drawn_gun_world_share` from [param eye] to [param points]: the nearest hit as a
    /// share of its ray's length, 1 for a gun the world is in front of no part of.
    #[func]
    fn world_share(
        &mut self,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        eye: Vector3,
        points: PackedVector3Array,
        mask: i64,
        ignore_characters: bool,
        exclude: Array<Rid>,
    ) -> f64 {
        crate::calls::hit("GSSimGunWall.world_share");
        let stops = Stops {
            mask: mask as u32,
            ignore_characters,
            exclude,
        };
        let points: Vec<Vec3> = points.as_slice().iter().map(|&p| v3(p)).collect();
        self.tools
            .get_or_insert_with(Tools::new)
            .world_share(&mut space, &stops, v3(eye), &points)
    }
}
