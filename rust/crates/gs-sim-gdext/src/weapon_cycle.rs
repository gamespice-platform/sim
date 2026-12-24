//! `GSSimWeaponCycle`: a shot's cycle on a drawn weapon (fc-weapons' `AwViewModel` cycle steps). It keeps nothing.

use godot::prelude::*;
use gs_sim_hold::weapon_cycle::{Part, Style, canted, settled, stroke};

use crate::world_hold::{gt, gv, v3, xf};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponCycle {}

#[godot_api]
impl GSSimWeaponCycle {
    /// `[back, lift (-1: with the part), cant, the stroke's fraction]` at [param f] of a cycle. [param style] is
    /// 0 bolt, 1 pump, 2 slide, 3 a bolt that lifts; [param worked] when the firing hand works the handle.
    #[func]
    fn stroke(style: i64, worked: bool, f: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimWeaponCycle.stroke");
        let s = stroke(Style::from_index(style), worked, f);
        PackedFloat64Array::from([s.back, s.lift, s.cant, s.at])
    }

    /// Draws [param part] [param back] and [param lift] of the way from [param rest], and returns how far a hand on it
    /// goes in [param holder]'s space. [param points]: slide axis, turn pivot, hold point.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn draw_part(
        mut part: Gd<Node3D>,
        holder: Gd<Node3D>,
        rest: Transform3D,
        points: PackedVector3Array,
        travel: f64,
        lift_degrees: f64,
        back: f64,
        lift: f64,
    ) -> Vector3 {
        crate::calls::hit("GSSimWeaponCycle.draw_part");
        let &[axis, pivot, hold] = points.as_slice() else {
            return Vector3::ZERO;
        };
        let shape = Part {
            rest: xf(rest),
            axis: v3(axis),
            pivot: v3(pivot),
            hold: v3(hold),
            travel,
            lift_deg: lift_degrees,
        };
        let (back, lift) = settled(back, lift);
        let moved = shape.moved(back, lift);
        part.set_transform(gt(moved));
        let Some(parent) = part.get_parent_node_3d() else {
            return Vector3::ZERO;
        };
        let world = xf(parent.get_global_transform()).basis_xform(shape.shift(&moved));
        let held = xf(holder.get_global_transform())
            .affine_inverse()
            .basis_xform(world);
        gv(xf(holder.get_transform()).basis_xform(held))
    }

    /// [param aim] turned about [param about] and brought toward the eye by [param amount] of the cycle's cant.
    #[func]
    fn cant(pump: bool, amount: f64, about: Vector3, aim: Transform3D) -> Transform3D {
        crate::calls::hit("GSSimWeaponCycle.cant");
        gt(canted(pump, amount, v3(about), &xf(aim)))
    }
}
