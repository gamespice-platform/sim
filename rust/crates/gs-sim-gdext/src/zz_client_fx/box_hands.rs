//! `ZzBoxHands.present` of a crate that is already built: lifted into view, set down and opened, the arms on its sides.

use godot::classes::Node3D;
use godot::prelude::*;

use crate::zz_present::box_pose::{OPEN_START, SET_DOWN_END, light_inside, smooth, turn_lid};

/// Seconds the crate takes to come up when taken out.
const RAISE_SECONDS: f64 = 0.3;
const HOLD: Vector3 = Vector3::new(0.0, -0.30, -0.58);
const DOWN: Vector3 = Vector3::new(0.0, -0.66, -0.80);
const HOLD_TILT: Vector3 = Vector3::new(-14.0, 0.0, 0.0);
const DOWN_TILT: Vector3 = Vector3::new(-3.0, 0.0, 0.0);
/// How far a hand is out from the crate's side and towards the eye, and the thickness it closes on.
const OUT: f64 = 0.01;
const TOWARDS: f32 = 0.02;
const GRIP_RADIUS: f64 = 0.04;

struct Held {
    root: Gd<Node3D>,
    lid: Gd<Node3D>,
    glow: Gd<Node3D>,
    arms: Option<Gd<Node3D>>,
    /// The arms' own native reach (`ZeeViewArms._x_arms`).
    reach: Option<Gd<Object>>,
    half: f64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzBoxHands {
    held: Option<Held>,
    raise: f64,
}

#[godot_api]
impl GSSimZzBoxHands {
    /// The crate just built, `half` its width from the middle to a side, and the arms on it when they were built.
    #[func]
    pub(crate) fn hold(
        &mut self,
        root: Gd<Node3D>,
        lid: Gd<Node3D>,
        glow: Gd<Node3D>,
        arms: Option<Gd<Node3D>>,
        half: f64,
    ) {
        crate::calls::hit("GSSimZzBoxHands.hold");
        let reach = arms
            .as_ref()
            .and_then(|arms| super::object(arms.get("_x_arms")));
        self.held = Some(Held {
            root,
            lid,
            glow,
            arms,
            reach,
            half,
        });
    }

    /// One frame: `hands` shown while `out`, the crate posed for `deploying` (0..1, 0 when not deploying).
    #[func]
    pub(crate) fn present(&mut self, mut hands: Gd<Node3D>, out: bool, deploying: f64, delta: f64) {
        crate::calls::hit("GSSimZzBoxHands.present");
        hands.set_visible(out);
        if !out {
            self.raise = 0.0;
            return;
        }
        let Some(held) = self.held.as_mut() else {
            return;
        };
        if !held.root.is_instance_valid() {
            self.held = None;
            return;
        }

        self.raise = (self.raise + delta / RAISE_SECONDS).min(1.0);
        let lower = smooth(0.0, SET_DOWN_END, deploying) as f32;
        let left = 1.0 - smooth(0.0, 1.0, self.raise);
        let rise = Vector3::new(0.0, (-0.45 * left) as f32, (0.1 * left) as f32);
        held.root.set_position(HOLD.lerp(DOWN, lower) + rise);
        held.root
            .set_rotation_degrees(HOLD_TILT.lerp(DOWN_TILT, lower));

        let open = smooth(OPEN_START, 1.0, deploying);
        turn_lid(&mut held.lid, open);
        light_inside(&mut held.glow, open);

        held.grip();
    }
}

impl Held {
    /// A hand on each side of the crate, the forearm up it: the same axis for both.
    fn grip(&mut self) {
        let (Some(arms), Some(reach)) = (self.arms.as_ref(), self.reach.as_mut()) else {
            return;
        };
        if !arms.is_instance_valid() {
            return;
        }
        let at = self.root.get_transform();
        let side =
            |x: f64| (at.origin + at.basis * Vector3::new(x as f32, 0.0, TOWARDS)).to_variant();
        let up = Vector3::UP.to_variant();
        let right = side(self.half + OUT);
        let left = side(-self.half - OUT);
        let pose = StringName::from("rifle").to_variant();
        #[cfg(feature = "world_hold")]
        if reach
            .clone()
            .try_cast::<crate::zee_weapons::arms::GSSimZeeArms>()
            .is_ok()
        {
            crate::zee_weapons::arms::GSSimZeeArms::reach(
                arms.clone(),
                right.to(),
                left.to(),
                pose.to(),
                Vector3::UP,
                Vector3::UP,
                GRIP_RADIUS,
            );
            return;
        }
        reach.call(
            "reach",
            &[
                arms.to_variant(),
                right,
                left,
                pose,
                up.clone(),
                up,
                GRIP_RADIUS.to_variant(),
            ],
        );
    }
}
