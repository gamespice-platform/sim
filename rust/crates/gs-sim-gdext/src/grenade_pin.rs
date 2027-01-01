//! `GSSimGrenadePin`: a grenade's pin coming out of its fuze in the view model (fc-weapons `aw_grenade_pin.gd`). The
//! script finds the parts and says when; the parts' move is here, one call a frame.

use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::clampf;

/// Seconds from the pull until the pin is gone from the hand.
const SECONDS: f64 = 0.2;
/// How far the pin travels out of the fuze (model metres, along +Z where the ring hangs) and how far it twists.
const TRAVEL: f64 = 0.06;
const TWIST_DEGREES: f64 = 70.0;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimGrenadePin {
    /// Each part's instance id and where it rests in the fuze.
    parts: Vec<(InstanceId, Transform3D)>,
    /// Seconds since the pull; `None` with the pin in.
    since: Option<f64>,
}

#[godot_api]
impl GSSimGrenadePin {
    /// Forgets the parts of the last grenade.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimGrenadePin.clear");
        self.parts.clear();
        self.since = None;
    }

    /// Adds [param part], at [param rest] while the pin is in.
    #[func]
    fn add(&mut self, part: Gd<Node3D>, rest: Transform3D) {
        crate::calls::hit("GSSimGrenadePin.add");
        self.parts.push((part.instance_id(), rest));
    }

    /// Starts the pull, once per grenade.
    #[func]
    pub(crate) fn pull(&mut self) {
        crate::calls::hit("GSSimGrenadePin.pull");
        if self.since.is_none() && !self.parts.is_empty() {
            self.since = Some(0.0);
        }
    }

    #[func]
    fn pulled(&self) -> bool {
        crate::calls::hit("GSSimGrenadePin.pulled");
        self.since.is_some()
    }

    /// The pin back in the fuze: a fresh grenade.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimGrenadePin.reset");
        self.since = None;
        self.place(Basis::IDENTITY, Vector3::ZERO, true);
    }

    /// Shows [param model] (the grenade in hand) while [param in_hand], with a fresh pin each time it comes back, and
    /// moves the pulled pin on by [param delta] seconds. Nothing moves at rest or once the pin is gone.
    #[func]
    pub(crate) fn follow(&mut self, mut model: Gd<Node3D>, in_hand: bool, delta: f64) {
        crate::calls::hit("GSSimGrenadePin.follow");
        if model.is_visible() != in_hand {
            model.set_visible(in_hand);
            if in_hand {
                self.reset();
            }
        }
        let Some(since) = self.since.filter(|t| *t <= SECONDS) else {
            return;
        };
        let now = since + delta;
        self.since = Some(now);
        let f = clampf(now / SECONDS, 0.0, 1.0);
        let s = clampf((f - 0.4) / 0.6, 0.0, 1.0);
        let angle = TWIST_DEGREES.to_radians() * (s * s * (3.0 - 2.0 * s));
        self.place(
            Basis::from_axis_angle(Vector3::BACK, angle as f32),
            Vector3::new(0.0, 0.0, (TRAVEL * f * f) as f32),
            now < SECONDS,
        );
    }
}

impl GSSimGrenadePin {
    pub(crate) fn bind_model(&mut self, model: Option<Gd<Node3D>>) {
        self.clear();
        let Some(model) = model else { return };
        for name in ["pin", "pin_leg_a", "pin_leg_b", "pin_eye", "pull_ring"] {
            let Some(mut node) = model
                .find_child_ex(name)
                .owned(false)
                .done()
                .and_then(|node| node.try_cast::<Node3D>().ok())
            else {
                continue;
            };
            if !node.has_meta("pin_rest") {
                let pin_rest = node.get_transform().to_variant();
                node.set_meta("pin_rest", &pin_rest);
            }
            self.add(node.clone(), node.get_meta("pin_rest").to());
        }
        self.reset();
    }
    fn place(&self, twist: Basis, out: Vector3, visible: bool) {
        for (id, rest) in &self.parts {
            // A part freed with its model is skipped.
            let Ok(mut part) = Gd::<Node3D>::try_from_instance_id(*id) else {
                continue;
            };
            part.set_transform(Transform3D::new(twist * rest.basis, rest.origin + out));
            part.set_visible(visible);
        }
    }
}
