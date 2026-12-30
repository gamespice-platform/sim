//! The bot profile a stand-in drives by.

use godot::prelude::*;

use crate::names::{held, names};
use crate::stock::Stock;

names!(Keys {
    gs_bot_settings,
    profile,
    stand_in_skill,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// A mode may give its stand-ins a skill of its own.
static STOCK: Stock = Stock::new("dd_game.gd", &["stand_in_skill"]);

/// What the game's own `stand_in_skill` answers when a class overrides it, else `GSBotSettings.of(game).profile`. None
/// when nobody made settings yet.
pub(super) fn of(game: &Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| {
        if STOCK.own(game) != 0 {
            let answer = game.clone().call(&k.stand_in_skill, &[]);
            return answer.try_to::<Gd<Object>>().ok();
        }
        if !game.has_meta(&k.gs_bot_settings) {
            return None;
        }
        let settings = game.get_meta(&k.gs_bot_settings);
        let settings = settings.try_to::<Gd<Object>>().ok()?;
        held::<Object>(&settings, &k.profile)
    })
}
