//! `GSSimHungerLevel`: an eating game's questions about its level, its food and who sees what, away from the tick.
//!
//! The rocks are x, y, radius and are given with every question, so there is nothing to keep in step with the
//! script's layout. Each answer is the script's own, to the bit; `gs_sim_hunger`'s `rocks` and `scatter` are the maths.

use crate::hunger::{bounds, v2, vector};
use godot::builtin::math::ApproxEq;
use godot::builtin::{AnyArray, VarArray};
use godot::classes::{Node2D, RenderingServer};
use godot::prelude::*;
use gs_sim_hunger::crumbs;
use gs_sim_hunger::rocks::{self, Rock};
use gs_sim_hunger::scatter::{Scatter, in_view, tier};
use gs_sim_hunger::{Rules, V2};

/// `HungryField.FOOD_ID_BASE` up to `FRUIT_ID_BASE`: the grid ids that are crumbs.
const FOOD_IDS: std::ops::Range<i64> = 1_000_000..2_000_000;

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

    /// [method blocked_many] for the slots `ids` of a `HungryField`, which are crumbs, fruit or item drops: `sizes` is
    /// a fruit's radius, an item's, then each crumb tier's. Any other id answers 0.
    #[func]
    pub(crate) fn slots_blocked(
        &mut self,
        field: Gd<Object>,
        ids: AnyArray,
        sizes: PackedFloat64Array,
        cutoffs: PackedFloat64Array,
        blocks: PackedVector3Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimHungerLevel.slots_blocked");
        fill(&mut self.rocks, &blocks);
        let kinds =
            ["food", "fruit", "items"].map(|name| crate::hunger_canvas::scatter(&field, name));
        let (sizes, cutoffs) = (sizes.as_slice(), cutoffs.as_slice());
        let size = |at: usize| sizes.get(at).copied().unwrap_or(0.0);
        let out: Vec<u8> = ids
            .iter_shared()
            .map(|id| {
                let id = id.try_to_relaxed::<i64>().unwrap_or(0);
                let kind = id / FOOD_IDS.start - 1;
                let index = id % FOOD_IDS.start;
                let Some(Some(slots)) = usize::try_from(kind).ok().and_then(|k| kinds.get(k))
                else {
                    return 0;
                };
                let radius = match kind {
                    0 => size(2 + tier(slots.variant(index), cutoffs)),
                    1 => size(0),
                    _ => size(1),
                };
                u8::from(rocks::blocked(slots.position(index), radius, &self.rocks))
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

    /// How deep a circle at `at` stays in the rocks once they and the arena have pushed it.
    #[func]
    fn wedged_depth(
        &mut self,
        at: Vector2,
        radius: f64,
        arena: Rect2,
        blocks: PackedVector3Array,
    ) -> f64 {
        crate::calls::hit("GSSimHungerLevel.wedged_depth");
        fill(&mut self.rocks, &blocks);
        gs_sim_hunger::rocks::wedged_depth(v2(at), radius, bounds(arena), &self.rocks)
    }

    /// `HungryWorld._mass_that_fits` for a piece at `at`, by the mass rules' base radius and exponent.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn mass_that_fits(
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

    /// `HungryField.refill`: each of its three scatters places up to its budget, and the grid ids placed are noted as
    /// added (or no longer removed). Answers those ids.
    #[func]
    pub(crate) fn refill(&self, field: Gd<Object>) -> PackedInt64Array {
        crate::calls::hit("GSSimHungerLevel.refill");
        let mut out: Vec<i64> = Vec::new();
        for (name, base) in [
            ("food", 1_000_000_i64),
            ("fruit", 2_000_000),
            ("items", 3_000_000),
        ] {
            let Ok(mut scatter) = field.get(name).try_to::<Gd<Object>>() else {
                continue;
            };
            let int =
                |s: &Gd<Object>, n: &str| s.get(n).try_to_relaxed::<i64>().unwrap_or_default();
            let Ok(mut alive) = scatter.get("_alive").try_to::<VarDictionary>() else {
                continue;
            };
            let missing = int(&scatter, "target_count") - alive.len() as i64;
            if missing <= 0 {
                continue;
            }
            let budget = int(&scatter, "refill_budget");
            let count = if budget <= 0 {
                missing
            } else {
                missing.min(budget)
            };
            let first = int(&scatter, "_next_index");
            for index in first..first + count {
                alive.set(index, true);
                out.push(base + index);
            }
            let placed = int(&scatter, "_placed") + count;
            scatter.set("_next_index", &(first + count).to_variant());
            scatter.set("_placed", &placed.to_variant());
            scatter.set("_sorted_dirty", &true.to_variant());
        }
        if !out.is_empty() {
            let added = field.get("_added").try_to::<VarDictionary>();
            let removed = field.get("_removed").try_to::<VarDictionary>();
            if let (Ok(mut added), Ok(mut removed)) = (added, removed) {
                for &id in &out {
                    if removed.remove(id).is_none() {
                        added.set(id, true);
                    }
                }
            }
        }
        PackedInt64Array::from(&out[..])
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

    /// Draws the food among the grid ids `ids` on the canvas item `item` as one batch, by tier: `radii` and `colours`
    /// hold one entry a step of `cutoffs`. For a `_draw`, in place of a `draw_circle` a crumb.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_scatter(
        &self,
        item: Rid,
        ids: PackedInt64Array,
        seed: i64,
        area: Rect2,
        margin: f64,
        cutoffs: PackedFloat64Array,
        radii: PackedFloat64Array,
        colours: PackedColorArray,
    ) {
        crate::calls::hit("GSSimHungerLevel.draw_scatter");
        let field = Scatter::new(seed, v2(area.position), v2(area.size), margin);
        let slots: Vec<i64> = ids
            .as_slice()
            .iter()
            .filter(|id| FOOD_IDS.contains(id))
            .map(|id| id - FOOD_IDS.start)
            .collect();
        let tints: Vec<[f32; 4]> = colours
            .as_slice()
            .iter()
            .map(|c| [c.r, c.g, c.b, c.a])
            .collect();
        let discs = crumbs::discs(&field, &slots, cutoffs.as_slice(), radii.as_slice(), &tints);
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

    /// Pushes every body out of the rocks and back inside `arena`, `radii` in step with `bodies`. A body that is
    /// clear already is not written.
    #[func]
    fn keep_clear(
        &mut self,
        bodies: AnyArray,
        radii: PackedFloat64Array,
        arena: Rect2,
        blocks: PackedVector3Array,
    ) {
        crate::calls::hit("GSSimHungerLevel.keep_clear");
        fill(&mut self.rocks, &blocks);
        let arena = bounds(arena);
        for (body, &radius) in bodies.iter_shared().zip(radii.as_slice()) {
            let Ok(mut body) = body.try_to::<Gd<Node2D>>() else {
                continue;
            };
            let at = body.get_global_position();
            let clear = vector(rocks::nearest_clear(v2(at), radius, arena, &self.rocks));
            if !clear.approx_eq(&at) {
                body.set_global_position(clear);
            }
        }
    }
}
