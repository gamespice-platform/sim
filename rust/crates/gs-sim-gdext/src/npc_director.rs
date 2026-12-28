//! `GSSimNpcDirector`: `GSNpcDirector`'s spawn point ranking and route distances ([`gs_sim_npcai::director`]).
//!
//! It holds nothing. The route is passed as the points `GSNpcDirectorFlow` was given, and an authored
//! site as a row of columns. It casts the sight rays itself; script keeps the rules and the spawning.

use godot::builtin::VarArray;
use godot::classes::{PhysicsRayQueryParameters3D, World3D};
use godot::prelude::*;

use crate::names::{held, names, read};
use gs_sim_math::Vec3;
use gs_sim_npcai::director::{self, Route, Sight, Site, Want};

fn vecs(points: &PackedVector3Array) -> Vec<Vec3> {
    let points = points.as_slice().iter();
    points.map(|p| Vec3::new(p.x, p.y, p.z)).collect()
}

names! {
    Keys {
        npcs = "_npcs", owner_id, target_id, instance_id, alive, node, director
    }
}

impl GSSimNpcDirector {
    /// The director's own living NPCs that chase nobody: their ids and where they stand.
    fn resting(&self, spawner: &Gd<Object>) -> (Vec<i64>, Vec<Vector3>) {
        let keys = &self.keys;
        let npcs = crate::any_dict::element(&spawner.get(&keys.npcs));
        let mut ids = Vec::new();
        let mut places = Vec::new();
        for (_, npc) in npcs.iter_shared() {
            let Ok(npc) = npc.try_to::<Gd<Object>>() else {
                continue;
            };
            if !read::<bool>(&npc, &keys.alive)
                || read::<StringName>(&npc, &keys.owner_id) != keys.director
                || !read::<StringName>(&npc, &keys.target_id).is_empty()
            {
                continue;
            }
            ids.push(read::<i64>(&npc, &keys.instance_id));
            places.push(place_of(&npc, keys));
        }
        (ids, places)
    }
}

const EYES: Vector3 = Vector3::new(0.0, 1.6, 0.0);

/// Whether anybody standing at `players` has a clear line to somebody standing at `point`.
/// False without a world to ask.
fn seen(world: Option<&Gd<World3D>>, players: &[Vector3], point: Vector3) -> bool {
    let Some(mut space) = world.and_then(|w| w.clone().get_direct_space_state()) else {
        return false;
    };
    players.iter().any(|&eye| {
        PhysicsRayQueryParameters3D::create(eye + EYES, point + EYES)
            .is_some_and(|ray| space.intersect_ray(&ray).is_empty())
    })
}

/// The sites' columns, [allowed (bytes), least, most (doubles), sight (0 any, 1 hidden, 2 visible), weight].
fn sites_of(columns: &VarArray) -> Option<Vec<Site>> {
    if columns.is_empty() {
        return Some(Vec::new());
    }
    let numbers = |i: usize| columns.get(i)?.try_to::<PackedFloat64Array>().ok();
    let allowed = columns.get(0)?.try_to::<PackedByteArray>().ok()?;
    let (least, most, weight) = (numbers(1)?, numbers(2)?, numbers(4)?);
    let sight = columns.get(3)?.try_to::<PackedByteArray>().ok()?;
    let row = |i: usize| {
        Some(Site {
            allowed: allowed.get(i)? != 0,
            min_distance: least.get(i)?,
            max_distance: most.get(i)?,
            sight: match sight.get(i)? {
                0 => Sight::Any,
                2 => Sight::Visible,
                _ => Sight::Hidden,
            },
            weight: weight.get(i)?,
        })
    };
    (0..allowed.len()).map(row).collect()
}

/// Where an NPC of gs-npc's is, in the plane gs-npc measures in.
fn place_of(npc: &Gd<Object>, keys: &Keys) -> Vector3 {
    let Some(node) = held::<Node>(npc, &keys.node) else {
        return Vector3::ZERO;
    };
    match node.try_cast::<Node3D>() {
        Ok(body) => body.get_global_position(),
        Err(node) => node.try_cast::<Node2D>().map_or(Vector3::ZERO, |body| {
            let at = body.get_global_position();
            Vector3::new(at.x, 0.0, at.y)
        }),
    }
}

/// The director's geometry over whole lists of points.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcDirector {
    keys: Keys,
}

#[godot_api]
impl GSSimNpcDirector {
    /// The point to spawn at, or -1: `rank` with the level's sites, then sight from every player down the
    /// list until one passes. `want` is `rank`'s five and whether a point must be out of sight; `sites` is
    /// `sites_of`'s columns, or empty.
    #[func]
    fn choose(
        &self,
        route: PackedVector3Array,
        points: PackedVector3Array,
        players: PackedVector3Array,
        want: PackedFloat64Array,
        sites: VarArray,
        world: Option<Gd<World3D>>,
    ) -> i64 {
        crate::calls::hit("GSSimNpcDirector.choose");
        let &[min_distance, max_distance, party, ahead_of, behind, hidden] = want.as_slice() else {
            godot_error!(
                "GSSimNpcDirector.choose: want holds {} numbers, not 6",
                want.len()
            );
            return -1;
        };
        let Some(sites) = sites_of(&sites) else {
            godot_error!("GSSimNpcDirector.choose: the sites' columns do not fit");
            return -1;
        };
        let want = Want {
            min_distance,
            max_distance,
            party,
            allow_behind: behind > 0.0,
            ahead_of,
        };
        let route = vecs(&route);
        let route = Route::new(&route);
        let spots = points.as_slice();
        let eyes = players.as_slice();
        let passes = |&i: &usize| {
            let sight = sites.get(i).map_or(Sight::Any, |s| s.sight);
            match sight {
                Sight::Any => hidden <= 0.0 || !seen(world.as_ref(), eyes, spots[i]),
                Sight::Hidden => !seen(world.as_ref(), eyes, spots[i]),
                Sight::Visible => seen(world.as_ref(), eyes, spots[i]),
            }
        };
        director::rank(&route, &vecs(&points), &vecs(&players), &want, &sites)
            .into_iter()
            .find(passes)
            .map_or(-1, |i| i as i64)
    }

    /// Whether any player has a clear line to `point`, eye to eye.
    #[func]
    fn sees(
        &self,
        world: Option<Gd<World3D>>,
        players: PackedVector3Array,
        point: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimNpcDirector.sees");
        seen(world.as_ref(), players.as_slice(), point)
    }

    /// The director's own living NPCs that chase nobody, as [ids, positions].
    #[func]
    fn idle(&self, spawner: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimNpcDirector.idle");
        let (ids, places) = self.resting(&spawner);
        let ids = PackedInt64Array::from(ids);
        let places = PackedVector3Array::from(places);
        varray![&ids, &places]
    }

    /// The ids of [method idle]'s NPCs whose flow along [param route] is below [param behind_of].
    #[func]
    fn left_behind(
        &self,
        spawner: Gd<Object>,
        route: PackedVector3Array,
        behind_of: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimNpcDirector.left_behind");
        let (ids, places) = self.resting(&spawner);
        let points = vecs(&route);
        let route = Route::new(&points);
        let behind = |p: &Vector3| route.flow_of(Vec3::new(p.x, p.y, p.z)) < behind_of;
        let kept = ids.into_iter().zip(places).filter(|(_, p)| behind(p));
        kept.map(|(id, _)| id).collect()
    }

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
        director::rank(
            &Route::new(&route),
            &vecs(&points),
            &vecs(&players),
            &want,
            &[],
        )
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
