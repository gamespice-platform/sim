//! `GSSimNpcAiRing`: the place of one waiter in the ring round its target ([`gs_sim_npcai::ring`]).
//!
//! It holds nothing: `GSNpcAiTactics.ring_place` asks it.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_npcai::ring;

/// The ring share-out of GameSpice NPC AI's `surround`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiRing {}

#[godot_api]
impl GSSimNpcAiRing {
    /// The point the waiter [param mine] of [param positions] (-1 for none) walks at, round [param center].
    /// [param shape] is tactics, radius, step and lead; INF for a shape that is not those four.
    #[func]
    fn place(
        &self,
        center: Vector3,
        positions: PackedVector3Array,
        mine: i64,
        here: Vector3,
        facing: Vector3,
        shape: PackedFloat64Array,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcAiRing.place");
        let _none = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let &[tactics, radius, step, lead] = shape.as_slice() else {
            return Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        };
        let vec = |v: Vector3| Vec3::new(v.x, v.y, v.z);
        let ask = ring::Ask {
            center: vec(center),
            here: vec(here),
            facing: vec(facing),
            tactics,
            radius,
            step,
            lead,
        };
        let ring: Vec<Vec3> = positions.as_slice().iter().map(|&p| vec(p)).collect();
        let at = ring::place(&ask, &ring, usize::try_from(mine).ok());
        Vector3::new(at.x, at.y, at.z)
    }
}
