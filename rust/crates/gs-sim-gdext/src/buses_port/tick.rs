//! `GSSimBusesTick`: everybody's movement tick of Buses from Hell (`BfhRows.tick`), one call a tick.
//!
//! The walk itself is gs-player-controller's roster rows; this is what the game adds round it: whose body moves, the prop
//! or toy that carries them after the move, and the hammers' clocks.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node;
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::playlot_port::after_move::{self, Feet};
use crate::playlot_port::object;
use crate::stock::Stock;

names!(Keys {
    advance,
    after_rows,
    after_tick = "_on_simulated",
    before_tick,
    carried_metres,
    carry,
    controller,
    cooldown,
    grounds,
    hammer,
    mass_kg,
    on,
    position,
    riding,
    sampler,
    spawner = "_spawner",
    state,
    tick,
    tick_rate,
    toys,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The rows' `After` values.
const AFTER_NEVER: u8 = 0;
const AFTER_ALWAYS: u8 = 1;
const AFTER_NEW_GROUND: u8 = 2;

const BEFORE: u32 = 1;
const AFTER: u32 = 2;
static PLAYERS: Stock = Stock::new("bfh_player.gd", &["before_tick", "_on_simulated"]);
static HAMMERS: Stock = Stock::new("bfh_hammer.gd", &["advance"]);

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBusesTick {
    _base: Base<RefCounted>,
}

/// Whether this body moves itself this tick.
fn moves(k: &Keys, player: &Gd<Object>) -> bool {
    let frozen = player
        .clone()
        .try_cast::<Node>()
        .is_ok_and(|node| node.is_inside_tree() && !node.can_process());
    !frozen && !read::<bool>(player, &k.riding)
}

/// Whether this body moves itself this tick, its command taken first. The person at this machine is asked in script, where
/// their keys are read.
fn goes(k: &Keys, player: &mut Gd<Object>, own: u32, delta: f64) -> bool {
    if own & BEFORE == 0 && held::<Object>(player, &k.sampler).is_none() {
        return moves(k, player);
    }
    #[cfg(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank"
    ))]
    if own & BEFORE == 0 && PLAYERS.extends(player) {
        return super::world::before(player, delta);
    }
    let asked = player.call(&k.before_tick, &[delta.to_variant()]);
    asked.booleanize()
}

/// The node on its feet, then the prop or toy that carries them, written into the state as well since the next move starts
/// from it. True when what they stand on carries nobody.
#[allow(clippy::cast_precision_loss)] // a tick rate
fn settle(k: &Keys, player: &mut Gd<Object>, state: &mut Gd<Object>) -> bool {
    let Some(feet) = Feet::of(state) else {
        return true;
    };
    after_move::place(player, feet.at);
    let Some(carry) = held::<Object>(player, &k.carry) else {
        return true;
    };
    let ground = after_move::instance(feet.ground);
    if held::<Object>(&carry, &k.toys).is_none()
        && after_move::CARRY.own(&carry) == 0
        && ground
            .as_ref()
            .and_then(|g| after_move::prop_under(&held::<Object>(&carry, &k.spawner)?, g))
            .is_none()
    {
        return true;
    }
    let step = 1.0 / read::<i64>(player, &k.tick_rate).max(1) as f64;
    let mass = read::<f64>(player, &k.mass_kg);
    let lift = after_move::surf(&carry, feet.at, mass, step, ground.as_ref(), feet.ground);
    if lift != Vector3::ZERO {
        let at = feet.at + lift;
        write(state, &k.position, at);
        after_move::place(player, at);
        let carried = read::<f64>(player, &k.carried_metres) + f64::from(lift.length());
        write(player, &k.carried_metres, carried);
    }
    false
}

pub(super) fn cool_hammer(hammer: &mut Gd<Object>, delta: f64) {
    KEYS.with(|keys| cool(keys, hammer, delta));
}

/// `BfhHammer.advance`.
fn cool(k: &Keys, hammer: &mut Gd<Object>, delta: f64) {
    if HAMMERS.own(hammer) != 0 {
        hammer.call(&k.advance, &[delta.to_variant()]);
        return;
    }
    let left = read::<f64>(hammer, &k.cooldown);
    if left != 0.0 {
        write(hammer, &k.cooldown, (left - delta).max(0.0));
    }
}

#[godot_api]
impl GSSimBusesTick {
    /// Ticks everybody `seated`, one row each of `rows` (`GSFpsRosterRows`).
    #[func]
    pub(crate) fn tick(&self, mut rows: Gd<Object>, seated: AnyArray, number: i64, delta: f64) {
        crate::calls::hit("GSSimBusesTick.tick");
        KEYS.with(|k| {
            let mut everybody: Vec<Option<Gd<Object>>> =
                seated.iter_shared().map(|v| object(&v)).collect();
            let mut on = vec![0_u8; everybody.len()];
            let mut after = vec![AFTER_NEVER; everybody.len()];
            let mut owns = vec![0_u32; everybody.len()];
            for (row, player) in everybody.iter_mut().enumerate() {
                let Some(player) = player else { continue };
                let own = PLAYERS.own(player);
                owns[row] = own;
                on[row] = u8::from(goes(k, player, own, delta));
                after[row] = match held::<Object>(player, &k.carry) {
                    _ if own & AFTER != 0 => AFTER_ALWAYS,
                    None => AFTER_NEVER,
                    Some(carry) if held::<Object>(&carry, &k.toys).is_some() => AFTER_ALWAYS,
                    Some(_) => AFTER_NEW_GROUND,
                };
            }
            write(&mut rows, &k.on, PackedByteArray::from(on.as_slice()));
            write(
                &mut rows,
                &k.after_rows,
                PackedByteArray::from(after.as_slice()),
            );
            #[cfg(all(
                feature = "buses",
                feature = "vehicle",
                feature = "playlot",
                feature = "motor",
                feature = "volumes",
                feature = "events",
                feature = "players",
                feature = "weapon",
                feature = "present",
                feature = "killview",
                feature = "hull_view",
                feature = "rank"
            ))]
            let due = super::world::lanes(&mut rows, number, delta);
            #[cfg(not(all(
                feature = "buses",
                feature = "vehicle",
                feature = "playlot",
                feature = "motor",
                feature = "volumes",
                feature = "events",
                feature = "players",
                feature = "weapon",
                feature = "present",
                feature = "killview",
                feature = "hull_view",
                feature = "rank"
            )))]
            let due = rows
                .call(&k.tick, &[number.to_variant(), delta.to_variant()])
                .try_to::<PackedInt64Array>()
                .unwrap_or_default();

            if !due.is_empty() {
                let mut grounds = read::<PackedInt64Array>(&rows, &k.grounds);
                for row in due
                    .as_slice()
                    .iter()
                    .filter_map(|row| usize::try_from(*row).ok())
                {
                    let Some(player) = everybody.get_mut(row).and_then(Option::as_mut) else {
                        continue;
                    };
                    let Some(mut state) = held::<Object>(player, &k.controller)
                        .and_then(|c| held::<Object>(&c, &k.state))
                    else {
                        continue;
                    };
                    if owns[row] & AFTER != 0 {
                        player.call(&k.after_tick, &[number.to_variant(), state.to_variant()]);
                    } else if settle(k, player, &mut state)
                        && let Some(feet) = Feet::of(&state)
                        && let Some(slot) = grounds.as_mut_slice().get_mut(row)
                    {
                        *slot = feet.ground;
                    }
                }
                write(&mut rows, &k.grounds, grounds);
            }

            for (row, player) in everybody.iter().enumerate() {
                if on[row] != 0
                    && let Some(mut hammer) =
                        player.as_ref().and_then(|p| held::<Object>(p, &k.hammer))
                {
                    cool(k, &mut hammer, delta);
                }
            }
        });
    }

    /// Ticks each of `players` through its own controller, where the rows do not run: a mirror, or `native_walk` off.
    #[func]
    pub(crate) fn each(&self, players: AnyDictionary, number: i64, delta: f64) {
        crate::calls::hit("GSSimBusesTick.each");
        KEYS.with(|k| {
            for (_, player) in players.iter_shared() {
                let Some(mut player) = object(&player) else {
                    continue;
                };
                let own = PLAYERS.own(&player);
                if !goes(k, &mut player, own, delta) {
                    continue;
                }
                if let Some(controller) = held::<Object>(&player, &k.controller) {
                    crate::controller_turn::tick(&controller, number, delta);
                }
                if let Some(mut hammer) = held::<Object>(&player, &k.hammer) {
                    cool(k, &mut hammer, delta);
                }
            }
        });
    }

    /// One controller's `simulated` (a client's replay, a world without the rows).
    #[func]
    fn after_move(&self, player: Option<Gd<Object>>, state: Option<Gd<Object>>) {
        crate::calls::hit("GSSimBusesTick.after_move");
        if let (Some(mut player), Some(mut state)) = (player, state) {
            KEYS.with(|k| settle(k, &mut player, &mut state));
        }
    }

    /// The same as a controller's `simulated` handler, bound to the player it moves. A player's class with its own
    /// `_on_simulated` is asked instead.
    #[func]
    fn moved(&self, tick: i64, state: Option<Gd<Object>>, player: Option<Gd<Object>>) {
        crate::calls::hit("GSSimBusesTick.moved");
        let (Some(mut player), Some(mut state)) = (player, state) else {
            return;
        };
        if PLAYERS.own(&player) & 2 != 0 {
            player.call("_on_simulated", vslice![tick, state]);
        } else {
            KEYS.with(|k| settle(k, &mut player, &mut state));
        }
    }
}
