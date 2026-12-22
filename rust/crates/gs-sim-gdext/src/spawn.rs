//! `GSSimSpawnPick`: gs-spawn's scatter weights and draw and a game's site occupancy, natively
//! (`gs_sim_spawn`). Stateless; the script keeps the rng, so the draw stays the script's stream.

use godot::prelude::*;
use gs_sim_spawn::{Rest, Scatter};

fn pts(a: &PackedVector3Array) -> Vec<[f32; 3]> {
    a.as_slice().iter().map(|v| [v.x, v.y, v.z]).collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpawnPick {}

#[godot_api]
impl GSSimSpawnPick {
    /// `GSSpawnScoring.pick_scatter`'s weights for [param sites] (their own weights in
    /// [param weights]), damped near [param recent] picks and [param enemies]; one more value at
    /// the end is the sum. All zero falls back to the sites' own weights, as the script does.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn scatter_weights(
        &self,
        sites: PackedVector3Array,
        weights: PackedFloat64Array,
        recent: PackedVector3Array,
        enemies: PackedVector3Array,
        min_gap: f64,
        radius: f64,
        enemy_radius: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimSpawnPick.scatter_weights");
        let rules = Scatter {
            min_gap,
            radius,
            enemy_radius,
        };
        let out = gs_sim_spawn::scatter_weights(
            &rules,
            &pts(&sites),
            weights.as_slice(),
            &pts(&recent),
            &pts(&enemies),
        );
        PackedFloat64Array::from(out.as_slice())
    }

    /// The site index [param roll] (`rng.randf() * sum`) lands on in [method scatter_weights]'s
    /// output, or -1 for no sites.
    #[func]
    fn draw(&self, weights: PackedFloat64Array, roll: f64) -> i64 {
        crate::calls::hit("GSSimSpawnPick.draw");
        if weights.len() < 2 {
            return -1;
        }
        gs_sim_spawn::draw(weights.as_slice(), roll) as i64
    }

    /// What `GSSpawnScoring.pick_scatter` draws from: a weight per site, then their sum, then the gap it
    /// was loosened to (-1 when it was not). [param used] is each site's last used tick; [param rules] is
    /// min gap, radius, enemy radius, rest seconds, rest floor.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn scatter_field(
        &self,
        sites: PackedVector3Array,
        weights: PackedFloat64Array,
        used: PackedInt64Array,
        recent: PackedVector3Array,
        enemies: PackedVector3Array,
        rules: PackedFloat64Array,
        tick: i64,
        tick_rate: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimSpawnPick.scatter_field");
        let &[min_gap, radius, enemy_radius, sec, floor] = rules.as_slice() else {
            return PackedFloat64Array::new();
        };
        let out = gs_sim_spawn::scatter_field(
            &Scatter {
                min_gap,
                radius,
                enemy_radius,
            },
            &Rest {
                sec,
                floor,
                tick,
                tick_rate,
            },
            &pts(&sites),
            weights.as_slice(),
            used.as_slice(),
            &pts(&recent),
            &pts(&enemies),
        );
        PackedFloat64Array::from(out.as_slice())
    }

    /// The index [param roll] lands on in [param weights] (no trailing sum), or -1 when none weighs anything.
    #[func]
    fn draw_site(&self, weights: PackedFloat64Array, roll: f64) -> i64 {
        crate::calls::hit("GSSimSpawnPick.draw_site");
        gs_sim_spawn::draw_site(weights.as_slice(), roll)
    }

    /// How many of [param players] stand within [param radius] of each of [param sites].
    #[func]
    fn occupancy(
        &self,
        sites: PackedVector3Array,
        players: PackedVector3Array,
        radius: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimSpawnPick.occupancy");
        let out = gs_sim_spawn::occupancy(&pts(&sites), &pts(&players), radius);
        PackedInt32Array::from(out.as_slice())
    }
}
