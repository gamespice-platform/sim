//! gs-npc `GSNpcNavPieces.of`: which piece of an `AStar3D`'s graph each point is in, read off the search and
//! labelled here ([`joined_pieces`]). Once a search build, on whichever thread builds it.

use godot::classes::AStar3D;
use godot::prelude::*;

use gs_sim_navbuild::graph::{joined_pieces, Adjacency};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavLabels {}

#[godot_api]
impl GSSimNavLabels {
    /// Points 0 to [param count] - 1 of [param astar]: the least index of each one's piece, its connections read
    /// both ways; -1 a missing or disabled point.
    #[func]
    fn of(&self, mut astar: Gd<AStar3D>, count: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimNavLabels.of");
        let count = count.max(0);
        let enabled: Vec<bool> = (0..count)
            .map(|i| astar.has_point(i) && !astar.is_point_disabled(i))
            .collect();
        let mut starts = Vec::with_capacity(enabled.len() + 1);
        let mut targets = Vec::new();
        starts.push(0);

        for (i, on) in enabled.iter().enumerate() {
            if *on {
                for &next in astar.get_point_connections(i as i64).as_slice() {
                    if (0..count).contains(&next) {
                        targets.push(next as u32);
                    }
                }
            }
            starts.push(targets.len() as u32);
        }

        PackedInt32Array::from(joined_pieces(&Adjacency { starts, targets }, &enabled).as_slice())
    }
}
