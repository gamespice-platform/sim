//! `GSSimSurfCache`: a surf ride cache's lookup of the nearest remembered state
//! (`gs_sim_bots::surf_cache`). gs-bot's surf pilot asks it once a simulated tick.

use godot::prelude::*;
use gs_sim_bots::Vec3;
use gs_sim_bots::surf_cache::SurfCache;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSurfCache {
    cache: SurfCache,
}

#[godot_api]
impl GSSimSurfCache {
    /// Files [param rides]: rows of x, y, z, vx, vy, vz, action, in metres.
    #[func]
    fn load(&mut self, rides: PackedFloat32Array) {
        crate::calls::hit("GSSimSurfCache.load");
        self.cache = SurfCache::new(rides.as_slice());
    }

    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimSurfCache.size");
        self.cache.len() as i64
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
