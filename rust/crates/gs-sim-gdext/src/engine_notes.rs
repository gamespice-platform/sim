//! `GSSimEngineNotes`: a driven vehicle's engine as pulses, once a frame: its speed measured from where it is drawn,
//! smoothed, and a note played through the audio manager each time its beat comes round.

use crate::names::{held, names, read};
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use std::collections::HashMap;

names!(Keys {
    riding,
    ridden,
    global_position,
    play_at
});

struct Engine {
    at: Vector3,
    speed: f64,
    phase: f64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimEngineNotes {
    k: Keys,
    /// By the vehicle's instance id.
    engines: HashMap<i64, Engine>,
}

#[godot_api]
impl GSSimEngineNotes {
    /// Every driven vehicle in `players`, one frame on. `tune` is the speed smoothing, the top speed in m/s, and the
    /// beats a second idling and flat out.
    #[func]
    pub(crate) fn step(
        &mut self,
        players: AnyDictionary,
        delta: f64,
        tune: Vector4,
        mut audio: Gd<Object>,
        sound: StringName,
    ) {
        crate::calls::hit("GSSimEngineNotes.step");
        let k = &self.k;
        let mut seen = HashMap::with_capacity(self.engines.len());
        for (_, player) in players.iter_shared() {
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            if !read::<bool>(&player, &k.riding) {
                continue;
            }
            let Some(vehicle) = held::<Object>(&player, &k.ridden) else {
                continue;
            };
            let key = vehicle.instance_id().to_i64();
            let at: Vector3 = read(&vehicle, &k.global_position);
            let mut engine = self.engines.remove(&key).unwrap_or(Engine {
                at,
                speed: 0.0,
                phase: 0.0,
            });
            // From the drawn position: a client's vehicle is a frozen mirror whose velocity is zero.
            let moved = Vector2::new(at.x - engine.at.x, at.z - engine.at.z).length() as f64;
            let drawn = if delta > 0.0 { moved / delta } else { 0.0 };
            let blend = (delta * tune.x as f64).clamp(0.0, 1.0);
            engine.speed += (drawn - engine.speed) * blend;
            engine.at = at;
            let effort = (engine.speed / tune.y as f64).clamp(0.0, 1.0);
            engine.phase += delta * (tune.z as f64 + (tune.w - tune.z) as f64 * effort);
            if engine.phase >= 1.0 {
                engine.phase %= 1.0;
                let note = [
                    sound.to_variant(),
                    at.to_variant(),
                    (0.45 + 0.55 * effort).to_variant(),
                    (0.7 + 0.65 * effort).to_variant(),
                ];
                audio.call(&k.play_at, &note);
            }
            seen.insert(key, engine);
        }
        // Vehicles that went are forgotten.
        self.engines = seen;
    }

    /// How fast the vehicle of this instance id is heard going, in m/s.
    #[func]
    fn speed(&self, vehicle: i64) -> f64 {
        crate::calls::hit("GSSimEngineNotes.speed");
        self.engines
            .get(&vehicle)
            .map_or(0.0, |engine| engine.speed)
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimEngineNotes.count");
        self.engines.len() as i64
    }
}
