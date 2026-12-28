//! Fatal Contact's rockets in the air as dangers the horde hears coming, put on GameSpice NPC AI's sound board in one call.

use godot::prelude::*;

use crate::flights::GSSimFlights;
use crate::names::{alive, held, names, read};
use crate::npc_ai_world::GSSimNpcSounds;
use crate::stock::Stock;

/// `GSNpcAiSounds.Kind.DANGER` and `GSNpcAiSounds.CAPACITY`.
const DANGER: i64 = 3;
const CAPACITY: i64 = 128;

static SOUNDS: Stock = Stock::new("gs_npc_ai_sounds.gd", &["emit"]);

names!(Keys {
    spawn,
    splash_radius,
    rows,
    row_id,
    position,
    emit,
    _board,
    _next_id,
    id,
    kind,
    radius,
    extent,
    made_at,
    expires_at,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The noise of every rocket in the air.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcRocketNoise {
    /// `GSNpcAiSounds.Sound`, once found.
    sound: Option<Gd<Object>>,
}

#[godot_api]
impl GSSimFcRocketNoise {
    /// Puts a danger on [param sounds] (a `GSNpcAiSounds`) for each of [param live], the projectiles in the air: it
    /// reaches the splash radius plus [param margin] metres and is heard three times as far, from [param now] for
    /// [param hold] seconds. Sounds with an `emit` of their own get each rocket through it.
    #[func]
    fn hear(&mut self, live: AnyArray, mut sounds: Gd<Object>, now: f64, hold: f64, margin: f64) {
        crate::calls::hit("GSSimFcRocketNoise.hear");
        let rockets: Vec<(Vector3, f64)> = live.iter_shared().filter_map(|f| rocket(&f)).collect();
        if rockets.is_empty() {
            return;
        }
        if SOUNDS.own(&sounds) != 0 {
            for (at, splash) in rockets {
                let reach = splash + margin;
                KEYS.with(|k| {
                    let _id = sounds.call(
                        &k.emit,
                        &[
                            DANGER.to_variant(),
                            at.to_variant(),
                            (reach * 3.0).to_variant(),
                            now.to_variant(),
                            hold.to_variant(),
                            StringName::default().to_variant(),
                            reach.to_variant(),
                        ],
                    );
                });
            }
            return;
        }
        let Some(mut class) = self.sound_class(&sounds) else {
            return;
        };
        KEYS.with(|k| {
            let Some(mut board) = held::<GSSimNpcSounds>(&sounds, &k._board) else {
                return;
            };
            let mut id: i64 = read(&sounds, &k._next_id);
            for (at, splash) in rockets {
                let reach = splash + margin;
                let Ok(mut sound) = class.call("new", &[]).try_to::<Gd<Object>>() else {
                    return;
                };
                let radius = (reach * 3.0).max(0.0);
                sound.set(&k.id, &id.to_variant());
                sound.set(&k.kind, &DANGER.to_variant());
                sound.set(&k.position, &at.to_variant());
                sound.set(&k.radius, &radius.to_variant());
                let extent = if reach < 0.0 { radius } else { reach };
                sound.set(&k.extent, &extent.to_variant());
                sound.set(&k.made_at, &now.to_variant());
                let expires = now + hold.max(0.0);
                sound.set(&k.expires_at, &expires.to_variant());
                board
                    .bind_mut()
                    .add(sound.to_variant(), id, now, expires, at, radius, CAPACITY);
                id += 1;
            }
            sounds.set(&k._next_id, &id.to_variant());
        });
    }
}

impl GSSimFcRocketNoise {
    fn sound_class(&mut self, sounds: &Gd<Object>) -> Option<Gd<Object>> {
        if self.sound.is_none() {
            let mut script = sounds.get_script()?;
            // A pack's own sounds script extends GameSpice's; the class is on the one that names it.
            loop {
                let found = script.get_script_constant_map().get("Sound");
                if let Some(class) = found.and_then(|c| c.try_to::<Gd<Object>>().ok()) {
                    self.sound = Some(class);
                    break;
                }
                script = script.get_base_script()?;
            }
        }
        self.sound.clone()
    }
}

/// Where a `Flying` is and its splash radius.
fn rocket(flying: &Variant) -> Option<(Vector3, f64)> {
    let flying = flying.try_to::<Gd<Object>>().ok()?;
    KEYS.with(|k| {
        let splash = read::<f64>(&held::<Object>(&flying, &k.spawn)?, &k.splash_radius);
        let at = match alive::<GSSimFlights>(&flying, &k.rows) {
            Some(rows) => rows.bind().position_of(read(&flying, &k.row_id)),
            None => read(&flying, &k.position),
        };
        Some((at, splash))
    })
}
