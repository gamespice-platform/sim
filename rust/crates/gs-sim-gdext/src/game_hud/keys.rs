//! What a HUD line says that only the settings can answer: the name of a bound key, a player's limit. A line is drawn
//! every frame and its words change when somebody rebinds or is given a role, so the game's script is asked four times
//! a second and the answer is kept between.
use godot::classes::Time;
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

const AGAIN_MSEC: u64 = 250;
/// More lines than one HUD asks about; past it the kept answers start over (a HUD of an earlier map leaves its own).
const KEPT: usize = 256;

struct Said {
    at: u64,
    words: Variant,
}

thread_local! {
    static SAID: RefCell<HashMap<(i64, String), Said>> = RefCell::new(HashMap::new());
}

/// What `ask` says to `args` for `hud`'s line `about`, asked again when the kept answer is a quarter second old.
/// Nothing is borrowed while the script runs.
pub(crate) fn said(hud: &Gd<Object>, ask: &Callable, about: &str, args: &[Variant]) -> Variant {
    let now = Time::singleton().get_ticks_msec();
    let slot = (hud.instance_id().to_i64(), about.to_owned());
    let kept = SAID.with_borrow(|all| {
        all.get(&slot)
            .filter(|said| now.saturating_sub(said.at) < AGAIN_MSEC)
            .map(|said| said.words.clone())
    });
    if let Some(words) = kept {
        return words;
    }
    let words = ask.call(args);
    SAID.with_borrow_mut(|all| {
        if all.len() >= KEPT {
            all.clear();
        }
        all.insert(
            slot,
            Said {
                at: now,
                words: words.clone(),
            },
        );
    });
    words
}
