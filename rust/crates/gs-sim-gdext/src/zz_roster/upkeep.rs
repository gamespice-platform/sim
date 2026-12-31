//! What a survivor's tick costs them and counts for them: the breath they hold, and their time played.

use godot::prelude::*;

use super::{KEYS, Row, Scene};
use crate::names::{alive, read, write};
use crate::zz_survivor::{is_up, read as say};

/// `ZzGame.DROWN`.
const DROWN: &str = "drown";
/// `ZzProgress.PLAYTIME_FLUSH`: seconds held in memory before the progress is written.
const FLUSH: f64 = 30.0;

/// `ZzGame._advance_water`: one tick of breath, and the harm of having none.
pub(super) fn water(scene: &mut Scene, player: &Gd<Object>, own: bool, delta: f64) {
    let Some(rules) = KEYS.with(|k| alive::<Object>(&scene.game, &k.water_rules)) else {
        return;
    };
    let owed = if own {
        let args = [delta.to_variant(), rules.to_variant()];
        player
            .clone()
            .call("breathe", &args)
            .try_to_relaxed()
            .unwrap_or(0.0)
    } else {
        breathe(player, &rules, delta)
    };
    if owed > 0.0 && scene.authoritative && is_up(player) {
        let args = [
            player.to_variant(),
            owed.to_variant(),
            0i64.to_variant(),
            StringName::from(DROWN).to_variant(),
        ];
        scene.tell("hazard_damage", &args);
    }
}

/// `ZzPlayer.breathe`.
fn breathe(player: &Gd<Object>, rules: &Gd<Object>, delta: f64) -> f64 {
    KEYS.with(|k| {
        let mut player = player.clone();
        let breath: f64 = say(rules, "drown_seconds");
        let air: f64 = read(&player, &k.air);
        if !read::<bool>(&player, &k.submerged) || breath <= 0.0 {
            let full = breath.max(0.001);
            if air != full {
                write(
                    &mut player,
                    &k.air,
                    full.min(air + delta * say::<f64>(rules, "air_refill")),
                );
            }
            return 0.0;
        }
        let left = (air - delta).max(0.0);
        write(&mut player, &k.air, left);
        if left <= 0.0 {
            say::<f64>(rules, "drown_damage") * delta
        } else {
            0.0
        }
    })
}

/// The progress that counts time played.
pub(super) struct Played {
    progress: Gd<Object>,
    pending: VarDictionary,
}

impl Played {
    pub(super) fn of(game: &Gd<Object>) -> Option<Self> {
        let progress: Gd<Object> = KEYS.with(|k| alive(game, &k.progress))?;
        let has = |name: &str| crate::zz_survivor::object(progress.get(name)).is_some();
        if !has("stats") || !has("achievements") {
            return None;
        }
        let pending = progress.get("_playtime_pending").try_to().ok()?;
        Some(Self { progress, pending })
    }
}

/// Time on the server, for a person: this session's, and the lifetime's (`ZzProgress`), which the progress writes once
/// it has half a minute.
pub(super) fn play(played: Option<&mut Played>, row: &Row, delta: f64) {
    KEYS.with(|k| {
        let mut player = row.player.clone();
        if read::<bool>(&player, &k.is_bot) {
            return;
        }
        let session: f64 = read(&player, &k.session_seconds);
        write(&mut player, &k.session_seconds, session + delta);
        let Some(played) = played else {
            return;
        };
        let held = played
            .pending
            .get(&row.id)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0);
        let pending = held + delta;
        played.pending.set(&row.id, pending);
        if pending >= FLUSH {
            #[cfg(all(feature = "figure", feature = "present", feature = "volumes"))]
            crate::zz::progress::flush(&mut played.progress, &row.id);
            #[cfg(not(all(feature = "figure", feature = "present", feature = "volumes")))]
            played
                .progress
                .call("flush_playtime", std::slice::from_ref(&row.id));
        }
    });
}
