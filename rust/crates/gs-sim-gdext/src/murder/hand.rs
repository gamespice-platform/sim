//! `GSSimMurderHand`: what the player holds in first person, every drawn frame: the arms under the eye and the weapon's
//! place, with the jab of a blow. The script only builds the weapon when it changes.

use crate::names::{held, names, read};
use godot::classes::{Node3D, Time};
use godot::prelude::*;

names!(Keys {
    arms,
    attacks,
    alive,
    controller,
    has_gun,
    health,
    state,
    sway = "_sway",
    tick,
    weapon_drawn,
    weapon_id,
});

/// Where the weapon rests, off the camera.
const REST: Vector3 = Vector3::new(0.08, -0.27, -0.42);
/// Metres a blow pushes it forward, and for how many seconds.
const JAB: f64 = 0.05;
const JAB_SECONDS: f64 = 0.18;

fn seconds() -> f64 {
    Time::singleton().get_ticks_msec() as f64 / 1000.0
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimMurderHand {
    k: Keys,
    #[init(val = -10.0)]
    swung_at: f64,
    swings_seen: i64,
}

impl GSSimMurderHand {
    fn holding(&self, player: &Gd<Object>) -> GString {
        let k = &self.k;
        let alive = held::<Object>(player, &k.health).is_none_or(|health| read(&health, &k.alive));
        if !alive {
            GString::new()
        } else if read::<bool>(player, &k.has_gun) {
            GString::from("gun")
        } else if read::<bool>(player, &k.weapon_drawn) {
            GString::from(&read::<StringName>(player, &k.weapon_id))
        } else {
            GString::new()
        }
    }

    /// The pivot follows the eye by yaw only: under the pitch the arms would swing with the look.
    fn turn(
        &self,
        holder: &mut Gd<Node3D>,
        eye: Vector3,
        yaw: f32,
        speed: f64,
        delta: f64,
    ) -> Vector3 {
        let Some(mut arms) = held::<Object>(holder, &self.k.arms) else {
            return Vector3::ZERO;
        };
        holder.set_global_position(eye);
        holder.set_global_rotation(Vector3::new(0.0, yaw, 0.0));
        arms.call(&self.k.tick, &[speed.to_variant(), delta.to_variant()]);
        read(&arms, &self.k.sway)
    }
}

#[godot_api]
impl GSSimMurderHand {
    /// One frame of [param player]'s own hand. Returns what it holds: "" (also unless [param own_eye]), "gun" or a
    /// weapon id. When that is not [param shown], nothing is placed: the caller builds the weapon and calls again.
    /// [param model] is the drawn weapon, [param holder] the `mm_view_arms.gd` node; both may be null.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frame(
        &mut self,
        camera: Gd<Node3D>,
        player: Gd<Object>,
        own_eye: bool,
        shown: GString,
        model: Option<Gd<Node3D>>,
        holder: Option<Gd<Node3D>>,
        delta: f64,
    ) -> GString {
        crate::calls::hit("GSSimMurderHand.frame");
        let what = if own_eye {
            self.holding(&player)
        } else {
            GString::new()
        };
        if what != shown {
            return what;
        }
        let mut sway = Vector3::ZERO;
        if let Some(mut holder) = holder {
            let velocity: Vector3 = held::<Object>(&player, &self.k.controller)
                .and_then(|controller| held::<Object>(&controller, &self.k.state))
                .map_or(Vector3::ZERO, |state| {
                    crate::fps_state::read(&state, "velocity")
                });
            let speed = f64::from(Vector2::new(velocity.x, velocity.z).length());
            let yaw = camera.get_global_rotation().y;
            sway = self.turn(&mut holder, camera.get_global_position(), yaw, speed, delta);
        }
        if let Some(mut model) = model {
            let now = seconds();
            let jab = (1.0 - (now - self.swung_at) / JAB_SECONDS).max(0.0) * JAB;
            model.set_position(REST + Vector3::new(0.0, 0.0, -jab as f32) + sway);
            let attacks: i64 = read(&player, &self.k.attacks);
            if attacks != self.swings_seen {
                self.swings_seen = attacks;
                self.swung_at = now;
            }
        }
        what
    }

    /// Only the arms, for a lab without a player: puts [param holder] under [param eye] and returns their sway.
    #[func]
    fn follow(
        &self,
        mut holder: Gd<Node3D>,
        eye: Vector3,
        yaw: f64,
        speed: f64,
        delta: f64,
    ) -> Vector3 {
        crate::calls::hit("GSSimMurderHand.follow");
        self.turn(&mut holder, eye, yaw as f32, speed, delta)
    }
}
