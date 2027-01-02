//! The rider drawn for a peer, asked again while anybody's avatar is still waiting to be worn.

use crate::game_frame::obj;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = Object, no_init)]
pub struct GSSimHungryFigure;

#[godot_api]
impl GSSimHungryFigure {
    /// The figure function with the client state's instance id bound: the rider of [param peer] (0 is the local player
    /// offline), or null when none is drawn.
    #[func]
    fn figure_of(peer: i64, client: i64) -> Variant {
        crate::calls::hit("GSSimHungryFigure.figure_of");
        rider(peer, client).unwrap_or_default()
    }
}

fn rider(peer: i64, client: i64) -> Option<Variant> {
    let client = Gd::<Object>::try_from_instance_id(InstanceId::try_from_i64(client)?).ok()?;
    let renderer = obj(&client, "renderer")?;
    let mut player = renderer.get("local_player_id");
    if let Some(net) = obj(&client, "net")
        && peer != net.get("local_peer_id").try_to::<i64>().unwrap_or_default()
    {
        player = obj(&client, "bridge")?.call("player_of_peer", &[peer.to_variant()]);
    }
    renderer
        .get("_riders")
        .try_to::<VarDictionary>()
        .ok()?
        .get(&player)
}
