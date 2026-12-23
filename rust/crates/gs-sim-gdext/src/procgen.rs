//! `GSSimProcgen`: the loops over every cell of a generated map (`gs_sim_procgen`). GameSpice
//! Procedural Generation asks it while a map is made; the random draws stay in script.

use godot::prelude::*;
use gs_sim_procgen::{Limits, flood, seal, smooth, walkable};

fn side(length: i64) -> usize {
    usize::try_from(length).unwrap_or(0)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimProcgen {}

#[godot_api]
impl GSSimProcgen {
    /// [param cells] after [param iterations] cave smoothing passes.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn smooth(
        &self,
        cells: PackedByteArray,
        width: i64,
        height: i64,
        iterations: i64,
        birth: i64,
        death: i64,
        solid_border: bool,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimProcgen.smooth");
        let limits = Limits {
            birth,
            death,
            solid_border,
        };
        PackedByteArray::from(smooth(
            cells.as_slice(),
            side(width),
            side(height),
            side(iterations),
            limits,
        ))
    }

    /// The walkable cells reachable four ways from ([param x], [param y]), in the order they are met.
    #[func]
    fn flood(
        &self,
        cells: PackedByteArray,
        width: i64,
        height: i64,
        x: i64,
        y: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimProcgen.flood");
        PackedInt32Array::from(flood(cells.as_slice(), side(width), side(height), x, y))
    }

    /// How many of [param cells] can be walked on.
    #[func]
    fn walkable(&self, cells: PackedByteArray) -> i64 {
        crate::calls::hit("GSSimProcgen.walkable");
        walkable(cells.as_slice()) as i64
    }

    /// [param cells] with every walkable cell not in [param reached] made solid.
    #[func]
    fn seal(&self, cells: PackedByteArray, reached: PackedInt32Array) -> PackedByteArray {
        crate::calls::hit("GSSimProcgen.seal");
        PackedByteArray::from(seal(cells.as_slice(), reached.as_slice()))
    }
}
