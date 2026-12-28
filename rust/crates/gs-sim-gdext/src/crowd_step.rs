//! `GSSimCrowdStep`: bots stepping round the people beside them, for a small crowd written once
//! a tick (game-hide-n-seek's and game-murder-mystery's `_step_round_people` and the latter's
//! `_nearest_to`, `_crowd`, `_pick_victim` and `_witnesses`; `gs_sim_crowd::round` and `company`).
//!
//! A game writes everybody's feet and flags before its bots are driven (`load`), then asks
//! `step` once per bot with the move it wants. Somebody moved mid-tick means another `load`.

use godot::prelude::*;
use gs_sim_crowd::company::{Costs, around, knot, victim};
use gs_sim_crowd::round::{Person, Rules, nearest, step_round};
use gs_sim_math::Vec3;

/// The tick's people and the asks over them.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCrowdStep {
    people: Vec<Person>,
    rules: Rules,
    costs: Costs,
}

#[godot_api]
impl GSSimCrowdStep {
    /// How near somebody is stepped round (1.1), within what height (1.5), and how much the
    /// push weighs against the move (2.0).
    #[func]
    pub(crate) fn set_rules(&mut self, radius: f64, height: f64, weight: f64) {
        crate::calls::hit("GSSimCrowdStep.set_rules");
        self.rules = Rules {
            radius,
            height,
            weight,
        };
    }

    /// The tick's people in the game's order: their feet and a flag word each. Somebody is in
    /// play when `flags & mask == want`. Returns whether the lengths agreed (none are kept when not).
    #[func]
    pub(crate) fn load(
        &mut self,
        at: PackedVector3Array,
        flags: PackedInt32Array,
        mask: i32,
        want: i32,
    ) -> bool {
        crate::calls::hit("GSSimCrowdStep.load");
        let (a, f) = (at.as_slice(), flags.as_slice());
        self.people.clear();
        if a.len() != f.len() {
            godot_error!("GSSimCrowdStep.load: {} feet, {} flags", a.len(), f.len());
            return false;
        }
        self.people.extend(a.iter().zip(f).map(|(p, &w)| Person {
            at: v3(*p),
            active: w & mask == want,
            flags: w,
        }));
        true
    }

    /// The people held.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimCrowdStep.count");
        self.people.len() as i64
    }

    /// The move (x right, y forward) the person at `slot` makes instead of `wish`, facing
    /// `yaw_degrees`: aside from whoever is beside them, never back. A slot outside the table
    /// is an error and gives `wish` back.
    #[func]
    pub(crate) fn step(&self, slot: i64, wish: Vector2, yaw_degrees: f64) -> Vector2 {
        crate::calls::hit("GSSimCrowdStep.step");
        let Some(me) = self.slot("step", slot) else {
            return wish;
        };
        let [x, y] = step_round(&self.people, &self.rules, me, [wish.x, wish.y], yaw_degrees);
        Vector2::new(x, y)
    }

    /// The person in play nearest `at` whose slot is not in `skip` (the first of equals), or -1.
    #[func]
    fn nearest(&self, at: Vector3, skip: PackedInt32Array) -> i64 {
        crate::calls::hit("GSSimCrowdStep.nearest");
        nearest(&self.people, v3(at), skip.as_slice()).map_or(-1, |i| i as i64)
    }

    /// The middle of the largest knot of people the person at `slot` could join (each one with
    /// whoever is nearer them than `within`), the nearer of equals; `Vector3.INF` for nobody.
    #[func]
    fn knot(&self, slot: i64, within: f64) -> Vector3 {
        crate::calls::hit("GSSimCrowdStep.knot");
        self.slot("knot", slot)
            .and_then(|me| knot(&self.people, me, within))
            .map_or(Vector3::INF, |c| Vector3::new(c.x, c.y, c.z))
    }

    /// What `victim` weighs, in metres: who is company (nearer than `alone`, 9), what each one
    /// costs (25), what a prize is worth (10) and what more than one costs the calm (60).
    #[func]
    fn set_costs(&mut self, alone: f64, company: f64, prize: f64, crowd: f64) {
        crate::calls::hit("GSSimCrowdStep.set_costs");
        self.costs = Costs {
            alone,
            company,
            prize,
            crowd,
        };
    }

    /// The slot of whoever the person at `slot` goes after (the cheapest, the first of equals),
    /// or -1. A `skip` flag is neither victim nor company; a `prize` flag is worth more.
    #[func]
    fn victim(&self, slot: i64, skip: i32, prize: i32, desperate: bool) -> i64 {
        crate::calls::hit("GSSimCrowdStep.victim");
        self.slot("victim", slot)
            .and_then(|me| victim(&self.people, &self.costs, me, skip, prize, desperate))
            .map_or(-1, |i| i as i64)
    }

    /// The slots of everybody else in play within `reach` of the person at `slot`, with any of
    /// the `any` flags (0: whoever) and none of `skip`, in table order.
    #[func]
    fn around(&self, slot: i64, reach: f64, any: i32, skip: i32) -> PackedInt32Array {
        crate::calls::hit("GSSimCrowdStep.around");
        self.slot("around", slot)
            .map(|me| around(&self.people, me, reach, any, skip))
            .unwrap_or_default()
            .into()
    }
}

impl GSSimCrowdStep {
    /// `slot` as an index into the table; an error naming `method` when it is outside.
    fn slot(&self, method: &str, slot: i64) -> Option<usize> {
        let me = usize::try_from(slot)
            .ok()
            .filter(|&i| i < self.people.len());
        if me.is_none() {
            godot_error!(
                "GSSimCrowdStep.{method}: slot {slot} outside {} people",
                self.people.len()
            );
        }
        me
    }
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
