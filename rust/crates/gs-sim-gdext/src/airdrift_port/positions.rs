//! Where an airdrift player stands, for the match's spawn selector: asked for everybody else on every spawn.

use super::game::GSSimAirdriftGame;
use crate::game_frame::obj;
use godot::prelude::*;

#[godot_api(secondary)]
impl GSSimAirdriftGame {
    /// `GSMatchPlayers.position_fn` with the game's instance id bound: [param key] is the entity id as text.
    #[func]
    fn position_of(key: GString, game: i64) -> Vector3 {
        crate::calls::hit("GSSimAirdriftGame.position_of");
        at(key, game).unwrap_or(Vector3::ZERO)
    }
}

fn at(key: GString, game: i64) -> Option<Vector3> {
    let game = Gd::<Object>::try_from_instance_id(InstanceId::try_from_i64(game)?).ok()?;
    let mut entities = obj(&game, "entities")?;
    let id = crate::gs_entity::key_for_id(&mut entities, key.to_string().parse().ok()?);
    if id.is_empty() {
        return None;
    }
    let players = game.get("players").try_to::<VarDictionary>().ok()?;
    let player = players.get(&id)?.try_to::<Gd<Object>>().ok()?;
    let state = obj(&obj(&player, "controller")?, "state")?;
    state.get("position").try_to().ok()
}
