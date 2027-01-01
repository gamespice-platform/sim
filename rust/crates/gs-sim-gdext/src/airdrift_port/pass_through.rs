//! Runners pass through each other unless gs-team's block rules say otherwise.
use godot::prelude::*;

/// The `pair_fn` of a build without block rules: no pair stops.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
struct GSSimAirdriftPassThrough {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimAirdriftPassThrough {
    #[func]
    fn blocks(&self, _a: Variant, _b: Variant) -> bool {
        crate::calls::hit("GSSimAirdriftPassThrough.blocks");
        false
    }
}
