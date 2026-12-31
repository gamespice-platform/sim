//! `GSSimModernFlight`: the short flights of zz-modern-weapons' effects (a spent case, a dropped magazine, a tracer).
//! Each answer is a callable for a tween's `tween_method`, so a frame of a flight runs no script.

use godot::classes::Node3D;
use godot::prelude::*;

/// Where something let go at `from` is after `t` seconds: it stops moving sideways at `land` and never sinks below `floor`.
fn fallen(from: Vector3, velocity: Vector3, pull: f32, floor: f32, land: f32, t: f32) -> Vector3 {
    let mut at = from + velocity * t.min(land) + Vector3::DOWN * pull * t * t;
    at.y = at.y.max(floor);
    at
}

/// The middle and the length of a streak of `length` whose head has flown `share` of `dist`.
fn streak(dist: f32, length: f32, share: f32) -> (f32, f32) {
    let head = dist * share;
    let tail = (head - length).max(0.0);
    ((head + tail) * 0.5, (head - tail).max(0.01))
}

/// The tween's value, its only argument.
fn value(args: &[&Variant]) -> f32 {
    args.first()
        .and_then(|t| t.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0) as f32
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimModernFlight {}

#[godot_api]
impl GSSimModernFlight {
    #[func]
    fn magazine(
        parent: Gd<Node>,
        from: Vector3,
        size: Vector3,
        velocity: Vector3,
        floor: f64,
        look: Option<Gd<godot::classes::Mesh>>,
    ) -> Option<Gd<Node3D>> {
        super::magazine::drop(parent, from, size, velocity, floor, look, false)
    }
    #[func]
    fn magazine_local(
        parent: Gd<Node3D>,
        from: Vector3,
        size: Vector3,
        grow: f64,
    ) -> Option<Gd<Node3D>> {
        super::magazine::drop(
            parent.upcast(),
            from,
            size * grow as f32,
            Vector3::new(0.05, -0.9, 0.),
            f64::NEG_INFINITY,
            None,
            true,
        )
    }
    #[func]
    fn magazine_insert(
        parent: Gd<Node3D>,
        well: Vector3,
        rise: f64,
        size: Vector3,
        look: Option<Gd<godot::classes::Mesh>>,
    ) -> Option<Gd<Node3D>> {
        super::magazine::insert(parent, well, rise, size, look)
    }
    #[func]
    fn magazine_prop(
        size: Vector3,
        look: Option<Gd<godot::classes::Mesh>>,
    ) -> Gd<godot::classes::MeshInstance3D> {
        super::magazine::prop(size, look)
    }

    #[func]
    fn flash(
        muzzle: Gd<Node3D>,
        size: f64,
        id: StringName,
        first: bool,
        quiet: bool,
        aimed: bool,
    ) -> Option<Gd<Node3D>> {
        super::effects::flash(muzzle, size, id, first, quiet, aimed)
    }
    #[func]
    fn shell(world: Gd<Node>, from: Vector3, right: Vector3, size: f64) -> Option<Gd<Node3D>> {
        super::effects::shell(world, from, right, size)
    }
    #[func]
    fn tracer(world: Gd<Node>, from: Vector3, to: Vector3) -> Option<Gd<Node3D>> {
        super::effects::tracer(world, from, to)
    }
    #[func]
    fn impact(world: Gd<Node>, point: Vector3, normal: Vector3) -> Option<Gd<Node3D>> {
        super::effects::impact(world, point, normal)
    }

    /// Moves `node` (in its parent's space, or the world's when it is top level) from `from` at `velocity`, falling
    /// `pull` times the seconds squared, down to `floor`; the callable takes the seconds since it was let go.
    #[func]
    pub(super) fn fall(
        node: Gd<Node3D>,
        from: Vector3,
        velocity: Vector3,
        pull: f64,
        floor: f64,
    ) -> Callable {
        crate::calls::hit("GSSimModernFlight.fall");
        let id = node.instance_id();
        let (pull, floor) = (pull as f32, floor as f32);
        let land = if floor.is_finite() {
            ((from.y - floor).max(0.0) / pull).sqrt()
        } else {
            f32::INFINITY
        };
        Callable::from_fn("GSSimModernFlight.fall", move |args: &[&Variant]| {
            if let Ok(mut node) = Gd::<Node3D>::try_from_instance_id(id) {
                node.set_position(fallen(from, velocity, pull, floor, land, value(args)));
            }
        })
    }

    /// Flies the unit box `node` (top level, turned to `look`, its length along its own z) from `from` along `look`'s -z as
    /// a streak of `length` metres; the callable takes the share of `dist` its head has flown.
    #[func]
    pub(super) fn streak(
        node: Gd<Node3D>,
        look: Basis,
        from: Vector3,
        dist: f64,
        length: f64,
    ) -> Callable {
        crate::calls::hit("GSSimModernFlight.streak");
        let id = node.instance_id();
        let (dist, length) = (dist as f32, length as f32);
        let along = -look.col_c();
        Callable::from_fn("GSSimModernFlight.streak", move |args: &[&Variant]| {
            if let Ok(mut node) = Gd::<Node3D>::try_from_instance_id(id) {
                let (middle, long) = streak(dist, length, value(args));
                let basis = look * Basis::from_scale(Vector3::new(1.0, 1.0, long));
                node.set_transform(Transform3D::new(basis, from + along * middle));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{fallen, streak};
    use godot::builtin::Vector3;

    #[test]
    fn a_magazine_rests_on_the_floor() {
        let from = Vector3::new(0.0, 1.0, 0.0);
        let at = fallen(from, Vector3::new(1.0, 0.0, 0.0), 4.9, 0.0, 0.45, 1.2);
        assert_eq!(at, Vector3::new(0.45, 0.0, 0.0));
    }

    #[test]
    fn a_streak_grows_out_of_the_muzzle() {
        assert_eq!(streak(10.0, 2.0, 0.1), (0.5, 1.0));
        assert_eq!(streak(10.0, 2.0, 1.0), (9.0, 2.0));
    }
}
