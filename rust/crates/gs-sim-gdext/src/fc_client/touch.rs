//! `GSSimFcTouch`: what Fatal Contact's touch controls ask every frame: what the crosshair is on (auto fire) and which
//! chests aim assist may pull to. The script passes the camera, the players and the tag rules, once a question.

use crate::names::names;
use godot::classes::{Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::tag_judge::Rules;

names!(Keys {
    body_mesh,
    stand_height,
    player_id,
    script,
    team
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// GSMobileAutoFire's targets.
const NOTHING: i64 = 0;
const ENEMY: i64 = 1;
const FRIEND: i64 = 2;
/// How far the crosshair reads a body, in metres.
const CROSSHAIR_RANGE: f64 = 80.0;
/// How far up a body its chest is.
const CHEST: f64 = 0.6;
/// The height of a body that has no `stand_height`.
const STANDING: f64 = 1.8;

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

struct Body {
    node: Gd<Node3D>,
    feet: Vector3,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTouch {
    ray: Option<Gd<PhysicsRayQueryParameters3D>>,
    /// Who looks and on which side: a body of the same side is a friend.
    viewer_id: i64,
    viewer_team: i64,
}

impl GSSimFcTouch {
    /// Everybody but `me` whose body is in the tree and drawn.
    fn shown(k: &Keys, me: &Gd<Node3D>, others: &AnyArray) -> Vec<Body> {
        let mut out = Vec::with_capacity(others.len());
        for one in others.iter_shared() {
            let Ok(node) = one.try_to::<Gd<Node3D>>() else {
                continue;
            };
            if node == *me || !node.is_inside_tree() {
                continue;
            }
            let mesh = node.get(&k.body_mesh).try_to::<Gd<Node3D>>().ok();
            let feet = match &mesh {
                Some(mesh) if !mesh.is_visible_in_tree() => continue,
                Some(mesh) => mesh.get_global_position(),
                None => node.get_global_position(),
            };
            out.push(Body { node, feet });
        }
        out
    }

    /// The body's `stand_height`, one number for every body of its class: asked of the first in a question.
    fn height(k: &Keys, node: &mut Gd<Node3D>, known: &mut Option<(Variant, f64)>) -> f64 {
        let class = node.get(&k.script);
        if let Some((of, height)) = known
            && *of == class
        {
            return *height;
        }
        let height = if node.has_method(&k.stand_height) {
            node.call(&k.stand_height, &[]).try_to().unwrap_or(STANDING)
        } else {
            STANDING
        };
        *known = Some((class, height));
        height
    }

    fn is_enemy(&self, k: &Keys, node: &Gd<Node3D>) -> bool {
        if !crate::who_lives::lives(node) {
            return false;
        }
        let id: i64 = node.get(&k.player_id).try_to_relaxed().unwrap_or(0);
        let team: i64 = node.get(&k.team).try_to_relaxed().unwrap_or(0);
        !(self.viewer_team > 0 && id != self.viewer_id && team == self.viewer_team)
    }

    fn blocked(
        &mut self,
        space: &mut Option<Gd<PhysicsDirectSpaceState3D>>,
        mask: u32,
        from: Vector3,
        to: Vector3,
    ) -> bool {
        let Some(space) = space.as_mut().filter(|_| mask != 0) else {
            return false;
        };
        let ray = self
            .ray
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        ray.set_from(from);
        ray.set_to(to);
        ray.set_collision_mask(mask);
        !space.intersect_ray(&*ray).is_empty()
    }
}

#[godot_api]
impl GSSimFcTouch {
    /// Who looks, and on which side (0 is none).
    #[func]
    pub(crate) fn set_viewer(&mut self, id: i64, team: i64) {
        crate::calls::hit("GSSimFcTouch.set_viewer");
        self.viewer_id = id;
        self.viewer_team = team;
    }

    /// What the crosshair is on: the nearest body the view's ray passes through. A living opponent with no wall in
    /// front is an enemy, a team-mate or the dead a friend, and anything else nothing. At most one physics ray.
    #[func]
    pub(crate) fn crosshair_kind(
        &mut self,
        eye: Vector3,
        forward: Vector3,
        me: Gd<Node3D>,
        others: AnyArray,
        mut space: Option<Gd<PhysicsDirectSpaceState3D>>,
        mask: u32,
    ) -> i64 {
        crate::calls::hit("GSSimFcTouch.crosshair_kind");
        KEYS.with(|k| {
            let rules = Rules {
                hover_range: CROSSHAIR_RANGE,
                ..Rules::default()
            };
            let mut best: Option<(Gd<Node3D>, Vector3)> = None;
            let mut best_t = f64::INFINITY;
            let mut known = None;
            for mut body in Self::shown(k, &me, &others) {
                // Behind the eye or past the nearest: skipped before the height is asked for.
                let t = f64::from(forward.dot(body.feet - eye));
                if t < -1.0 || t >= best_t {
                    continue;
                }
                let height = Self::height(k, &mut body.node, &mut known);
                if !rules.under_cursor(v(eye), v(forward), v(body.feet), height) {
                    continue;
                }
                best_t = t;
                let chest = body.feet + Vector3::new(0.0, (height * CHEST) as f32, 0.0);
                best = Some((body.node, chest));
            }
            let Some((node, chest)) = best else {
                return NOTHING;
            };
            if !self.is_enemy(k, &node) {
                FRIEND
            } else if self.blocked(&mut space, mask, eye, chest) {
                NOTHING
            } else {
                ENEMY
            }
        })
    }

    /// The chests of the living opponents within `cone_deg` of the view and `reach` metres, with no wall between.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn assist_targets(
        &mut self,
        eye: Vector3,
        forward: Vector3,
        me: Gd<Node3D>,
        others: AnyArray,
        mut space: Option<Gd<PhysicsDirectSpaceState3D>>,
        mask: u32,
        cone_deg: f64,
        reach: f64,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimFcTouch.assist_targets");
        KEYS.with(|k| {
            let cone = cone_deg.to_radians().cos();
            let mut out = PackedVector3Array::new();
            let mut known = None;
            for mut body in Self::shown(k, &me, &others) {
                if !self.is_enemy(k, &body.node) {
                    continue;
                }
                let height = Self::height(k, &mut body.node, &mut known);
                let chest = body.feet + Vector3::new(0.0, (height * CHEST) as f32, 0.0);
                let to = chest - eye;
                let dist = f64::from(to.length());
                if dist < 0.01 || dist > reach || f64::from(forward.dot(to / dist as f32)) < cone {
                    continue;
                }
                if !self.blocked(&mut space, mask, eye, chest) {
                    out.push(chest);
                }
            }
            out
        })
    }
}
