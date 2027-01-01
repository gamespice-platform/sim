//! `GSSimSpawnPick`: gs-spawn's scatter weights and draw and a game's site occupancy, natively
//! (`gs_sim_spawn`). Stateless; the script keeps the rng, so the draw stays the script's stream.
//! `GSSimSpawnSpread`: the walkable floor's farthest-point picks, one object per sampling.

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_spawn::{Rest, Scatter, Spread};

use crate::names::{held, names, read, write};

names!(Keys {
    player_id,
    health,
    alive,
    controller,
    state,
    id,
    occupants
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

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
    pub(crate) fn scatter_field(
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

    /// The distance from each of [param sites] to the nearest of [param points], INF for none.
    #[func]
    fn nearest_to(
        &self,
        sites: PackedVector3Array,
        points: PackedVector3Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimSpawnPick.nearest_to");
        PackedFloat64Array::from(gs_sim_spawn::nearest_to(&pts(&sites), &pts(&points)).as_slice())
    }

    /// The indices of the weighted [param sites] no friend stands within [param gap] of, the gap halved
    /// while that leaves none; empty when the whole pool stands.
    #[func]
    fn clear_of(
        &self,
        sites: PackedVector3Array,
        weights: PackedFloat64Array,
        friends: PackedVector3Array,
        gap: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimSpawnPick.clear_of");
        gs_sim_spawn::clear_of(&pts(&sites), weights.as_slice(), &pts(&friends), gap)
            .into_iter()
            .map(|i| i as i32)
            .collect()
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

    /// Writes on each of [param sites] (`GSSpawnSite.occupants`) how many living [param players] (Fatal Contact's, by id) but
    /// [param except] stand within [param radius] of it. Sites of one id all get the last one's count.
    #[func]
    pub(crate) fn occupy(&self, sites: AnyArray, players: AnyDictionary, except: i64, radius: f64) {
        crate::calls::hit("GSSimSpawnPick.occupy");
        KEYS.with(|k| {
            let standing: Vec<[f32; 3]> = players
                .iter_shared()
                .filter_map(|(_, p)| p.try_to::<Gd<Object>>().ok())
                .filter(|p| read::<i64>(p, &k.player_id) != except)
                .filter(|p| {
                    held::<Object>(p, &k.health).is_some_and(|h| read::<bool>(&h, &k.alive))
                })
                .filter_map(|p| {
                    let state = held::<Object>(&held::<Object>(&p, &k.controller)?, &k.state)?;
                    let at: Vector3 = crate::fps_state::read(&state, "position");
                    Some([at.x, at.y, at.z])
                })
                .collect();
            let mut sites: Vec<Gd<Object>> = sites
                .iter_shared()
                .filter_map(|s| s.try_to().ok())
                .collect();
            let at: Vec<[f32; 3]> = sites
                .iter()
                .map(|s| crate::fps_state::read::<Vector3>(s, "position"))
                .map(|v| [v.x, v.y, v.z])
                .collect();
            let counts = gs_sim_spawn::occupancy(&at, &standing, radius);
            let ids: Vec<String> = sites.iter().map(|s| s.get(&k.id).to_string()).collect();
            let by_id: HashMap<&str, i32> = ids
                .iter()
                .map(String::as_str)
                .zip(counts.iter().copied())
                .collect();
            for (site, id) in sites.iter_mut().zip(&ids) {
                write(site, &k.occupants, by_id[id.as_str()].max(0));
            }
        });
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpawnSpread {
    spread: Spread,
}

#[godot_api]
impl GSSimSpawnSpread {
    /// Starts a sampling of [param spots], kept away from the sites in [param existing].
    #[func]
    fn open(&mut self, spots: PackedVector3Array, existing: PackedVector3Array) {
        crate::calls::hit("GSSimSpawnSpread.open");
        self.spread = Spread::new(pts(&spots), &pts(&existing));
    }

    /// The first spot furthest from every site, or -1 when none is further than the root of [param gap_sq].
    #[func]
    fn farthest(&self, gap_sq: f64) -> i64 {
        crate::calls::hit("GSSimSpawnSpread.farthest");
        self.spread.farthest(gap_sq).map_or(-1, |i| i as i64)
    }

    /// A site now stands on spot [param index].
    #[func]
    fn take(&mut self, index: i64) {
        crate::calls::hit("GSSimSpawnSpread.take");
        if let Ok(i) = usize::try_from(index) {
            self.spread.take(i);
        }
    }

    /// Spot [param index] cannot hold a site.
    #[func]
    fn refuse(&mut self, index: i64) {
        crate::calls::hit("GSSimSpawnSpread.refuse");
        if let Ok(i) = usize::try_from(index) {
            self.spread.refuse(i);
        }
    }
}
