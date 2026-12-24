//! `GSSimNpcAiRing`: the place of one waiter in the ring round its target ([`gs_sim_npcai::ring`]).
//!
//! It holds nothing: `GSNpcAiTactics.ring_place` asks it and runs its own script for an INF.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_npcai::ring;

/// The ring share-out of GameSpice NPC AI's `surround`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiRing {}

#[godot_api]
impl GSSimNpcAiRing {
    /// The point the waiter [param mine] of [param positions] walks at, round [param center]; INF when
    /// script must settle it (no such waiter, a NaN, or two waiters on one bearing).
    /// [param shape] is tactics, radius, step and lead.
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
        let none = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let (&[tactics, radius, step, lead], Ok(mine)) = (shape.as_slice(), usize::try_from(mine))
        else {
            return none;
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
        match ring::place(&ask, &ring, mine) {
            Some(at) => Vector3::new(at.x, at.y, at.z),
            None => none,
        }
    }
}
