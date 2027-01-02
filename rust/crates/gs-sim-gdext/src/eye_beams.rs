//! `GSSimEyeBeams`: everybody's flashlight beam, once a frame, for the clients whose players carry it at the eye: Fatal
//! Contact (its `view` node, along the weapon command) and Playlot (the motor's eye, along the motor's look).

use crate::names::{held, names, read};
use crate::player_beams::{CrowdKeys, present};
use crate::zz_survivor::aim;
use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

names!(Keys {
    flashlight,
    downed,
    health,
    alive,
    view,
    controller,
    motor,
    tunables,
    state,
    stand_height,
    crouch_height,
    radius,
    command = "_command",
    yaw,
    pitch,
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimEyeBeams {
    k: Keys,
    crowd: CrowdKeys,
}

impl GSSimEyeBeams {
    fn state(&self, player: &Gd<Object>) -> Option<Gd<Object>> {
        held::<Object>(&held::<Object>(player, &self.k.controller)?, &self.k.state)
    }

    /// `FcPlayer.muzzle_position` and `aim_direction`.
    fn commanded(&self, player: &Gd<Object>, eye_height: f32) -> Option<(Vector3, Vector3)> {
        let k = &self.k;
        let origin = match held::<Node3D>(player, &k.view).filter(|view| view.is_inside_tree()) {
            Some(view) => view.get_global_position(),
            None => {
                let state = self.state(player)?;
                crate::fps_state::read::<Vector3>(&state, "position")
                    + Vector3::new(0.0, eye_height, 0.0)
            }
        };
        let command = held::<Object>(player, &k.command)?;
        let yaw = read::<f64>(&command, &k.yaw).to_radians();
        let pitch = read::<f64>(&command, &k.pitch).to_radians();
        let along = Vector3::new(
            (-yaw.sin() * pitch.cos()) as f32,
            pitch.sin() as f32,
            (-yaw.cos() * pitch.cos()) as f32,
        );
        Some((origin, along))
    }

    /// `GSFpsMotor.eye_position` and `aim_for`.
    fn moved(&self, player: &Gd<Object>) -> Option<(Vector3, Vector3)> {
        let k = &self.k;
        let state = self.state(player)?;
        let motor = held::<Object>(&held::<Object>(player, &k.controller)?, &k.motor)?;
        let tunables = held::<Object>(&motor, &k.tunables)?;
        let of = |name| read::<f64>(&tunables, name);
        let stand = of(&k.stand_height);
        let crouch = crate::fps_state::read::<f64>(&state, "crouch_fraction").clamp(0.0, 1.0);
        let height = stand + (of(&k.crouch_height) - stand) * crouch;
        let up = (height - of(&k.radius) * 0.5) as f32;
        let origin =
            crate::fps_state::read::<Vector3>(&state, "position") + Vector3::new(0.0, up, 0.0);
        Some((origin, aim(player)?))
    }
}

#[godot_api]
impl GSSimEyeBeams {
    /// One frame of [param crowd] (a `GSFlashlightCrowd`): every living player in [param players] but [param own] whose
    /// flashlight is on, at their `view` node, or [param eye_height] over their feet without one, along their command.
    #[func]
    fn place_commanded(
        &self,
        players: AnyDictionary,
        own: Option<Gd<Object>>,
        eye_height: f64,
        mut crowd: Gd<Object>,
    ) {
        crate::calls::hit("GSSimEyeBeams.place_commanded");
        let k = &self.k;
        present(
            &self.crowd,
            &mut crowd,
            &players,
            |player| {
                Some(player) != own.as_ref()
                    && read::<bool>(player, &k.flashlight)
                    && held::<Object>(player, &k.health)
                        .is_some_and(|health| read::<bool>(&health, &k.alive))
            },
            |player| self.commanded(player, eye_height as f32),
        );
    }

    /// One frame of [param crowd]: every player in [param players] who is up and has their flashlight on, at their
    /// motor's eye. [param own] is the player whose eye the camera is, unlit here; null when it is nobody's. Nobody is
    /// lit unless [param allowed].
    #[func]
    pub(crate) fn place_moved(
        &self,
        players: AnyDictionary,
        own: Option<Gd<Object>>,
        allowed: bool,
        mut crowd: Gd<Object>,
    ) {
        crate::calls::hit("GSSimEyeBeams.place_moved");
        let k = &self.k;
        present(
            &self.crowd,
            &mut crowd,
            &players,
            |player| {
                allowed
                    && Some(player) != own.as_ref()
                    && read::<bool>(player, &k.flashlight)
                    && !read::<bool>(player, &k.downed)
            },
            |player| self.moved(player),
        );
    }
}
