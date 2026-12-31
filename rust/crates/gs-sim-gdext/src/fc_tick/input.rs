//! A player's keys before its controller ticks: the weapon drops and the knives, left out while neither has anything to
//! do, and the stride of the roster's activity notes.

use std::cell::RefCell;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::probe::Probe;
use super::{as_object, drop_input, float, global, int, object, path};
use crate::names::{held, names, read, read_dict, write};

pub(super) const USE: i64 = 1 << 3;
pub(super) const DROP: i64 = 1 << 7;
const AIM: i64 = 1 << 8;
const KEYS_READ: i64 = DROP | USE | AIM;

names!(Keys {
    is_authority, knives, weapon_drops, rules, auto_pickup, count, buttons, input_idle, input_held, windup, drop_held,
    use_held, use_retry, keys_idle, keys_ran, input, charge_of, input_fast, wiring = "FcWeaponDropWiring",
});

thread_local! {
    static KEYS: Keys = Keys::default();
    /// The knives last seen and whether they are gs-weapon's own script.
    static KNIVES: RefCell<Option<(InstanceId, bool)>> = const { RefCell::new(None) };
}

/// Ticks between two notes of a player's activity: the server's, never over a quarter of the idle threshold.
pub(super) fn activity_stride(game: &Gd<Object>) -> i64 {
    let every = int(&game.get("activity_every"));
    let threshold = path(game, &["match_node", "config"]).map_or(0, |config| {
        (float(&config.get("idle_seconds")) * int(&config.get("tick_rate")) as f64) as i64
    });
    every.min(threshold / 4).max(1).min(every.max(1))
}

/// Whether a dropped weapon may be picked up or thrown under the game's mode.
pub(crate) fn drops_allowed(game: &Gd<Object>) -> bool {
    if !object(game, "weapon_drop_rules").is_some_and(|r| r.get("enabled").booleanize()) {
        return false;
    }
    if game.get("gungame_weapon_drops").booleanize() {
        return true;
    }
    object(game, "mode").is_none_or(|mode| mode.get("gun_game").call("is_empty", &[]).booleanize())
}

/// Whether a floor weapon waits for whoever walks over it.
fn floor_waits(k: &Keys, game: &Gd<Object>) -> bool {
    let Some(mut drops) = held::<Object>(game, &k.weapon_drops) else {
        return false;
    };
    #[cfg(feature = "weapon")]
    let count = crate::weapon_ticks::drops::count(&mut drops);
    #[cfg(not(feature = "weapon"))]
    let count = int(&drops.call(&k.count, &[]));
    count > 0
        && held::<Object>(&drops, &k.rules).is_some_and(|rules| read(&rules, &k.auto_pickup))
        && drops_allowed(game)
}

fn input_fast(k: &Keys, game: &Gd<Object>) -> bool {
    held::<Object>(game, &k.wiring).is_some_and(|wiring| read(&wiring, &k.input_fast))
}

fn stock_knives(knives: &Gd<Object>) -> bool {
    let id = knives.instance_id();
    if let Some((seen, stock)) = KNIVES.with(|k| *k.borrow())
        && seen == id
    {
        return stock;
    }
    let stock = as_object(&knives.get_script().to_variant())
        .is_some_and(|script| global("GSWeaponKnives").is_some_and(|own| own == script));
    KNIVES.with(|k| *k.borrow_mut() = Some((id, stock)));
    stock
}

/// What every player's idle keys share: the stock knives, and no floor weapon to pick up.
pub(super) fn keys_rest(game: &Gd<Object>) -> bool {
    KEYS.with(|k| {
        read(game, &k.is_authority)
            && input_fast(k, game)
            && held::<Object>(game, &k.knives).is_none_or(|knives| stock_knives(&knives))
            && !floor_waits(k, game)
    })
}

/// Whether the drop keys have nothing to do for `id`: no edge, no pending retry and no floor weapon to auto-pick.
fn drops_idle(k: &Keys, game: &Gd<Object>, id: &Variant, buttons: i64) -> bool {
    if buttons & (DROP | USE) != 0 || !input_fast(k, game) || !read::<bool>(game, &k.is_authority) {
        return false;
    }
    let pending = |name| {
        let table: AnyDictionary = read_dict(game, name);
        !table.is_empty() && table.contains_key(id)
    };
    !pending(&k.drop_held)
        && !pending(&k.use_held)
        && !pending(&k.use_retry)
        && !floor_waits(k, game)
}

fn add(game: &mut Gd<Object>, counter: &StringName) {
    let now: i64 = read(game, counter);
    write(game, counter, now + 1);
}

/// Player `id`'s drop keys and knife, then its command pair as it came; `None` when it has no command to tick with.
pub(super) fn batched_input(
    game: &Gd<Object>,
    id: &Variant,
    player: &Gd<Object>,
    pair: &AnyArray,
    charge: bool,
    probe: &mut Probe,
) -> Option<AnyArray> {
    KEYS.with(|k| {
        let mut game = game.clone();
        let mut player = player.clone();
        let mut lap = probe.lap_start();
        let command = |at: usize, class| match pair.get(at) {
            Some(command) => as_object(&command),
            None => global(class).and_then(|mut class| as_object(&class.call("new", &[]))),
        };
        let own_move = command(0, "GSFpsCommand");
        let fire = command(1, "GSWeaponCommand");
        // Read before the knives, which clear the aim key they take.
        let buttons = fire.as_ref().map(|fire| read::<i64>(fire, &k.buttons));
        let down = buttons.map_or(-1, |buttons| buttons & KEYS_READ);
        let idle = pair.len() > 1
            && down >= 0
            && (if down == 0 {
                read(&player, &k.input_idle)
            } else {
                read::<i64>(&player, &k.input_held) == down
            })
            && keys_rest(&game);
        if idle {
            add(&mut game, &k.keys_idle);
        } else {
            add(&mut game, &k.keys_ran);
            if let (Some(fire), true) = (&fire, pair.len() > 1)
                && !drops_idle(k, &game, id, down)
            {
                drop_input::input(&mut game, id, &player, fire, down);
            }
            lap = probe.lap("pp_drop", lap);
            if let Some(mut knives) = held::<Object>(&game, &k.knives) {
                #[cfg(all(feature = "weapon", feature = "present"))]
                let windup = crate::knives::command(
                    &mut knives,
                    id.to(),
                    player.clone(),
                    fire.clone(),
                    charge,
                );
                #[cfg(not(all(feature = "weapon", feature = "present")))]
                let windup = {
                    knives.call(
                        &k.input,
                        &[id.clone(), player.to_variant(), fire.to_variant()],
                    );
                    if charge {
                        float(&knives.call(&k.charge_of, std::slice::from_ref(id)))
                    } else {
                        -1.0
                    }
                };
                write(&mut player, &k.windup, windup);
            }
            lap = probe.lap("pp_knife", lap);
            let rests = float(&player.get(&k.windup)) < 0.0
                && !read_dict(&game, &k.use_retry).contains_key(id);
            write(&mut player, &k.input_idle, rests && down == 0);
            write(
                &mut player,
                &k.input_held,
                if rests && down == AIM { AIM } else { 0 },
            );
        }
        let (own_move, fire) = (own_move?, fire?);
        probe.lap("pp_note", lap);
        if pair.len() == 2 {
            return Some(pair.clone());
        }
        let made: VarArray = varray![&own_move, &fire];
        made.to_variant().try_to::<AnyArray>().ok()
    })
}
