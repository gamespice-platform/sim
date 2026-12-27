//! `GSSimSurfCache`: a surf ride cache's lookup of the nearest remembered state
//! (`gs_sim_bots::surf_cache`). gs-bot's surf pilot asks it once a simulated tick.

use godot::prelude::*;
use gs_sim_bots::Vec3;
use gs_sim_bots::surf_ahead::Moves;
use gs_sim_bots::surf_cache::SurfCache;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSurfCache {
    cache: SurfCache,
    /// Per entry, the action its ride took.
    actions: Vec<i64>,
    /// What the pilot's actions are, once it said so.
    pub(crate) moves: Option<Moves>,
}

/// Values per entry in [`GSSimSurfCache::load`], the action last.
const RIDE: usize = 7;

impl GSSimSurfCache {
    /// The action of the entry nearest a state, 0 (coast) with no entries.
    #[cfg(feature = "motor")]
    pub(crate) fn action(&self, p: Vec3, v: Vec3) -> i64 {
        let nearest = usize::try_from(self.cache.nearest(p, v));
        let action = nearest.ok().and_then(|i| self.actions.get(i));
        action.copied().unwrap_or(0)
    }
}

#[godot_api]
impl GSSimSurfCache {
    /// Files [param rides]: rows of x, y, z, vx, vy, vz, action, in metres.
    #[func]
    fn load(&mut self, rides: PackedFloat32Array) {
        crate::calls::hit("GSSimSurfCache.load");
        self.cache = SurfCache::new(rides.as_slice());
        let entries = rides.as_slice().as_chunks::<RIDE>().0;
        self.actions = entries.iter().map(|r| r[RIDE - 1] as i64).collect();
    }

    /// The pilot's actions, for `GSSimAhead` to ride with: per action the degrees of its stick off the heading (NaN for
    /// none) and whether it jumps. Actions from [param anchored_from] on are held against the course's heading; a ride
    /// slower than [param heading_speed] has that heading.
    #[func]
    fn set_moves(
        &mut self,
        turns: PackedFloat64Array,
        jumps: PackedByteArray,
        anchored_from: i64,
        heading_speed: f64,
    ) -> bool {
        crate::calls::hit("GSSimSurfCache.set_moves");
        self.moves = usize::try_from(anchored_from)
            .ok()
            .filter(|_| turns.len() == jumps.len())
            .map(|anchored_from| Moves {
                turns: turns.to_vec(),
                jumps: jumps.as_slice().iter().map(|j| *j != 0).collect(),
                anchored_from,
                heading_speed,
            });
        self.moves.is_some()
    }

    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimSurfCache.size");
        self.cache.len() as i64
    }

    /// The entry to track from: the nearest of entries [param from] up to [param end], unless [param anywhere] is
    /// nearer than that by [param ratio] (squared distances) and [param slack].
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn follow(
        &self,
        from: i64,
        end: i64,
        anywhere: i64,
        position: Vector3,
        velocity: Vector3,
        ratio: f64,
        slack: f64,
    ) -> i64 {
        crate::calls::hit("GSSimSurfCache.follow");
        let p = Vec3::new(position.x, position.y, position.z);
        let v = Vec3::new(velocity.x, velocity.y, velocity.z);
        let stretch = from.max(0) as usize..end.max(0) as usize;
        let near = self.cache.nearest_in(stretch, p, v);
        let elsewhere = usize::try_from(anywhere).map_or(f64::INFINITY, |i| self.cache.distance_squared(i, p, v));
        match near {
            Some((i, d)) if d <= ratio * elsewhere + slack => i as i64,
            _ => anywhere,
        }
    }

    /// The squared distance the lookup ranks entry [param index] by; infinite with no such entry.
    #[func]
    fn distance_squared(&self, index: i64, position: Vector3, velocity: Vector3) -> f64 {
        crate::calls::hit("GSSimSurfCache.distance_squared");
        let p = Vec3::new(position.x, position.y, position.z);
        let v = Vec3::new(velocity.x, velocity.y, velocity.z);
        usize::try_from(index).map_or(f64::INFINITY, |i| self.cache.distance_squared(i, p, v))
    }

    /// The index of the entry nearest a state, or -1 with no entries.
    #[func]
    fn nearest(&self, position: Vector3, velocity: Vector3) -> i64 {
        crate::calls::hit("GSSimSurfCache.nearest");
        let p = Vec3::new(position.x, position.y, position.z);
        let v = Vec3::new(velocity.x, velocity.y, velocity.z);
        i64::from(self.cache.nearest(p, v))
    }
}
