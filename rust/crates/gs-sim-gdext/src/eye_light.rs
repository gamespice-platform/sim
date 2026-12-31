//! `GSSimEyeLight`: this client's own flashlight and the housekeeping of everybody else's, once a frame. The beams
//! themselves are placed by `GSSimPlayerBeams`, `GSSimEyeBeams`, `GSSimRoundFrame` or the game's own pass.

use crate::names::{held, names, read, write};
use godot::builtin::{AnyDictionary, vdict};
use godot::classes::{Node3D, Time};
use godot::prelude::*;

names!(Keys {
    config,
    enabled,
    allowed_maps,
    allowed,
    on,
    flashlight,
    watching,
    downed,
    health,
    alive,
    apply_state,
    viewer = "_viewer",
    beams = "_beams",
    remove,
});

/// How long after the player's own switch the server's answer is not shown yet.
const OWN_SWITCH_MSEC: i64 = 400;
/// How often players who left are looked for.
const SWEEP_MSEC: i64 = 2000;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimEyeLight {
    k: Keys,
    next_sweep: i64,
}

impl GSSimEyeLight {
    fn allowed(&self, flash: &Gd<Object>, map_id: &GString) -> bool {
        let k = &self.k;
        let Some(config) = held::<Object>(flash, &k.config) else {
            return false;
        };
        let maps: PackedStringArray = read(&config, &k.allowed_maps);
        read::<bool>(&config, &k.enabled) && (maps.is_empty() || maps.contains(map_id))
    }

    fn lit(&self, player: &Gd<Object>) -> bool {
        let k = &self.k;
        read::<bool>(player, &k.flashlight)
            && !read::<bool>(player, &k.watching)
            && !read::<bool>(player, &k.downed)
            && held::<Object>(player, &k.health)
                .is_none_or(|health| read::<bool>(&health, &k.alive))
    }
}

#[godot_api]
impl GSSimEyeLight {
    /// One frame. [param flash] (a `GSFlashlight`) follows [param player]'s replicated switch while the camera is their
    /// eye, but not for 0.4 s after [param switched_msec], their own press; off otherwise. [param crowd] (a
    /// `GSFlashlightCrowd`) is told where the viewer is, and forgets who is not in [param players] every 2 s. Returns
    /// whether [param map_id] allows flashlights.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        mut flash: Gd<Object>,
        mut crowd: Gd<Object>,
        player: Gd<Object>,
        players: AnyDictionary,
        camera: Gd<Node3D>,
        own_eye: bool,
        map_id: GString,
        switched_msec: i64,
    ) -> bool {
        crate::calls::hit("GSSimEyeLight.step");
        let now = Time::singleton().get_ticks_msec() as i64;
        let allowed = self.allowed(&flash, &map_id);
        write(&mut flash, &self.k.allowed, allowed);

        let wanted = if !own_eye {
            Some(false)
        } else if now - switched_msec > OWN_SWITCH_MSEC {
            Some(self.lit(&player))
        } else {
            None
        };
        if let Some(on) = wanted.filter(|on| *on != read::<bool>(&flash, &self.k.on)) {
            flash.call(&self.k.apply_state, &[vdict! { "on" => on }.to_variant()]);
        }

        write(&mut crowd, &self.k.viewer, camera.get_global_position());
        if now >= self.next_sweep {
            self.next_sweep = now + SWEEP_MSEC;
            let beams: VarDictionary = read(&crowd, &self.k.beams);
            for key in beams.keys_array().iter_shared() {
                if !players.contains_key(&key) {
                    crowd.call(&self.k.remove, &[key]);
                }
            }
        }
        allowed
    }
}
