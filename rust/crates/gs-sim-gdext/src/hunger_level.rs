//! `GSSimHungerLevel`: an eating game's questions about its level, its food and who sees what, away from the tick.
//!
//! The rocks are x, y, radius and are given with every question, so there is nothing to keep in step with the
//! script's layout. Each answer is the script's own, to the bit; `gs_sim_hunger`'s `rocks` and `scatter` are the maths.

use crate::hunger::{bounds, v2, vector};
use godot::builtin::VarArray;
use godot::classes::RenderingServer;
use godot::prelude::*;
use gs_sim_hunger::crumbs;
use gs_sim_hunger::rocks::{self, Rock};
use gs_sim_hunger::scatter::{Scatter, in_view, tier};
use gs_sim_hunger::{Rules, V2, clampf};

/// The questions. Holds only a buffer.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHungerLevel {
    rocks: Vec<Rock>,
}

pub(crate) fn fill(rocks: &mut Vec<Rock>, blocks: &PackedVector3Array) {
    rocks.clear();
    rocks.extend(blocks.as_slice().iter().map(|r| (V2::new(r.x, r.y), r.z)));
}

#[godot_api]
impl GSSimHungerLevel {
    /// `HungryLayout.blocked` for every point: 1 where a disc of its radius overlaps a rock. A point without a radius
    /// is asked as a point.
    #[func]
    fn blocked_many(
        &mut self,
        at: PackedVector2Array,
        radii: PackedFloat64Array,
        blocks: PackedVector3Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimHungerLevel.blocked_many");
        fill(&mut self.rocks, &blocks);
        let radii = radii.as_slice();
        let out: Vec<u8> = at
            .as_slice()
            .iter()
            .enumerate()
            .map(|(i, &at)| {
                let radius = radii.get(i).copied().unwrap_or(0.0);
                u8::from(rocks::blocked(v2(at), radius, &self.rocks))
            })
            .collect();
        PackedByteArray::from(&out[..])
    }

    /// `HungryLayout.nearest_clear`.
    #[func]
    fn nearest_clear(
        &mut self,
        at: Vector2,
        radius: f64,
        arena: Rect2,
        blocks: PackedVector3Array,
    ) -> Vector2 {
        crate::calls::hit("GSSimHungerLevel.nearest_clear");
        fill(&mut self.rocks, &blocks);
        vector(rocks::nearest_clear(
            v2(at),
            radius,
            bounds(arena),
            &self.rocks,
        ))
    }

    /// `HungryLayout.main_region`: columns, rows, the region's cells, how many it reached and how many are free.
    #[func]
    fn main_region(
        &mut self,
        arena: Rect2,
        radius: f64,
        cell: f64,
        blocks: PackedVector3Array,
    ) -> VarArray {
        crate::calls::hit("GSSimHungerLevel.main_region");
        fill(&mut self.rocks, &blocks);
        let region = rocks::main_region(
            v2(arena.position),
            v2(arena.size),
            radius,
            cell,
            &self.rocks,
        );
        let mut out = VarArray::new();
        out.push(&region.columns.to_variant());
        out.push(&region.rows.to_variant());
        out.push(&PackedByteArray::from(&region.seen[..]).to_variant());
        out.push(&region.reached.to_variant());
        out.push(&region.free.to_variant());
        out
    }

    /// `HungryHunters.nav_for`'s graph: the points, then the joined pairs of point indexes laid end to end.
    #[func]
    fn nav_grid(
        &mut self,
        arena: Rect2,
        clearance: f64,
        spacing: f64,
        blocks: PackedVector3Array,
    ) -> VarArray {
        crate::calls::hit("GSSimHungerLevel.nav_grid");
        fill(&mut self.rocks, &blocks);
        let (points, joins) = rocks::nav_grid(
            v2(arena.position),
            v2(arena.size),
            clearance,
            spacing,
            &self.rocks,
        );
        let points: Vec<Vector2> = points.into_iter().map(vector).collect();
        let joins: Vec<i32> = joins.into_iter().flat_map(|(a, b)| [a, b]).collect();
        let mut out = VarArray::new();
        out.push(&PackedVector2Array::from(&points[..]).to_variant());
        out.push(&PackedInt32Array::from(&joins[..]).to_variant());
        out
    }

    /// `HungryWorld._mass_that_fits` for a piece at `at`, by the mass rules' base radius and exponent.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn mass_that_fits(
        &mut self,
        at: Vector2,
        now: f64,
        wanted: f64,
        base_radius: f64,
        radius_exponent: f64,
        arena: Rect2,
        blocks: PackedVector3Array,
    ) -> f64 {
        crate::calls::hit("GSSimHungerLevel.mass_that_fits");
        fill(&mut self.rocks, &blocks);
        let rules = Rules {
            base_radius,
            radius_exponent,
            ..Rules::default()
        };
        rocks::mass_that_fits(v2(at), now, wanted, &rules, bounds(arena), &self.rocks)
    }

    /// Where the slots `indexes` of a `GS2DScatter` lie.
    #[func]
    fn scatter_positions(
        &self,
        indexes: PackedInt64Array,
        seed: i64,
        area: Rect2,
        margin: f64,
    ) -> PackedVector2Array {
        crate::calls::hit("GSSimHungerLevel.scatter_positions");
        let field = Scatter::new(seed, v2(area.position), v2(area.size), margin);
        let out: Vec<Vector2> = indexes
            .as_slice()
            .iter()
            .map(|&index| vector(field.position(index)))
            .collect();
        PackedVector2Array::from(&out[..])
    }

    /// Draws the food slots `indexes` on the canvas item `item` as one batch, by tier: `radii` and `colours`
    /// hold one entry a step of `cutoffs`. For a `_draw`, in place of a `draw_circle` a crumb.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn draw_scatter(
        &self,
        item: Rid,
        indexes: PackedInt64Array,
        seed: i64,
        area: Rect2,
        margin: f64,
        cutoffs: PackedFloat64Array,
        radii: PackedFloat64Array,
        colours: PackedColorArray,
    ) {
        crate::calls::hit("GSSimHungerLevel.draw_scatter");
        let field = Scatter::new(seed, v2(area.position), v2(area.size), margin);
        let tints: Vec<[f32; 4]> = colours
            .as_slice()
            .iter()
            .map(|c| [c.r, c.g, c.b, c.a])
            .collect();
        let discs = crumbs::discs(
            &field,
            indexes.as_slice(),
            cutoffs.as_slice(),
            radii.as_slice(),
            &tints,
        );
        if discs.points.is_empty() {
            return;
        }
        let points: PackedVector2Array = discs.points.iter().map(|&at| vector(at)).collect();
        let shades: PackedColorArray = discs
            .colours
            .iter()
            .map(|c| Color::from_rgba(c[0], c[1], c[2], c[3]))
            .collect();
        let corners = PackedInt32Array::from(&discs.indexes[..]);
        RenderingServer::singleton()
            .canvas_item_add_triangle_array(item, &corners, &points, &shades);
    }

    /// Which step of `cutoffs` each slot's variant falls in.
    #[func]
    fn scatter_tiers(
        &self,
        indexes: PackedInt64Array,
        seed: i64,
        cutoffs: PackedFloat64Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimHungerLevel.scatter_tiers");
        let field = Scatter::new(seed, V2::ZERO, V2::ZERO, 0.0);
        let out: Vec<u8> = indexes
            .as_slice()
            .iter()
            .map(|&index| tier(field.variant(index), cutoffs.as_slice()) as u8)
            .collect();
        PackedByteArray::from(&out[..])
    }

    /// Which entities a peer is sent, by index: in `view`, its own, or `always` sent. The three lists are as long as
    /// each other.
    #[func]
    fn in_view(
        &self,
        at: PackedVector2Array,
        owners: PackedInt32Array,
        always: PackedByteArray,
        view: Rect2,
        peer: i32,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimHungerLevel.in_view");
        let at: Vec<V2> = at.as_slice().iter().map(|&at| v2(at)).collect();
        let out = in_view(
            &at,
            owners.as_slice(),
            always.as_slice(),
            bounds(view),
            peer,
        );
        PackedInt32Array::from(&out[..])
    }

    /// `HungryHunters._pressure_on` for every monster at once: 1 less the nearness of the nearest hunter heavy enough
    /// to eat it, out of `reach`.
    #[func]
    fn pressures(
        &self,
        centres: PackedVector2Array,
        masses: PackedFloat64Array,
        hunters: PackedVector2Array,
        weights: PackedFloat64Array,
        ratio: f64,
        reach: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimHungerLevel.pressures");
        let out: Vec<f64> = centres
            .as_slice()
            .iter()
            .zip(masses.as_slice())
            .map(|(&here, &mass)| {
                let here = v2(here);
                let mut worst = 0.0_f64;
                for (&at, &weight) in hunters.as_slice().iter().zip(weights.as_slice()) {
                    if weight < mass * ratio {
                        continue;
                    }
                    let distance = f64::from(here.minus(v2(at)).length());
                    worst = worst.max(clampf(1.0 - distance / reach, 0.0, 1.0));
                }
                1.0 - worst
            })
            .collect();
        PackedFloat64Array::from(&out[..])
    }
}
