//! Ending a spawn window on the first protected action or on leaving its radius.
use super::{GSSimFcPosts, Obj};
use crate::stock::Stock;
use godot::prelude::*;

pub(crate) fn end(game: &Obj, id: i64) {
    static GAME: Stock = Stock::new("fc_game_loadouts.gd", &["end_spawn_protection"]);
    if !GAME.extends(game) || GAME.own(game) != 0 {
        game.clone().call("end_spawn_protection", &vslice![id]);
        return;
    }
    stock(game, id);
}

fn stock(game: &Obj, id: i64) {
    #[cfg(feature = "motor")]
    let player = crate::fc_tick::who::player_of(&mut game.clone(), id);
    #[cfg(not(feature = "motor"))]
    let player = game
        .clone()
        .call("player_for", &vslice![id])
        .try_to::<Obj>()
        .ok();
    let Some(mut player) = player else { return };
    if let Ok(mut health) = player.get("health").try_to::<Obj>() {
        health.set("invulnerable_until_tick", &(-1i64).to_variant());
    }
    player.set("protected_view", &false.to_variant());
    player.set("invulnerable_view", &false.to_variant());
    game.get("_protect_anchor").call("erase", &vslice![id]);
    if let Ok(mut effects) = game.get("effects").try_to::<Obj>() {
        let name = StringName::from("arena_protected");
        #[cfg(any(feature = "motor", feature = "players"))]
        crate::effects::aggregate::remove(&mut effects, &name, id);
        #[cfg(not(any(feature = "motor", feature = "players")))]
        effects.call("remove", &vslice![name, id]);
    }

    let Some(mut ledger) = game
        .get("player_stack")
        .try_to::<Obj>()
        .ok()
        .and_then(|stack| stack.get("spawns").try_to::<Obj>().ok())
        .and_then(|spawns| spawns.get("protection").try_to::<Obj>().ok())
    else {
        return;
    };
    let key = GString::from(&id.to_string());
    let tick = game.get("_tick");
    static LEDGER: Stock = Stock::new("gs_spawn_protection.gd", &["revoke", "_end"]);
    if !LEDGER.extends(&ledger) || LEDGER.own(&ledger) != 0 {
        ledger.call("revoke", &vslice![key, tick]);
        return;
    }
    if ledger.get("_until").call("has", &vslice![key]).booleanize() {
        for field in ["_until", "_origin", "_anchor"] {
            ledger.get(field).call("erase", &vslice![key]);
        }
        ledger.emit_signal("ended", &vslice![key, StringName::from("revoked"), tick]);
    }
}

#[godot_api(secondary)]
impl GSSimFcPosts {
    #[func]
    fn end_spawn_protection(game: Obj, id: i64) {
        stock(&game, id);
    }
}
