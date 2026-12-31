//! Game template arena. The owner and server run the same quantized move,
//! and only the authority can collect a coin.
pub(crate) mod bridge;
mod client;
pub(crate) mod game;
use crate::{game_frame::obj, stock::Stock};
pub(crate) use bridge::{BRIDGE, dispatch, send, server};
use godot::classes::Node2D;
use godot::prelude::*;
type Obj = Gd<Object>;
static PLAYER: Stock = Stock::new(
    "tpl_player_net.gd",
    &[
        "_net_apply_input",
        "_net_simulate",
        "_net_state_applied",
        "_net_interpolated",
        "_place",
    ],
);
pub(crate) fn movement(behaviour: &Obj, input: &Variant) -> bool {
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & 1 != 0 {
        return false;
    }
    if let Ok(command) = input.try_to::<Obj>()
        && let Some(mut player) = obj(behaviour, "player")
    {
        static COMMAND: Stock = Stock::new("tpl_command.gd", &[]);
        if COMMAND.extends(&command) {
            player.set("intent", &command.get("move"));
        }
    }
    true
}
fn place(behaviour: &Obj, player: &Obj) {
    if PLAYER.own(behaviour) & 16 != 0 {
        behaviour.clone().call("_place", &[]);
        return;
    }
    if let Some(identity) = obj(behaviour, "identity")
        && let Ok(mut node) = identity.get("entity").try_to::<Gd<Node2D>>()
    {
        node.set_position(player.get("position").to());
    }
}
pub(crate) fn simulate(behaviour: &Obj, delta: f64) -> bool {
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & 2 != 0 {
        return false;
    }
    let (Some(mut player), Some(mut game)) = (obj(behaviour, "player"), obj(behaviour, "game"))
    else {
        return true;
    };
    game::advance(&mut game, &mut player, delta);
    if obj(behaviour, "identity")
        .is_some_and(|identity| identity.get("is_authoritative").booleanize())
    {
        game::collect(&mut game, &mut player);
    }
    let at = player.get("position").to::<Vector2>();
    let mut behaviour = behaviour.clone();
    behaviour.set("net_x", &f64::from(at.x).to_variant());
    behaviour.set("net_y", &f64::from(at.y).to_variant());
    behaviour.set("net_score", &player.get("score"));
    place(&behaviour, &player);
    true
}
pub(crate) fn listens(behaviour: &Obj) -> bool {
    PLAYER.extends(behaviour)
}
pub(crate) fn update(behaviour: &Obj, interpolated: bool) -> bool {
    if !listens(behaviour) || PLAYER.own(behaviour) & if interpolated { 8 } else { 4 } != 0 {
        return false;
    }
    let Some(mut player) = obj(behaviour, "player") else {
        return true;
    };
    let at = Vector2::new(
        behaviour.get("net_x").to::<f64>() as f32,
        behaviour.get("net_y").to::<f64>() as f32,
    );
    player.set("position", &at.to_variant());
    if !interpolated {
        player.set("score", &behaviour.get("net_score"));
        if obj(behaviour, "identity").is_some_and(|identity| identity.get("predicted").booleanize())
        {
            return true;
        }
    }
    place(behaviour, &player);
    true
}
