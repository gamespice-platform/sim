//! `GSSimBotWalk`: game-hide-n-seek's `HsBots._next_corner` and `_body_clear`, one call each.
//!
//! The game binds a ray that skips the map's doors (`set_sight`) and sets the body (`set_rules`).
//! The same corner and the same rays in the same order as the script (`gs_sim_seek::walk`; the
//! game's `HS_WALK_VERIFY` holds the two together).

use crate::sight::{GSSimSightRay, SightQuery};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_seek::walk::{Rules, body_clear, hop_and_duck, next_corner};

/// The body a stand-in walks, and what stops it.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotWalk {
    sight: Option<Gd<GSSimSightRay>>,
    query: SightQuery,
    rules: Rules,
    path: Vec<Vec3>,
}

#[godot_api]
impl GSSimBotWalk {
    /// The ray a body's way is asked with (none: every way is clear).
    #[func]
    fn set_sight(&mut self, ray: Option<Gd<GSSimSightRay>>) {
        crate::calls::hit("GSSimBotWalk.set_sight");
        self.sight = ray;
        self.query = SightQuery::default();
    }

    /// The body's radius and step, how near a corner is passed without asking the way on, and how
    /// far in height a corner may be to count as reached.
    #[func]
    fn set_rules(&mut self, radius: f64, step: f64, corner_close: f64, level: f64) {
        crate::calls::hit("GSSimBotWalk.set_rules");
        self.rules = Rules {
            radius,
            step,
            corner_close,
            level,
        };
    }

    /// `_body_clear`: whether a body walks straight from [param at] to [param to].
    #[func]
    fn body_clear(&mut self, at: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimBotWalk.body_clear");
        let conf = self.sight.as_ref().map(|s| s.bind().conf());
        let query = &mut self.query;
        body_clear(&self.rules, v3(at), v3(to), &mut |a, b| match &conf {
            Some(c) => c.clear_to(query, gv(a), gv(b)),
            None => true,
        })
    }

    /// game-hide-n-seek's `_hop_and_duck`: bit 1 to jump (the corner is above a step and a jump
    /// link's foot in `feet` is near), bit 2 to crouch (`ray` meets something over the head one
    /// pace along `dir`).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn hop_and_duck(
        &self,
        ray: Gd<GSSimSightRay>,
        feet: PackedVector3Array,
        at: Vector3,
        corner: Vector3,
        dir: Vector3,
        height: f64,
        grounded: bool,
    ) -> i64 {
        crate::calls::hit("GSSimBotWalk.hop_and_duck");
        let ray = ray.bind();
        i64::from(hop_and_duck(
            &self.rules,
            v3(at),
            v3(corner),
            v3(dir),
            height,
            grounded,
            &mut feet.as_slice().iter().map(|p| v3(*p)),
            &mut |a, b| ray.line(gv(a), gv(b)),
        ))
    }

    /// `_next_corner`: the corner of [param path] a walker at [param at] is on its way to, from
    /// [param corner] on.
    #[func]
    fn next_corner(&mut self, path: PackedVector3Array, corner: i64, at: Vector3) -> i64 {
        crate::calls::hit("GSSimBotWalk.next_corner");
        let Ok(corner) = usize::try_from(corner) else {
            godot_error!("GSSimBotWalk.next_corner: corner {corner} is negative");
            return corner;
        };
        self.path.clear();
        self.path.extend(path.as_slice().iter().map(|p| v3(*p)));
        let conf = self.sight.as_ref().map(|s| s.bind().conf());
        let query = &mut self.query;
        let mut clear = |a: Vec3, b: Vec3| match &conf {
            Some(c) => c.clear_to(query, gv(a), gv(b)),
            None => true,
        };
        next_corner(&self.rules, &self.path, corner, v3(at), &mut clear) as i64
    }
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}
