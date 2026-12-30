//! `GSSimWeaponCycle`: a shot's cycle on a drawn weapon (fc-weapons' `AwViewModel` cycle steps). It keeps nothing.

use godot::prelude::*;
use gs_sim_hold::weapon_cycle::{Part, Style, canted, cue, settled, stroke};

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

    /// `[back, lift (-1: with the part), cant (-1: this stroke has none), sound due (0 or 1; -1: none)]` at [param f] of
    /// a weapon's cycle. [param style] is `bolt`, `pump` or `slide`, [param lift_degrees] how far its handle turns up,
    /// [param worked] when the firing hand works the handle, [param heard] how many of the two sounds were sent.
    #[func]
    pub(crate) fn work(
        style: StringName,
        lift_degrees: f64,
        worked: bool,
        f: f64,
        heard: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimWeaponCycle.work");
        let named = style.to_string();
        let run = match named.as_str() {
            "slide" => Style::Slide,
            _ if lift_degrees != 0.0 => Style::Lifted,
            "pump" => Style::Pump,
            _ => Style::Bolt,
        };
        let s = stroke(run, worked, f);
        let cants = matches!(run, Style::Lifted | Style::Pump);
        // A pump whose handle also turns up is still heard as a pump.
        let sounds = match named.as_str() {
            "pump" => Some(Style::Pump),
            "bolt" => Some(Style::Bolt),
            _ => None,
        };
        let due = sounds.and_then(|style| cue(style, heard, f, s.at));
        PackedFloat64Array::from([
            s.back,
            s.lift,
            if cants { s.cant } else { -1.0 },
            due.map_or(-1.0, |i| i as f64),
        ])
    }

    /// The part called [param name] in [param weapon]: [param kept] while it still is that part.
    #[func]
    pub(crate) fn worked_part(
        weapon: Gd<Node3D>,
        kept: Option<Gd<Node3D>>,
        name: StringName,
    ) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimWeaponCycle.worked_part");
        if let Some(kept) = kept
            && kept.get_name() == name
            && weapon.is_ancestor_of(&kept)
        {
            return Some(kept);
        }
        weapon
            .find_child_ex(&GString::from(&name))
            .owned(false)
            .done()?
            .try_cast::<Node3D>()
            .ok()
    }

    /// Draws [param part] [param back] and [param lift] of the way from [param rest], and returns how far a hand on it
    /// goes in [param holder]'s space. [param points]: slide axis, turn pivot, hold point.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_part(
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
    pub(crate) fn cant(pump: bool, amount: f64, about: Vector3, aim: Transform3D) -> Transform3D {
        crate::calls::hit("GSSimWeaponCycle.cant");
        gt(canted(pump, amount, v3(about), &xf(aim)))
    }
}
