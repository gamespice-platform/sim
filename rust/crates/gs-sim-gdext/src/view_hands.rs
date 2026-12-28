//! `GSSimViewHands`: where a frame puts a drawn weapon's hands (fc-weapons' `AwViewModel._place_hands`). It keeps
//! nothing: the script sends its fields and stores the answer.

use godot::prelude::*;
use gs_sim_hold::view_hands::{Input, number, point, stow_weight, stowed};

use crate::world_hold::{gt, gv, v3, xf};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewHands {}

#[godot_api]
impl GSSimViewHands {
    /// Fifteen values: grip, fore, their axes in the animated node's space, the same four in the arms' space, the hands
    /// frame's transform and the arms' (null when unused), the bolt hand's forward and up, `cycle_grip`, `bolt_w` and
    /// `keep_eased`. The layouts are `gs_sim_hold::view_hands`'s `flag`, `number` and `point`; empty when one is short.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn place(
        &self,
        flags: i64,
        numbers: PackedFloat64Array,
        points: PackedVector3Array,
        view: Transform3D,
        animated: Transform3D,
        aim: Transform3D,
        holder: Transform3D,
        weapon: Transform3D,
        weapon_global: Transform3D,
        carry: Transform3D,
    ) -> VarArray {
        crate::calls::hit("GSSimViewHands.place");
        let Some(numbers) = numbers.as_slice().first_chunk::<{ number::COUNT }>() else {
            return VarArray::new();
        };
        let Some(points) = points.as_slice().first_chunk::<{ point::COUNT }>() else {
            return VarArray::new();
        };
        let placed = Input {
            flags,
            numbers,
            points: &points.map(v3),
            view: xf(view),
            animated: xf(animated),
            aim: xf(aim),
            holder: xf(holder),
            weapon: xf(weapon),
            weapon_global: xf(weapon_global),
            carry: xf(carry),
        }
        .place();
        let (hands, reach) = (placed.hands, placed.reach);
        let transform = |x: Option<_>| x.map_or(Variant::nil(), |x| gt(x).to_variant());
        [
            gv(hands.grip).to_variant(),
            gv(hands.fore).to_variant(),
            gv(hands.grip_axis).to_variant(),
            gv(hands.fore_axis).to_variant(),
            gv(reach.grip).to_variant(),
            gv(reach.fore).to_variant(),
            gv(reach.grip_axis).to_variant(),
            gv(reach.fore_axis).to_variant(),
            transform(placed.frame),
            transform(placed.arms),
            gv(placed.bolt_forward).to_variant(),
            gv(placed.bolt_up).to_variant(),
            placed.cycle_grip.to_variant(),
            placed.bolt_w.to_variant(),
            placed.keep_eased.to_variant(),
        ]
        .into_iter()
        .collect()
    }

    /// How much of the common stow a gun `deploy` of the way up shows.
    #[func]
    fn stow_weight(&self, deploy: f64) -> f64 {
        crate::calls::hit("GSSimViewHands.stow_weight");
        stow_weight(deploy)
    }

    /// The animated node's transform `w` of the way to the common stow, `below` being the aim, holder and model under it.
    #[func]
    fn stowed(&self, animated: Transform3D, below: Transform3D, w: f64) -> Transform3D {
        crate::calls::hit("GSSimViewHands.stowed");
        gt(stowed(&xf(animated), &xf(below), w))
    }
}
