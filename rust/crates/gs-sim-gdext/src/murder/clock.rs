//! The round's clock as `MmGame` tells it: how long the grace and the hunt last on this map, and what is left.

use godot::prelude::*;

use super::world::GSSimMmGame;
use crate::game_frame::num;
#[cfg(not(feature = "survivors"))]
use crate::game_frame::obj;
use crate::stock::Stock;

type Obj = Gd<Object>;

static GAME: Stock = Stock::new(
    "mm_game.gd",
    &["seconds_left", "grace_limit", "round_limit"],
);

/// `MmGame.Phase.GRACE`.
pub(super) const GRACE: i64 = 1;
/// `MmGame.Phase.PLAY`.
pub(super) const PLAY: i64 = 2;

#[cfg(feature = "survivors")]
fn limit(game: &Obj, key: &str, cvar: &str) -> f64 {
    crate::round_clock::limit(game, "map_doc", key, cvar)
}
#[cfg(not(feature = "survivors"))]
fn limit(game: &Obj, key: &str, _cvar: &str) -> f64 {
    obj(game, "config").map_or(f64::INFINITY, |config| num(&config, key))
}

/// How long the grace lasts: the map's, under the server's.
pub(super) fn grace(game: &mut Obj) -> f64 {
    if GAME.own(game) & 2 != 0 {
        return game.call("grace_limit", &[]).to();
    }
    limit(game, "grace_seconds", "mm_grace_seconds")
}

/// How long the hunt lasts: the map's, under the server's ceiling.
pub(super) fn round(game: &mut Obj) -> f64 {
    if GAME.own(game) & 4 != 0 {
        return game.call("round_limit", &[]).to();
    }
    limit(game, "round_seconds", "mm_round_seconds")
}

fn left(game: &mut Obj) -> f64 {
    match game.get("phase").try_to::<i64>() {
        Ok(GRACE) => (grace(game) - num(game, "phase_elapsed")).max(0.0),
        Ok(PLAY) => (round(game) - num(game, "play_elapsed")).max(0.0),
        _ => 0.0,
    }
}

pub(super) fn seconds_left(game: &mut Obj) -> f64 {
    if GAME.own(game) & 1 != 0 {
        return game.call("seconds_left", &[]).to();
    }
    left(game)
}

#[godot_api(secondary)]
impl GSSimMmGame {
    /// Seconds left of the grace or of the hunt, 0 in any other phase.
    #[func(gd_self)]
    fn seconds_left(this: Gd<Self>) -> f64 {
        left(&mut this.upcast())
    }

    #[func(gd_self)]
    fn grace_limit(this: Gd<Self>) -> f64 {
        limit(&this.upcast(), "grace_seconds", "mm_grace_seconds")
    }

    #[func(gd_self)]
    fn round_limit(this: Gd<Self>) -> f64 {
        limit(&this.upcast(), "round_seconds", "mm_round_seconds")
    }

    #[func(gd_self)]
    fn delta_for_tick(this: Gd<Self>) -> f64 {
        1.0 / this.upcast::<Object>().get("tick_rate").to::<i64>().max(1) as f64
    }
}
