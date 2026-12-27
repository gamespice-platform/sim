//! `GSSimStompPairs`: the bodies each falling player could land on, for a game's stomp rule, in
//! one call for the tick's fallers (`gs_sim_crowd::stomp`; game-hide-n-seek and
//! game-murder-mystery). The rule itself (`GSStomp.find`) stays the game's: it is handed only
//! these, instead of everybody for every faller.

use godot::prelude::*;
use gs_sim_math::Vec3;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimStompPairs {}

#[godot_api]
impl GSSimStompPairs {
    /// `feet` and `heights` of everybody a faller may land on or be; `fallers` are slots into
    /// them. For each faller in turn: how many it could land on, then their slots. `reach` is the
    /// two radii together, `tolerance` how far feet may be off the head. Empty (and an error)
    /// when `feet` and `heights` differ in length.
    #[func]
    fn under(
        &self,
        feet: PackedVector3Array,
        heights: PackedFloat64Array,
        fallers: PackedInt32Array,
        reach: f64,
        tolerance: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimStompPairs.under");
        if feet.len() != heights.len() {
            godot_error!(
                "GSSimStompPairs.under: {} feet, {} heights",
                feet.len(),
                heights.len()
            );
            return PackedInt32Array::new();
        }
        let feet: Vec<Vec3> = feet
            .as_slice()
            .iter()
            .map(|p| Vec3::new(p.x, p.y, p.z))
            .collect();
        gs_sim_crowd::stomp::under(
            &feet,
            heights.as_slice(),
            fallers.as_slice(),
            reach,
            tolerance,
        )
        .into()
    }
}
