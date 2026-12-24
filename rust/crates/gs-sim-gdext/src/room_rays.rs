//! `GSSimRoomRays`: the rays of one step of gs-audio's `GSAudioEnclosure` (the room around the listener), in one call.
//! The sweep, its easing and the reverb stay the script's: only the distances come from here, to the bit.

use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

/// `GSAudioEnclosure.feed`'s answer for a ray that reached nothing.
const MISS: f64 = -1.0;

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimRoomRays {
    ray: Gd<PhysicsRayQueryParameters3D>,
    position: Variant,
}

#[godot_api]
impl IRefCounted for GSSimRoomRays {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            ray: PhysicsRayQueryParameters3D::new_gd(),
            position: "position".to_variant(),
        }
    }
}

#[godot_api]
impl GSSimRoomRays {
    /// `count` rays from `at` along `dirs` from `cursor` on (wrapping), `far` metres long: each one's hit distance, or -1.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn cast(
        &mut self,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        at: Vector3,
        dirs: PackedVector3Array,
        cursor: i64,
        count: i64,
        far: f64,
        mask: i64,
        exclude: Array<Rid>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimRoomRays.cast");
        let mut out = PackedFloat64Array::new();
        let dirs = dirs.as_slice();
        let Some(mut space) = space.filter(|_| !dirs.is_empty()) else {
            return out;
        };
        self.ray.set_from(at);
        self.ray.set_collision_mask(mask as u32);
        self.ray.set_exclude(&exclude);
        let mut i = cursor.max(0) as usize % dirs.len();
        for _ in 0..count {
            self.ray.set_to(at + dirs[i] * far as f32);
            i = (i + 1) % dirs.len();
            let hit = space
                .intersect_ray(&self.ray)
                .get(&self.position)
                .and_then(|p| p.try_to::<Vector3>().ok());
            out.push(hit.map_or(MISS, |p| f64::from(at.distance_to(p))));
        }
        out
    }
}
