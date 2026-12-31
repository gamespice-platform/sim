//! zz-modern-weapons: a carried and a first-person weapon's per-frame code.

mod effects;
mod equip;
mod flight;
mod frame;
mod magazine;
mod network;
mod pose;
mod shot;
mod sound;
mod strap;
mod view;
mod world;

use godot::prelude::*;

/// Steps `from` towards `to` by at most `by`.
fn toward(from: f64, to: f64, by: f64) -> f64 {
    if (to - from).abs() <= by {
        to
    } else {
        from + (to - from).signum() * by
    }
}

/// The object a variant holds, or `None` when it is null, freed or another class.
fn alive<T: GodotClass + Inherits<Object>>(of: &Variant) -> Option<Gd<T>> {
    let id = of.object_id_unchecked()?;
    Gd::try_from_instance_id(id).ok()
}

/// A property's object, which may have been freed since it was stored.
fn live<T: GodotClass + Inherits<Object>>(
    of: &Gd<impl Inherits<Object>>,
    name: &StringName,
) -> Option<Gd<T>> {
    alive(&of.upcast_ref().get(name))
}

#[cfg(test)]
mod tests {
    use super::toward;

    #[test]
    fn toward_stops_at_its_goal() {
        assert_eq!(toward(0.0, 1.0, 0.25), 0.25);
        assert_eq!(toward(0.9, 1.0, 0.25), 1.0);
        assert_eq!(toward(1.0, 0.0, 0.25), 0.75);
    }
}
