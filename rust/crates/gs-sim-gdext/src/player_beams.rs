//! `GSSimPlayerBeams`: everybody's flashlight beam, once a frame, for a client whose players have no `life` (Deathrun,
//! Buses from Hell): placed at their eyes along their aim, or over the cab of what they drive.

use crate::flash_crowd::GSSimFlashCrowd;
use crate::names::{held, names, read};
use crate::zz_survivor::aim;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

names!(Keys {
    flashlight,
    watching,
    health,
    alive,
    riding,
    ridden,
    controller,
    state,
    position,
    crouch_fraction,
    global_position,
    places_itself = "_places_itself",
    lit = "_lit",
    ids = "_ids",
    native = "_native",
    set_lit,
    place,
    remove
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlayerBeams {
    k: Keys,
}

impl GSSimPlayerBeams {
    fn lit(&self, player: &Gd<Object>) -> bool {
        let k = &self.k;
        read::<bool>(player, &k.flashlight)
            && !read::<bool>(player, &k.watching)
            && held::<Object>(player, &k.health)
                .is_none_or(|health| read::<bool>(&health, &k.alive))
    }

    fn origin(&self, player: &Gd<Object>, eye: Vector2, rise: f32) -> Option<Vector3> {
        let k = &self.k;
        if read::<bool>(player, &k.riding) {
            let at: Vector3 = match held::<Object>(player, &k.ridden) {
                Some(bus) => read(&bus, &k.global_position),
                None => read(player, &k.global_position),
            };
            return Some(at + Vector3::new(0.0, rise, 0.0));
        }
        let controller = held::<Object>(player, &k.controller)?;
        let state = held::<Object>(&controller, &k.state)?;
        let crouch = read::<f64>(&state, &k.crouch_fraction).clamp(0.0, 1.0) as f32;
        let up = eye.x + (eye.y - eye.x) * crouch;
        Some(read::<Vector3>(&state, &k.position) + Vector3::new(0.0, up, 0.0))
    }
}

#[godot_api]
impl GSSimPlayerBeams {
    /// Everybody's beam in `crowd` (`GSFlashlightCrowd`): `own` unlit, nobody lit unless `allowed`. `eye` is the eyes'
    /// height over the feet standing (x) and fully crouched (y), `rise` the beam's over a driven bus. The crowd's script hears of a switch and of somebody
    /// gone; it places the beams itself only when a subclass overrides `place`.
    #[func]
    fn place(
        &self,
        players: AnyDictionary,
        own: Option<Gd<Object>>,
        allowed: bool,
        eye: Vector2,
        rise: f64,
        mut crowd: Gd<Object>,
    ) {
        crate::calls::hit("GSSimPlayerBeams.place");
        let k = &self.k;
        let lit_now: VarDictionary = read(&crowd, &k.lit);
        let by_script: bool = read(&crowd, &k.places_itself);
        let mut places = Vec::new();
        for (id, player) in players.iter_shared() {
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            let lit = allowed && Some(&player) != own.as_ref() && self.lit(&player);
            let changed = lit_now.get(&id) != Some(lit.to_variant());
            let at = if lit {
                self.origin(&player, eye, rise as f32).zip(aim(&player))
            } else {
                None
            };
            if let Some((origin, along)) = at
                && (changed || by_script)
            {
                let place = [id.clone(), origin.to_variant(), along.to_variant()];
                crowd.call(&k.place, &place);
            }
            if changed {
                crowd.call(&k.set_lit, &[id.clone(), lit.to_variant()]);
            }
            if let Some((origin, along)) = at
                && !by_script
            {
                places.push((id, origin, along));
            }
        }
        // Read after the switches: one of them may have added the first beam.
        let known: VarDictionary = read(&crowd, &k.lit);
        for id in known.keys_array().iter_shared() {
            if !players.contains_key(&id) {
                crowd.call(&k.remove, &[id]);
            }
        }
        let Some(mut native) = held::<GSSimFlashCrowd>(&crowd, &k.native) else {
            return;
        };
        let Ok(ids) = crowd.get(&k.ids).try_to::<AnyDictionary>() else {
            return;
        };
        let mut native = native.bind_mut();
        for (id, origin, along) in places {
            if let Some(beam) = ids.get(&id).and_then(|beam| beam.try_to::<i64>().ok()) {
                native.put(beam, origin, along);
            }
        }
    }
}
