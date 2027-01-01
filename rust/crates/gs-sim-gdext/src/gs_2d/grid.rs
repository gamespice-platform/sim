//! Bodies into a `GS2DGrid`: straight into its native grid, or through the game's own `place` and `remove`.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::any_dict;
use crate::grid2d::GSSimGrid2D;
use crate::names::{held, names, read};
use crate::stock::Stock;

static GRID: Stock = Stock::new("gs_2d_grid.gd", &["place", "remove"]);
/// Hungry's world grid, whose `place` also gives what the bots forage in a worth.
static HUNGRY: Stock = Stock::new("hungry_grid.gd", &["place", "_worth"]);
/// `HungryField.PIECE_ID_LIMIT`: below it an id is a player's piece, which has no worth.
const PIECES: i64 = 1_000_000;

names!(Keys {
    native = "_sim",
    active,
    position,
    radius,
    foraged = "_native",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn stocked(grid: &Gd<Object>) -> bool {
    HUNGRY.extends(grid) && HUNGRY.own(grid) == 0
}

/// The worth of an id just placed, once a bot has asked for the grid's foraging state.
fn weigh(grid: &Gd<Object>, id: i64) {
    if !stocked(grid) {
        return;
    }
    let Some(mut native) = KEYS.with(|k| held::<GSSimGrid2D>(grid, &k.foraged)) else {
        return;
    };
    let mut worth = 0.0;
    if id >= PIECES
        && let Ok(asks) = grid.get("worth_of").try_to::<Callable>()
        && asks.is_valid()
    {
        worth = asks
            .call(vslice![id])
            .try_to_relaxed()
            .unwrap_or_default();
    }
    native.bind_mut().set_worth(id, worth);
}

pub(crate) fn place(grid: &Gd<Object>, id: i64, at: Vector2, radius: f64) {
    if GRID.own(grid) & 1 != 0 && !stocked(grid) {
        grid.clone().call(
            "place",
            &[id.to_variant(), at.to_variant(), radius.to_variant()],
        );
    } else if let Some(mut native) = KEYS.with(|k| held::<GSSimGrid2D>(grid, &k.native)) {
        native.bind_mut().place_sized(id, at, radius);
        weigh(grid, id);
    }
}

pub(crate) fn remove(grid: &Gd<Object>, id: i64) {
    if GRID.own(grid) & 2 != 0 {
        grid.clone().call("remove", vslice![id]);
    } else if let Some(mut native) = KEYS.with(|k| held::<GSSimGrid2D>(grid, &k.native)) {
        native.bind_mut().remove(id);
    }
}
pub(crate) fn sync(grid: &Gd<Object>, states: AnyDictionary) {
    let own = GRID.own(grid);
    KEYS.with(|keys| {
        let Some(mut native) = held::<GSSimGrid2D>(grid, &keys.native) else {
            return;
        };
        for (id, state) in any_dict::read(states).iter_shared() {
            let Ok(id) = id.try_to::<i64>() else {
                continue;
            };
            let state = state
                .try_to::<Gd<Object>>()
                .ok()
                .filter(|state| read::<bool>(state, &keys.active));
            match state {
                Some(state) => {
                    let (at, radius) = (read(&state, &keys.position), read(&state, &keys.radius));
                    if own & 1 != 0 {
                        place(grid, id, at, radius);
                    } else {
                        native.bind_mut().place_sized(id, at, radius);
                    }
                }
                None if own & 2 != 0 => {
                    grid.clone().call("remove", &[id.to_variant()]);
                }
                None => native.bind_mut().remove(id),
            }
        }
    });
}
