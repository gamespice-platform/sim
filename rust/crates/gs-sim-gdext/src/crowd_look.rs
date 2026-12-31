//! `GSSimCrowdLook`: what a client asks of every player's own objects each frame or look, in one call: who lost health
//! since the last look, and the figures the camera may fade. Fatal Contact's `fc_hurt_voices.gd` `look` and
//! `fc_client_hud_and_camera.gd` `_other_figures` are the specification.

use godot::builtin::AnyArray;
use godot::prelude::*;
use std::collections::HashMap;

/// Values an entry of [`GSSimCrowdLook::drops`] takes.
const STRIDE: i64 = 4;
/// The least drop told, whatever the rules say.
const LEAST: f64 = 0.01;

/// Holds each player's health at the last look, by `player_id`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCrowdLook {
    last: HashMap<i64, f64>,
    #[init(val = StringName::from("player_id"))]
    player_id: StringName,
    #[init(val = StringName::from("health"))]
    health: StringName,
    #[cfg(not(feature = "motor"))]
    #[init(val = StringName::from("is_alive"))]
    is_alive: StringName,
    #[init(val = StringName::from("body_mesh"))]
    body_mesh: StringName,
}

#[godot_api]
impl GSSimCrowdLook {
    /// The answers' layout level.
    #[constant]
    const API: i64 = 1;
    /// Values an entry of [method drops] takes.
    #[constant]
    const STRIDE: i64 = STRIDE;

    /// Who of [param players] lost at least [param least] health (never under 0.01) since the last look: for each, his
    /// place, the health lost, 1 when none is left, and 1 when he is [param mine]. The dead count as 0 health; a player's
    /// first look tells nothing. Without [param others] only [param mine] is looked at. `is_alive` is asked of the script.
    #[func]
    pub(crate) fn drops(
        &mut self,
        players: AnyArray,
        mine: Variant,
        others: bool,
        least: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimCrowdLook.drops");
        let mine = mine.object_id();
        let least = least.max(LEAST);
        let mut out = PackedFloat64Array::new();
        for (i, player) in players.iter_shared().enumerate() {
            let Ok(mut player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            let own = Some(player.instance_id()) == mine;
            if !own && !others {
                continue;
            }
            let Some((id, now)) = self.read(&mut player) else {
                continue;
            };
            let before = self.last.insert(id, now).unwrap_or(now);
            if before - now >= least {
                let lethal = f64::from(u8::from(now <= 0.0));
                out.extend([i as f64, before - now, lethal, f64::from(u8::from(own))]);
            }
        }
        out
    }

    /// Forgets every health seen.
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimCrowdLook.forget");
        self.last.clear();
    }

    /// The `body_mesh` of each of [param players] that has one, in their order, but for [param but] (null: everybody).
    #[func]
    fn figures(&self, players: AnyArray, but: Variant) -> VarArray {
        crate::calls::hit("GSSimCrowdLook.figures");
        self.bodies(&players, but)
    }

    /// [method figures] of everybody in Fatal Contact's [param game]: the roster is read here, not handed over.
    #[cfg(feature = "motor")]
    #[func]
    fn others(&self, mut game: Gd<Object>, but: Variant) -> VarArray {
        crate::calls::hit("GSSimCrowdLook.others");
        crate::fc_tick::who::players(&mut game)
            .try_to::<AnyArray>()
            .map_or_else(|_| VarArray::new(), |players| self.bodies(&players, but))
    }
}

impl GSSimCrowdLook {
    fn bodies(&self, players: &AnyArray, but: Variant) -> VarArray {
        let but = but.object_id();
        let mut out = VarArray::new();
        for player in players.iter_shared() {
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            if Some(player.instance_id()) == but {
                continue;
            }
            let body = player.get(&self.body_mesh);
            if body.try_to::<Gd<Object>>().is_ok() {
                out.push(&body);
            }
        }
        out
    }

    /// A player's id and health; `None` when he has no health yet.
    fn read(&self, player: &mut Gd<Object>) -> Option<(i64, f64)> {
        let health = player.get(&self.health).try_to::<Gd<Object>>().ok()?;
        let id = player.get(&self.player_id).try_to::<i64>().ok()?;
        #[cfg(feature = "motor")]
        let alive = crate::fc_tick::who::living(player);
        #[cfg(not(feature = "motor"))]
        let alive = player.call(&self.is_alive, &[]).booleanize();
        let now = if alive {
            health.get(&self.health).try_to::<f64>().ok()?
        } else {
            0.0
        };
        Some((id, now))
    }
}
