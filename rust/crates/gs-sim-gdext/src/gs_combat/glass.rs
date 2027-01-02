//! gs-map's one-way glass as a hitscan sees it: which layers a ray from here tests.

use godot::prelude::*;

use crate::stock::Stock;

static GLASS: Stock = Stock::new("gs_map_glass_sight.gd", &["shot_mask", "from_inside"]);
const SHOT_MASK: u32 = 1;
const FROM_INSIDE: u32 = 1 << 1;

/// The mask of a ray from [param from]; a glass rule with a `shot_mask` of its own is asked.
pub(crate) fn mask_of(glass: &Gd<Object>, from: Vector3, mask: u32) -> u32 {
    let layer = glass
        .get("glass_mask")
        .try_to_relaxed::<u32>()
        .unwrap_or_default();
    if layer == 0 {
        return mask;
    }
    if !GLASS.extends(glass) || GLASS.own(glass) & SHOT_MASK != 0 {
        return glass
            .clone()
            .call("shot_mask", vslice![from, mask])
            .try_to()
            .unwrap_or(mask);
    }
    stock(glass, from, mask, layer)
}

fn stock(glass: &Gd<Object>, from: Vector3, mask: u32, layer: u32) -> u32 {
    if glass.get("block_shots").booleanize() && inside(glass, from) {
        return mask | layer;
    }
    let walls = glass
        .get("world_mask")
        .try_to_relaxed::<u32>()
        .unwrap_or_default();
    mask & !(layer & !walls)
}

fn inside(glass: &Gd<Object>, from: Vector3) -> bool {
    if GLASS.own(glass) & FROM_INSIDE != 0 {
        return glass
            .clone()
            .call("from_inside", vslice![from])
            .booleanize();
    }
    let centre = glass.get("centre").try_to::<Vector3>().unwrap_or_default();
    f64::from(from.distance_to(centre)) < crate::game_frame::num(glass, "radius")
}

/// `GSMapGlassSight`'s own answer, for its script callers and for a subclass calling `super`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapGlass {}

#[godot_api]
impl GSSimMapGlass {
    #[func]
    fn shot_mask(glass: Gd<Object>, from: Vector3, mask: i64) -> i64 {
        crate::calls::hit("GSSimMapGlass.shot_mask");
        let layer = glass
            .get("glass_mask")
            .try_to_relaxed::<u32>()
            .unwrap_or_default();
        i64::from(stock(&glass, from, mask as u32, layer))
    }
}
