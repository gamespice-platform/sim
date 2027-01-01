//! Whether a player lives, read off the fields of the games' own player classes. Only a class that answers `is_alive`
//! in its own way, or one not known here, is asked.

use crate::names::{held, names, read};
use crate::stock::Stock;
use godot::prelude::*;

names!(Keys {
    alive,
    health,
    is_alive,
    life
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const ASK: &[&str] = &["is_alive"];
/// ZzPlayerState.Life.DEAD.
const DEAD: i64 = 2;

static FC: Stock = Stock::new("fc_player_build.gd", ASK);
static ZOMBIE: Stock = Stock::new("zz_player.gd", ASK);
/// The players who live while they have no health yet.
static OPEN: [Stock; 4] = [
    Stock::new("dr_player.gd", ASK),
    Stock::new("hs_player.gd", ASK),
    Stock::new("sc_player.gd", ASK),
    Stock::new("wo_player.gd", ASK),
];

fn plain(stock: &Stock, player: &Gd<Object>) -> bool {
    stock.extends(player) && stock.own(player) == 0
}

/// `player.is_alive()`.
pub(crate) fn lives(player: &Gd<impl Inherits<Object>>) -> bool {
    let player = &player.clone().upcast::<Object>();
    KEYS.with(|k| {
        let health = |without: bool| {
            held::<Object>(player, &k.health).map_or(without, |h| read::<bool>(&h, &k.alive))
        };
        if plain(&FC, player) {
            health(false)
        } else if plain(&ZOMBIE, player) {
            read::<i64>(player, &k.life) != DEAD && health(true)
        } else if OPEN.iter().any(|stock| plain(stock, player)) {
            health(true)
        } else {
            player.clone().call(&k.is_alive, &[]).booleanize()
        }
    })
}
