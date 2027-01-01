//! What Zombie Zone's client draws each frame beside the survivors themselves: the crate in your own hands, what clings
//! to a burning, shocked or plagued survivor, what the sky sends, whose hands changed, the size of a head and which
//! lamps are lit.

pub(crate) mod box_hands;
pub(crate) mod hands_watch;
mod head_scale;
#[cfg(all(feature = "zombie", feature = "survivors", feature = "present"))]
pub(crate) mod hud;
mod lamp_budget;
pub(crate) mod map;
#[cfg(all(feature = "survivors", feature = "present"))]
pub(crate) mod menus;
#[cfg(all(feature = "zombie", feature = "survivors", feature = "weapon"))]
mod pickup;
mod sky_flight;
pub(crate) mod worn;

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::zz_own::says_again;

fn object(of: Variant) -> Option<Gd<Object>> {
    of.try_to::<Gd<Object>>()
        .ok()
        .filter(|o| o.is_instance_valid())
}

/// `ZzPlayer.controller.state`.
fn state(player: &Gd<Object>) -> Option<Gd<Object>> {
    object(player.get("controller")).and_then(|controller| object(controller.get("state")))
}

/// `ZzPlayer.feet`.
fn feet(player: &Gd<Object>) -> Vector3 {
    if says_again(player, &["feet"]) {
        return player
            .clone()
            .call("feet", &[])
            .try_to()
            .unwrap_or_default();
    }
    let at = match state(player) {
        Some(state) => state.get("position"),
        None => player.get("global_position"),
    };
    at.try_to().unwrap_or_default()
}

/// `ZzGame.survivors`: the players of side `side`, in the game's order.
fn on_side(game: &Gd<Object>, side: i64) -> Vec<Gd<Object>> {
    if says_again(game, &["survivors", "players_on"]) {
        let said = game.clone().call("survivors", &[]);
        let Ok(said) = said.try_to::<godot::builtin::AnyArray>() else {
            return Vec::new();
        };
        return said.iter_shared().filter_map(object).collect();
    }
    let Ok(players) = game.get("players").try_to::<AnyDictionary>() else {
        return Vec::new();
    };
    let Ok(sides) = game.get("sides").try_to::<AnyDictionary>() else {
        return Vec::new();
    };
    players
        .iter_shared()
        .filter(|(id, _)| {
            sides
                .get(id)
                .and_then(|of| of.try_to_relaxed::<i64>().ok())
                .unwrap_or(0)
                == side
        })
        .filter_map(|(_, player)| object(player))
        .collect()
}
