//! Whether a player is still behind the loading cover, answered from the roster's own table: what a game's `loading_fn`
//! says without asking the script, for the damage and hazard rules that ask per player and per hit.

use godot::prelude::*;

use crate::game_frame::obj;
use crate::stock::Stock;

static MODULE: Stock = Stock::new("gs_game_module.gd", &["is_loading"]);
static ROSTER: Stock = Stock::new("gs_game_roster.gd", &["is_loading"]);

/// What `loading_fn` answers for `seat`. The stock `is_loading` of a `GSGameModule` or a `GSGameRoster` is read here;
/// an override, a lambda or any other callable is called. False without a valid callable. `seat` is a session's number,
/// or the round games' player id `u<number>`; any other id is a bot's, which has no client to wait for.
pub(crate) fn is_loading(loading_fn: &Callable, seat: &Variant) -> bool {
    if !loading_fn.is_valid() {
        return false;
    }
    if loading_fn.method_name() == Some("is_loading".into())
        && let Some(host) = loading_fn.object()
    {
        let number = seat.try_to::<i64>().ok().or_else(|| {
            seat.stringify()
                .to_string()
                .strip_prefix('u')
                .and_then(|digits| digits.parse().ok())
        });
        let Some(number) = number else {
            return false;
        };
        return stock(host, number)
            .unwrap_or_else(|| loading_fn.call(&[number.to_variant()]).booleanize());
    }
    loading_fn.call(std::slice::from_ref(seat)).booleanize()
}

/// None when the script has its own answer.
fn stock(host: Gd<Object>, seat: i64) -> Option<bool> {
    let roster = if MODULE.extends(&host) {
        if MODULE.own(&host) != 0 {
            return None;
        }
        match obj(&host, "roster") {
            Some(roster) => roster,
            None => return Some(false),
        }
    } else {
        host
    };
    if !ROSTER.extends(&roster) || ROSTER.own(&roster) != 0 {
        return None;
    }
    let loading = roster.get("_loading").try_to::<VarDictionary>().ok()?;
    Some(loading.contains_key(seat))
}
