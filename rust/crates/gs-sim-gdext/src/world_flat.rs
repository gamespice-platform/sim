//! [`GSSimWorld`]'s walls on a map that is only a floor and boxes.

use godot::prelude::*;
use gs_sim_world::{FlatWalls, Surface};

use crate::world::GSSimWorld;
use crate::world_walls::surface;

#[godot_api(secondary)]
impl GSSimWorld {
    /// A floor and boxes as the walls, `GSTraceFlat`'s answers exactly. [param boxes] is a position and a size per box;
    /// [param surfaces] has five numbers a row, `[material, resistance, ricochet, sheet, pane]`: the floor's row first,
    /// then one per box. [param floor_y] of negative infinity is no floor. Replaces the space or mirror held, as [method
    /// set_space] and [method set_walls] replace this; false, with nothing changed, when the rows do not fit the boxes.
    #[func]
    pub(crate) fn set_flat_walls(
        &mut self,
        boxes: PackedVector3Array,
        surfaces: PackedFloat64Array,
        floor_y: f64,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_flat_walls");
        let (boxes, odd) = boxes.as_slice().as_chunks::<2>();
        let (rows, rest) = surfaces.as_slice().as_chunks::<5>();
        let Some((plain, rows)) = rows.split_first() else {
            return false;
        };
        if !odd.is_empty() || !rest.is_empty() || rows.len() != boxes.len() {
            return false;
        }
        let boxes = boxes.iter().map(|b| b.map(|v| [v.x, v.y, v.z])).collect();
        let made: Vec<Surface> = rows.iter().map(surface).collect();
        self.walls
            .set_flat(FlatWalls::new(boxes, made, floor_y, surface(plain)));
        true
    }
}
