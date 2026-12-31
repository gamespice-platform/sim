//! `GSSimCrowdLook`: what a client asks of every player's own objects each frame or look, in one call: who lost health
//! since the last look, and the figures the camera may fade. Fatal Contact's `fc_hurt_voices.gd` `look` and
//! the camera fade it wires in `fc_client_hud_and_camera.gd` are what it serves.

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
        bodies(&players, but, &self.body_mesh)
    }

    /// Everybody else's drawn figure for Fatal Contact's [param client] camera fade (`GSCameraFade.bodies_fn`, bound to
    /// the client). In a replay our own body is posed like theirs and can stand at its lens, so it counts too. A client
    /// that declares `_other_figures` answers itself.
    #[cfg(feature = "remote_render")]
    #[func]
    fn fade_figures(mut client: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimCrowdLook.fade_figures");
        if client.has_method("_other_figures") {
            return client
                .call("_other_figures", &[])
                .try_to::<AnyArray>()
                .map(|bodies| bodies.iter_shared().collect())
                .unwrap_or_default();
        }
        let Some(mut game) = crate::game_frame::obj(&client, "game") else {
            return VarArray::new();
        };
        let but = if crate::fc_client::killcam::replay_lens(&client).is_some() {
            Variant::nil()
        } else {
            client.get("player")
        };
        crate::fc_tick::who::players(&mut game)
            .try_to::<AnyArray>()
            .map(|players| bodies(&players, but, &"body_mesh".into()))
            .unwrap_or_default()
    }

    /// The camera a kill view or final killcam draws through for [param client], or null when neither plays.
    #[cfg(feature = "remote_render")]
    #[func]
    fn replay_lens(client: Gd<Object>) -> Option<Gd<godot::classes::Camera3D>> {
        crate::calls::hit("GSSimCrowdLook.replay_lens");
        crate::fc_client::killcam::replay_lens(&client)
    }
}

/// The `body_mesh` of each of `players` that has one, but for `but`.
fn bodies(players: &AnyArray, but: Variant, body_mesh: &StringName) -> VarArray {
    let but = but.object_id();
    let mut out = VarArray::new();
    for player in players.iter_shared() {
        let Ok(player) = player.try_to::<Gd<Object>>() else {
            continue;
        };
        if Some(player.instance_id()) == but {
            continue;
        }
        let body = player.get(body_mesh);
        if body.try_to::<Gd<Object>>().is_ok() {
            out.push(&body);
        }
    }
    out
}

impl GSSimCrowdLook {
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
