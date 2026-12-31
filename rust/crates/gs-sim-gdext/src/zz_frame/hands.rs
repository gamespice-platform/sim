use super::{GSSimZzFrame, Node3D, Time};
use crate::stock::Stock;
use godot::prelude::*;

static DEFIB: Stock = Stock::new("zz_defib_hands.gd", &["present"]);
static BOX: Stock = Stock::new("zz_box_hands.gd", &["present"]);
static ARMS: Stock = Stock::new("zee_view_arms.gd", &["reach"]);

pub(super) fn defib(hands: &mut Gd<Node3D>, out: bool, charge: f64, delta: f64) {
    if !DEFIB.extends(hands) || DEFIB.own(hands) != 0 {
        hands.call("present", vslice![out, charge, delta]);
        return;
    }
    present_defib(hands, out, charge, delta);
}

fn present_defib(hands: &mut Gd<Node3D>, out: bool, charge: f64, delta: f64) {
    hands.set_visible(out);
    if !out {
        hands.set("_raise", &0.0f64.to_variant());
        return;
    }
    if hands.get("_model").is_nil() {
        hands.call("_build", &[]);
    }
    let Ok(mut model) = hands.get("_model").try_to::<Gd<Node3D>>() else {
        return;
    };
    let raised = (hands.get("_raise").to::<f64>() + delta / 0.25).min(1.);
    hands.set("_raise", &raised.to_variant());
    let rise = raised * raised * (3. - 2. * raised);
    let shake = (charge * 0.006 * (Time::singleton().get_ticks_msec() as f64 * 0.06).sin()) as f32;
    let position = Vector3::new(shake, -0.34 - 0.4 * (1. - rise) as f32 + shake, -0.55);
    model.set_position(position);
    model.set_rotation_degrees(Vector3::new(-18., 180., 0.));
    let Ok(mut arms) = hands.get("_arms").try_to::<Gd<Node3D>>() else {
        return;
    };
    let basis = model.get_basis();
    let right = position + basis * Vector3::new(0.17, 0.08, 0.);
    let left = position + basis * Vector3::new(-0.17, 0.08, 0.);
    let pose = StringName::from("rifle");
    #[cfg(feature = "world_hold")]
    if ARMS.extends(&arms) && ARMS.own(&arms) == 0 {
        crate::zee_weapons::arms::GSSimZeeArms::reach(
            arms,
            right,
            left,
            pose,
            Vector3::UP,
            Vector3::UP,
            0.04,
        );
        return;
    }
    arms.call(
        "reach",
        vslice![right, left, pose, Vector3::UP, Vector3::UP, 0.04f64],
    );
}

pub(super) fn crate_pose(
    hands: &mut Gd<Node3D>,
    out: bool,
    use_part: f64,
    colour: Variant,
    delta: f64,
) {
    if !BOX.extends(hands) || BOX.own(hands) != 0 {
        hands.call("present", vslice![out, use_part, colour, delta]);
        return;
    }
    if out
        && (hands.get("_crate").to::<VarDictionary>().is_empty() || hands.get("_colour") != colour)
    {
        hands.call("_rebuild", std::slice::from_ref(&colour));
    }
    if let Ok(mut pose) = hands
        .get("_pose")
        .try_to::<Gd<crate::zz_client_fx::box_hands::GSSimZzBoxHands>>()
    {
        pose.bind_mut().present(hands.clone(), out, use_part, delta);
    }
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn present_defib(mut hands: Gd<Node3D>, out: bool, charge: f64, delta: f64) {
        present_defib(&mut hands, out, charge, delta);
    }
}
