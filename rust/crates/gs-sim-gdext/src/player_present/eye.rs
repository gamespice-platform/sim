//! `GSSimEyeRig`: the camera on this client's own eyes every drawn frame, turned as its player looks and placed between
//! the last two ticks (Hide and Seek, Deathrun, Buses from Hell, Don't Look at Me).

use godot::classes::Node3D;
use godot::prelude::*;

use super::crowd;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimEyeRig {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimEyeRig {
    /// Turns `rig` as `player`'s controller looks plus `punch` (pitch, yaw in degrees: the recoil), and unless `moves` is
    /// false (a player carried by something else) puts it `height` above the player's feet. Returns the ground speed.
    #[func]
    pub(crate) fn place(
        &self,
        player: Gd<Object>,
        rig: Gd<Node3D>,
        height: f64,
        punch: Vector2,
        moves: bool,
    ) -> f64 {
        crate::calls::hit("GSSimEyeRig.place");
        let mut rig = rig;
        let Some(controller) = super::controller(&player) else {
            return 0.0;
        };
        let Some(state) = super::state(&controller) else {
            return 0.0;
        };
        let m = super::moving(&state);
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        {
            let pitch = m.pitch.to_radians() + f64::from(punch.x).to_radians();
            let yaw = m.yaw.to_radians() + f64::from(punch.y).to_radians();
            rig.set_rotation(Vector3::new(pitch as f32, yaw as f32, 0.0));
            if moves {
                let feet = crowd::drawn(&player, Some(&controller), false);
                rig.set_global_position(feet + Vector3::new(0.0, height as f32, 0.0));
            }
        }
        f64::from(Vector2::new(m.velocity.x, m.velocity.z).length())
    }
}
