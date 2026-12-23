//! `GSSimNpcDirector`: `GSNpcDirector`'s spawn point ranking and route distances ([`gs_sim_npcai::director`]).
//!
//! It holds nothing. The route is passed as the points `GSNpcDirectorFlow` was given, and script keeps
//! the sight rays, the authored sites and the spawning.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_npcai::director::{self, Route, Want};

fn vecs(points: &PackedVector3Array) -> Vec<Vec3> {
    let points = points.as_slice().iter();
    points.map(|p| Vec3::new(p.x, p.y, p.z)).collect()
}

/// The director's geometry over whole lists of points.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcDirector {}

#[godot_api]
impl GSSimNpcDirector {
    /// `flow_of` for each of [param points] along [param route].
    #[func]
    fn flows(&self, route: PackedVector3Array, points: PackedVector3Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimNpcDirector.flows");
        let route = vecs(&route);
        let route = Route::new(&route);
        vecs(&points)
            .into_iter()
            .map(|p| route.flow_of(p))
            .collect()
    }

    /// The largest flow among [param points], 0 with none.
    #[func]
    fn furthest(&self, route: PackedVector3Array, points: PackedVector3Array) -> f64 {
        crate::calls::hit("GSSimNpcDirector.furthest");
        Route::new(&vecs(&route)).furthest(vecs(&points))
    }

    /// The indices of the [param points] a spawn may use before sight is asked, best first.
    /// [param want] is the least and greatest player distance, the party's flow, the flow wanted
    /// most, and above 0 to allow points behind the party.
    #[func]
    fn rank(
        &self,
        route: PackedVector3Array,
        points: PackedVector3Array,
        players: PackedVector3Array,
        want: PackedFloat64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcDirector.rank");
        let &[min_distance, max_distance, party, ahead_of, behind] = want.as_slice() else {
            godot_error!(
                "GSSimNpcDirector.rank: want holds {} numbers, not 5",
                want.len()
            );
            return PackedInt32Array::new();
        };
        let want = Want {
            min_distance,
            max_distance,
            party,
            allow_behind: behind > 0.0,
            ahead_of,
        };
        let route = vecs(&route);
        director::rank(&Route::new(&route), &vecs(&points), &vecs(&players), &want)
            .into_iter()
            .map(|i| i as i32)
            .collect()
    }

    /// [param points] without those nearer than [param spacing] to one already kept.
    #[func]
    fn thin(&self, points: PackedVector3Array, spacing: f64) -> PackedVector3Array {
        crate::calls::hit("GSSimNpcDirector.thin");
        director::thin(&vecs(&points), spacing * spacing)
            .into_iter()
            .map(|p| Vector3::new(p.x, p.y, p.z))
            .collect()
    }
}
