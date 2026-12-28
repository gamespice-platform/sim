//! `ZzFigure.show_box` of a crate that is already built: where the box is, how far the lid is open and the deploy ring.

use godot::classes::Node3D;
use godot::prelude::*;

use super::object;

/// `ZzBoxCrate.OPEN_DEGREES`, `SET_DOWN_END` and `OPEN_START`.
const OPEN_DEGREES: f64 = 112.0;
pub(crate) const SET_DOWN_END: f64 = 0.4;
pub(crate) const OPEN_START: f64 = 0.55;

pub(crate) fn smooth(from: f64, to: f64, at: f64) -> f64 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `ZzBoxCrate.set_open`: the lid's turn.
pub(crate) fn turn_lid(lid: &mut Gd<Node3D>, open: f64) {
    let mut rotation = lid.get_rotation();
    rotation.x = (OPEN_DEGREES.to_radians() * open) as f32;
    lid.set_rotation(rotation);
}

/// `ZzBoxCrate.set_open`: the inside lights once the lid is ajar.
pub(crate) fn light_inside(glow: &mut Gd<Node3D>, open: f64) {
    glow.set_visible(open > 0.05);
}

fn node(of: &Gd<Object>, property: &str) -> Option<Gd<Node3D>> {
    object(of, property).and_then(|o| o.try_cast::<Node3D>().ok())
}

pub(super) fn pose(figure: &mut Gd<Object>, carried: i64, deploying: f64, out: bool) {
    let Some(mut pack) = node(figure, "_pack") else {
        return;
    };
    pack.set_visible(carried > 0);
    let in_hands = out && carried > 0;
    figure.set("box_in_hands", &in_hands.to_variant());

    let open = if in_hands {
        let lower = smooth(0.0, SET_DOWN_END, deploying) as f32;
        pack.set_position(
            Vector3::new(0.0, 1.05, -0.42).lerp(Vector3::new(0.0, 0.14, -0.7), lower),
        );
        pack.set_rotation_degrees(Vector3::new(-10.0, 0.0, 0.0).lerp(Vector3::ZERO, lower));
        smooth(OPEN_START, 1.0, deploying)
    } else {
        pack.set_position(Vector3::new(0.0, 1.2, 0.3));
        pack.set_rotation_degrees(Vector3::ZERO);
        0.0
    };

    if let Ok(crate_parts) = figure.get("_crate").try_to::<VarDictionary>() {
        let part = |key: &str| {
            crate_parts
                .get(key)
                .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
        };
        if let Some(mut lid) = part("lid") {
            turn_lid(&mut lid, open);
        }
        if let Some(mut glow) = part("glow") {
            light_inside(&mut glow, open);
        }
    }

    if let Some(mut ring) = node(figure, "_ring") {
        ring.set_visible(deploying > 0.0);
        // It closes in on the survivor as the box comes open.
        let size = 1.6 + (0.5 - 1.6) * deploying.clamp(0.0, 1.0);
        ring.set_scale(Vector3::ONE * size as f32);
    }
}
