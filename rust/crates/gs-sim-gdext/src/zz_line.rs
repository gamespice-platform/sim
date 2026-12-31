//! `GSSimZzLine`: whether a friend of a Zombie Zone stand-in stands in its line of fire, asked before every shot: the
//! team, the sight lines past the target and the friends' hitboxes in one call.

use crate::sight::{GSSimSightRay, SightQuery};
use crate::zz_survivor::{is_alive, object, read, stand};
use godot::builtin::AnyArray;
use godot::classes::{Geometry3D, Node3D};
use godot::prelude::*;
use gs_sim_survivors::{ALIVE, CLOSE, FAR, HIT, Hitbox, Line, Shape, Team, Vec3};

/// A friend this close is in the way, holding the muzzle or not: the shot leaves a few ticks after the decision, and a
/// stand-in that walks on in between has the friend at its muzzle by then.
const NEAR: f32 = 0.5;
/// `GSDamageRules.PASS_THROUGH_AT_MUZZLE`.
const AT_MUZZLE: i64 = 1;

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// The shot a stand-in thinks of.
struct Shot {
    eye: Vector3,
    at: Vector3,
    cone: f64,
    /// Metres round the eye a friend's hitboxes must hold too before the friend counts as holding the muzzle.
    margin: f32,
    /// Whether a friend holding the muzzle is passed through.
    through: bool,
}

/// A hitbox and where it is.
struct Placed {
    hitbox: Hitbox,
    at: Transform3D,
}

/// The enabled boxes of a `GSHitboxSet`.
fn boxes(set: &Gd<Node3D>) -> Vec<Placed> {
    let list: AnyArray = set
        .get("_hitboxes")
        .try_to()
        .unwrap_or_else(|_| VarArray::new().upcast_any_array());
    list.iter_shared()
        .filter_map(|of| of.try_to::<Gd<Node3D>>().ok())
        .filter_map(|node| {
            let of = node.clone().upcast::<Object>();
            read::<bool>(&of, "enabled").then(|| Placed {
                hitbox: Hitbox {
                    shape: match read::<i64>(&of, "shape") {
                        1 => Shape::Box,
                        2 => Shape::Sphere,
                        _ => Shape::Capsule,
                    },
                    radius: read(&of, "radius"),
                    height: read(&of, "height"),
                    half_extents: v3(read(&of, "half_extents")),
                },
                at: node.get_global_transform(),
            })
        })
        .collect()
}

impl Shot {
    /// Whether the set holds the eye with room to spare: an eye near its edge counts as not held.
    fn held_by(&self, set: &Gd<Node3D>, boxes: &[Placed]) -> bool {
        let of = set.clone().upcast::<Object>();
        if !read::<bool>(&of, "enabled") {
            return false;
        }
        let centre = set.get_global_transform() * read::<Vector3>(&of, "bounds_offset");
        let radius: f64 = read(&of, "bounds_radius");
        let holds = |point: Vector3| {
            f64::from(centre.distance_to(point)) <= radius
                && boxes
                    .iter()
                    .any(|of| of.hitbox.holds(v3(of.at.affine_inverse() * point)))
        };
        let m = self.margin;
        holds(self.eye)
            && [(m, 0.0), (-m, 0.0), (0.0, m), (0.0, -m)]
                .iter()
                .all(|&(x, z)| holds(self.eye + Vector3::new(x, 0.0, z)))
    }

    /// Whether the hitboxes of `friend`, its middle at `middle`, are on the line.
    fn meets(&self, friend: &Gd<Object>, middle: Vector3) -> bool {
        let Ok(set) = friend.get("hitboxes").try_to::<Gd<Node3D>>() else {
            return false;
        };
        if Vector2::new(middle.x - self.eye.x, middle.z - self.eye.z).length() < NEAR {
            return true;
        }
        let boxes = boxes(&set);
        if self.through && self.held_by(&set, &boxes) {
            return false;
        }
        let geometry = Geometry3D::singleton();
        boxes.iter().any(|of| {
            let half = of.hitbox.half_axis() as f32;
            let low = of.at * Vector3::new(0.0, -half, 0.0);
            let high = of.at * Vector3::new(0.0, half, 0.0);
            let near = geometry.get_closest_points_between_segments(self.eye, self.at, low, high);
            let near = near.as_slice();
            let apart = f64::from(near[0].distance_to(near[1]));
            of.hitbox
                .met(apart, f64::from(self.eye.distance_to(near[0])), self.cone)
        })
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzLine {
    query: SightQuery,
}

#[godot_api]
impl GSSimZzLine {
    /// Whether one of `team` other than `player` is in the line from `eye` to `at`, or behind `at` where a shot that
    /// `flies` metres still reaches it. `level` is the server's pass-through level (below always), `config` the game's
    /// settings (`bot_friend_*`, `bot_muzzle_margin`). `ray` is bound to the world's walls; a valid `clear`
    /// (`func(from, to) -> bool`) answers the sight lines instead, for a game that changed them.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn friend_in_way(
        mut this: Gd<Self>,
        player: Gd<Object>,
        team: AnyArray,
        eye: Vector3,
        at: Vector3,
        flies: f64,
        level: i64,
        config: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        clear: Callable,
    ) -> bool {
        crate::calls::hit("GSSimZzLine.friend_in_way");
        let (friends, feet): (Vec<_>, Vec<_>) = team
            .iter_shared()
            .filter_map(object)
            .filter(|of| *of != player && is_alive(of) && !read::<bool>(of, "watching"))
            .filter_map(|of| stand(&of).map(|(feet, _)| (of, v3(feet))))
            .unzip();
        let mut rows = Team::default();
        rows.load(feet.iter().copied(), &vec![ALIVE; feet.len()]);
        let cone = read::<f64>(&config, "bot_friend_cone_degrees")
            .to_radians()
            .tan();
        let line = Line {
            eye: v3(eye),
            at: v3(at),
            clearance: read(&config, "bot_friend_clearance"),
            flies,
            far_cone: read::<f64>(&config, "bot_friend_far_cone_degrees").to_radians(),
            cone,
        };
        let shot = Shot {
            eye,
            at,
            cone,
            margin: read::<f64>(&config, "bot_muzzle_margin") as f32,
            through: level >= AT_MUZZLE,
        };
        let conf = ray.map(|ray| ray.bind().conf());
        // Taken out, so that a hook may ask too.
        let mut query = std::mem::take(&mut this.bind_mut().query);
        let mut sees = |to: Vector3| {
            if clear.is_valid() {
                #[cfg(feature = "zombie")]
                return crate::zz_asks::clear_hook(&clear, eye, to);
                #[cfg(not(feature = "zombie"))]
                let args = [eye.to_variant(), to.to_variant()];
                #[cfg(not(feature = "zombie"))]
                return clear.call(&args).try_to_relaxed().unwrap_or(false);
            }
            conf.as_ref()
                .is_some_and(|conf| conf.clear_to(&mut query, eye, to))
        };
        let found = rows.on_line(&line, -1);
        let blocked = found.as_chunks::<2>().0.iter().any(|&[row, bits]| {
            let row = row as usize;
            let middle =
                Vector3::new(feet[row].x, feet[row].y, feet[row].z) + Vector3::new(0.0, 0.9, 0.0);
            bits & HIT != 0
                || (bits & FAR != 0 && sees(middle))
                || (bits & CLOSE != 0 && shot.meets(&friends[row], middle))
        });
        this.bind_mut().query = query;
        blocked
    }
}
