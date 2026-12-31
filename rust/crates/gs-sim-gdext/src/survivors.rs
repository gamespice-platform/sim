//! `GSSimSurvivors` and `GSSimWaterBoxes`: a tick's team as a table and the map's water, for the questions a co-op
//! server asks per puddle, projectile, stand-in and zombie (`gs_sim_survivors`). The caller reads its players once
//! and hands rows over, so a game's own `feet()` or `is_alive()` stays the rule.

use godot::prelude::*;
use gs_sim_survivors::{Areas, Ask, Line, Picks, Team, Vec3, WaterBoxes, nearest_first};

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn points(from: &PackedVector3Array) -> Vec<Vec3> {
    from.as_slice().iter().map(|v| v3(*v)).collect()
}

fn rows(from: Vec<i32>) -> PackedInt32Array {
    PackedInt32Array::from(from.as_slice())
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSurvivors {
    team: Team,
    picks: Picks,
    areas: Areas,
}

#[godot_api]
impl GSSimSurvivors {
    /// Replaces the team: a row per player, its [param feet] and its [param flags] (1 alive, 2 up, 4 pinned, 8 watching).
    #[func]
    fn load(&mut self, feet: PackedVector3Array, flags: PackedByteArray) {
        crate::calls::hit("GSSimSurvivors.load");
        self.team
            .load(feet.as_slice().iter().map(|v| v3(*v)), flags.as_slice());
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimSurvivors.count");
        self.team.len() as i64
    }

    /// The rows alive and in the map within [param radius] (horizontal) of [param at] and [param vertical] up or down.
    #[func]
    fn within(&self, at: Vector3, radius: f64, vertical: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimSurvivors.within");
        rows(self.team.within(v3(at), radius, vertical))
    }

    /// The rows alive and in the map whose middle is within [param radius] of the segment, in order.
    #[func]
    fn near_segment(&self, from: Vector3, to: Vector3, radius: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimSurvivors.near_segment");
        rows(self.team.near_segment(v3(from), v3(to), radius))
    }

    /// How many up and not pinned are nearer [param at] than [param mine], leaving out two rows (-1 for none).
    #[func]
    fn closer(&self, at: Vector3, mine: f64, skip_a: i64, skip_b: i64) -> i64 {
        crate::calls::hit("GSSimSurvivors.closer");
        self.team.closer(v3(at), mine, skip_a, skip_b)
    }

    /// The row up and in the map, not [param me], with the least [param health] fraction plus 0.002 a metre; -1 for none.
    #[func]
    fn weakest(&self, feet: Vector3, me: i64, health: PackedFloat64Array) -> i64 {
        crate::calls::hit("GSSimSurvivors.weakest");
        self.team.weakest(v3(feet), me, health.as_slice())
    }

    /// The friends of row [param me] a shot from [param eye] at [param at] may meet, as `row, bits` pairs in order: 1 in
    /// the way for certain (the last pair), 2 in the way if [param eye] sees them, 4 their hitboxes have to be tested.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn on_line(
        &self,
        eye: Vector3,
        at: Vector3,
        me: i64,
        clearance: f64,
        flies: f64,
        far_cone: f64,
        cone: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimSurvivors.on_line");
        let line = Line {
            eye: v3(eye),
            at: v3(at),
            clearance,
            flies,
            far_cone,
            cone,
        };
        rows(self.team.on_line(&line, me))
    }

    /// Replaces the pickups (a row each) and the feet of the humans whose space they may lie in.
    #[func]
    fn load_picks(
        &mut self,
        ids: PackedInt64Array,
        at: PackedVector3Array,
        price: PackedInt64Array,
        humans: PackedVector3Array,
    ) {
        crate::calls::hit("GSSimSurvivors.load_picks");
        self.picks.load(
            ids.as_slice(),
            points(&at),
            price.as_slice(),
            points(&humans),
        );
    }

    /// The pickup ids a stand-in has to ask its own rules about, in order: within [param reach] (or [param kept]), not
    /// [param ignore] nor within 6.5 m of [param ignore_at], out of every human's space, for no more than [param points].
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn picks(
        &self,
        feet: Vector3,
        reach: f64,
        kept: i64,
        ignore: i64,
        ignore_at: Vector3,
        seat: f64,
        points: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimSurvivors.picks");
        let ask = Ask {
            feet: v3(feet),
            reach,
            kept,
            ignore,
            ignore_at: v3(ignore_at),
            seat,
            points,
        };
        PackedInt64Array::from(self.picks.candidates(&ask).as_slice())
    }

    /// Replaces the puddles that hurt.
    #[func]
    fn load_areas(&mut self, at: PackedVector3Array, radius: PackedFloat64Array) {
        crate::calls::hit("GSSimSurvivors.load_areas");
        self.areas
            .load(at.as_slice().iter().map(|v| v3(*v)), radius.as_slice());
    }

    /// The first puddle whose radius and half a metre more reaches [param feet], or -1.
    #[func]
    fn area_at(&self, feet: Vector3) -> i64 {
        crate::calls::hit("GSSimSurvivors.area_at");
        self.areas.first(v3(feet))
    }

    /// The indices of the [param at] from [param least] to [param most] away from [param from], nearest first.
    #[func]
    fn nearest_first(
        &self,
        at: PackedVector3Array,
        from: Vector3,
        least: f64,
        most: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimSurvivors.nearest_first");
        rows(nearest_first(&points(&at), v3(from), least, most))
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWaterBoxes {
    water: WaterBoxes,
}

#[godot_api]
impl GSSimWaterBoxes {
    /// Replaces the water.
    #[func]
    pub(crate) fn load(&mut self, boxes: Array<Aabb>) {
        crate::calls::hit("GSSimWaterBoxes.load");
        self.water
            .load(boxes.iter_shared().map(|b| (v3(b.position), v3(b.size))));
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimWaterBoxes.count");
        self.water.len() as i64
    }

    /// 3 with [param eye] under water, 2 with the point [param waist] over [param feet], 1 with the ankles, else 0.
    #[func]
    pub(crate) fn level(&self, feet: Vector3, eye: Vector3, waist: f64) -> i64 {
        crate::calls::hit("GSSimWaterBoxes.level");
        self.water.level(v3(feet), v3(eye), waist) as i64
    }

    /// 2 where the water is a metre deep over [param feet], 1 over the ankles, 0 dry.
    #[func]
    pub(crate) fn depth(&self, feet: Vector3) -> i64 {
        crate::calls::hit("GSSimWaterBoxes.depth");
        self.water.depth(v3(feet))
    }
}
