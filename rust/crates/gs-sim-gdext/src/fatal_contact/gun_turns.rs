//! `GSSimFcGunTurns`: what Fatal Contact's roster (`fc_rust_weapons.gd`) does around `GSSimWorld.turns`: the states a
//! script wrote, the turns left to script, the weapon a client fired, the health the turn healed twice, the rigs' clocks,
//! and the end of every turn that used something or went to script.
//!
//! Every method borrows this object shared: a script's turn and `used` run code that may ask it something.

use crate::names::{held, names, read, write};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

type Obj = Gd<Object>;
static HEALTH: crate::stock::Stock = crate::stock::Stock::new("gs_health.gd", &["is_protected"]);
static PLAYER: crate::stock::Stock = crate::stock::Stock::new("fc_player_sim.gd", &["owed_turn"]);

fn owed_turn(player: &mut Obj, tick: i64) -> Option<Obj> {
    if PLAYER.extends(player)
        && PLAYER.own(player) == 0
        && let Ok(class) = player.get("FcOwnTick").try_to::<Obj>()
        && let Ok(own) = class
            .get("native")
            .try_to::<Gd<crate::own_tick::GSSimOwnTick>>()
    {
        return own.bind().owed(player.clone(), tick).try_to().ok();
    }
    player.call("owed_turn", &vslice![tick]).try_to().ok()
}

/// Flags of `GSSimRosterGuns.look` and of its `throwers`.
const DIRTY: i32 = 1;
const OTHER_RULES: i32 = 2;
const FIRED: i32 = 4;
const IN_HAND: i32 = 1;
/// `GSWeaponCommand.BUTTON_ATTACK`.
const ATTACK: i64 = 1;
/// Columns of a `GSSimWorld` clock row the rig keeps.
const BASH_READY: usize = 16;
const FIRE_SEQ: usize = 17;
const FIRE_KIND: usize = 18;
const SWITCH_TICK: usize = 21;
const SWITCH_FROM: usize = 22;
/// Columns of a `GSSimWorld.fired` row: how far down the sights, and a quickscope.
const ADS: usize = 27;
const QUICK: usize = 28;

names!(Keys {
    controller,
    state,
    motor,
    batch_dirty,
    batch_slot,
    batch_slot_state,
    batch_slot_owner,
    batch_slot_position,
    batch_slot_velocity,
    slot_push,
    _f,
    position,
    velocity,
    _command,
    buttons,
    slot,
    arsenal,
    weapons,
    health,
    settle_in_hand,
    set_fired_with,
    fire_weapon,
    state_row,
    _table,
    _health,
    owns_regen,
    regen_at,
    write_vitals,
    alive,
    max_health,
    armour,
    last_damage_tick,
    _bash_ready_tick,
    fire_seq,
    fire_kind,
    _switch_seen_tick,
    _switch_seen_from,
    owed_turn,
    lane_stale,
    _late_behind_now,
    _last_tick,
    _previous_command,
    is_protected,
    used,

    id,
    add_event,
    kind,
    shot,
    shots,
    ads_progress,
    quickscope,
    bashed,
    set,
    append,
    new,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub(crate) struct GSSimFcGunTurns {
    /// Who struck in this tick's turns ([method rig_in]).
    struck: RefCell<HashSet<i64>>,
    /// Native turns [method finish] has ended.
    ended: Cell<i64>,
}

#[godot_api]
impl GSSimFcGunTurns {
    /// Before the turns: forgets the last strikes and writes the motor's row of every state a script wrote.
    /// [param flags] are `GSSimRosterGuns.look`'s pairs over [param ordered].
    #[func]
    pub(crate) fn begin(&self, ordered: AnyArray, flags: PackedInt32Array) {
        crate::calls::hit("GSSimFcGunTurns.begin");
        self.struck.borrow_mut().clear();
        KEYS.with(|k| {
            for pair in flags.as_slice().as_chunks::<2>().0 {
                if pair[1] & DIRTY != 0
                    && let Some(player) = object(&ordered, pair[0])
                {
                    push_state(k, &player);
                }
            }
        });
    }

    /// Marks in [param by_script] the turns gs-sim cannot take: other sprint rules than the first player's, the
    /// [param gone] (`GSSimRosterGuns.unseated`) and a grenade in hand ([param throwers], its pairs). Returns whether
    /// anybody has other rules.
    #[func]
    pub(crate) fn screen(
        &self,
        ids: PackedInt64Array,
        flags: PackedInt32Array,
        gone: PackedInt64Array,
        throwers: PackedInt32Array,
        by_script: AnyDictionary,
    ) -> bool {
        crate::calls::hit("GSSimFcGunTurns.screen");
        let ids = ids.as_slice();
        let marked = |pairs: &PackedInt32Array, bit: i32| -> Vec<i64> {
            pairs
                .as_slice()
                .as_chunks::<2>()
                .0
                .iter()
                .filter(|p| p[1] & bit != 0)
                .filter_map(|p| ids.get(p[0] as usize).copied())
                .collect()
        };
        let other = marked(&flags, OTHER_RULES);
        KEYS.with(|k| {
            mark(k, &by_script, other.iter().copied());
            mark(k, &by_script, gone.as_slice().iter().copied());
            mark(k, &by_script, marked(&throwers, IN_HAND).into_iter());
        });
        !other.is_empty()
    }

    /// Tells [param world] which weapon each shooter's client fired, only where the arsenal can settle one in hand.
    /// [param numbers] holds the definitions' numbers by weapon id, [param wire] the ids a client's index counts from 1.
    #[func]
    pub(crate) fn settle(
        &self,
        mut world: Obj,
        ids: PackedInt64Array,
        ordered: AnyArray,
        flags: PackedInt32Array,
        numbers: AnyDictionary,
        wire: AnyArray,
    ) {
        crate::calls::hit("GSSimFcGunTurns.settle");
        KEYS.with(|k| {
            for pair in flags.as_slice().as_chunks::<2>().0 {
                if pair[1] & FIRED == 0 {
                    continue;
                }
                let (Some(player), Some(&id)) = (
                    object(&ordered, pair[0]),
                    ids.as_slice().get(pair[0] as usize),
                ) else {
                    continue;
                };
                let pressed = held::<Object>(&player, &k._command)
                    .is_some_and(|c| read::<i64>(&c, &k.buttons) & ATTACK != 0);
                let settles = pressed
                    && held::<Object>(&player, &k.arsenal)
                        .is_some_and(|a| a.has_method(&k.settle_in_hand));
                let index = read::<i64>(&player, &k.fire_weapon);
                if !settles || index < 1 {
                    continue;
                }
                let number = wire
                    .get(index as usize - 1)
                    .and_then(|weapon| numbers.get(&weapon))
                    .and_then(|n| n.try_to::<i64>().ok())
                    .unwrap_or(-1);
                if number >= 0 {
                    #[cfg(feature = "world")]
                    if let Ok(mut native) = world.clone().try_cast::<crate::world::GSSimWorld>() {
                        native.bind_mut().set_fired_with(id, number);
                        continue;
                    }
                    world.call(&k.set_fired_with, &vslice![id, number]);
                }
            }
        });
    }

    /// The world's turn regenerates the bound row too, after the player's own turn did (`FcPlayerRow.step_regen`): the row
    /// goes back to the health node's value before a shot reads it, or everyone would heal twice a tick. [param healed]
    /// is `GSSimWorld.healed`: id and health.
    #[func]
    pub(crate) fn undo_regen(&self, healed: PackedFloat64Array, players: AnyDictionary) {
        crate::calls::hit("GSSimFcGunTurns.undo_regen");
        KEYS.with(|k| {
            for pair in healed.as_slice().as_chunks::<2>().0 {
                let row = players
                    .get(&(pair[0] as i64).to_variant())
                    .and_then(|p| p.try_to::<Obj>().ok())
                    .and_then(|p| held::<Object>(&p, &k.state_row));
                if let Some(row) = row {
                    push_vitals(k, row);
                }
            }
        });
    }

    /// Marks the players of [param owed] and of [param scripted] (pairs, the id first) in [param by_script].
    #[func]
    pub(crate) fn owe(
        &self,
        owed: PackedInt64Array,
        scripted: PackedInt64Array,
        by_script: AnyDictionary,
    ) {
        crate::calls::hit("GSSimFcGunTurns.owe");
        KEYS.with(|k| {
            mark(k, &by_script, owed.as_slice().iter().copied());
            mark(
                k,
                &by_script,
                scripted.as_slice().as_chunks::<2>().0.iter().map(|p| p[0]),
            );
        });
    }

    /// Takes the rig's clocks out of the row a turn left, for `GSSimWorld.write_back`: [param players] is bound behind
    /// the two it is called with.
    #[func]
    fn rig_in(&self, id: i64, clocks: PackedFloat64Array, players: AnyDictionary) {
        crate::calls::hit("GSSimFcGunTurns.rig_in");
        let clocks = clocks.as_slice();
        if clocks.len() <= SWITCH_FROM {
            return;
        }
        KEYS.with(|k| {
            let Some(mut player) = players
                .get(&id.to_variant())
                .and_then(|p| p.try_to::<Obj>().ok())
            else {
                return;
            };
            let Some(mut rig) = held::<Object>(&player, &k.weapons) else {
                return;
            };
            let ready = clocks[BASH_READY] as i64;
            if ready != read::<i64>(&rig, &k._bash_ready_tick) {
                self.struck.borrow_mut().insert(id);
                write(&mut rig, &k._bash_ready_tick, ready);
            }
            write(&mut rig, &k.fire_seq, clocks[FIRE_SEQ] as i64);
            write(&mut rig, &k.fire_kind, clocks[FIRE_KIND] as i64);
            write(
                &mut player,
                &k._switch_seen_tick,
                clocks[SWITCH_TICK] as i64,
            );
            write(
                &mut player,
                &k._switch_seen_from,
                clocks[SWITCH_FROM] as i64,
            );
        });
    }

    /// Ends the turns at the indices [param left] of the tick's order: a script's own turn is taken, a native one leaves
    /// its rig as the script turn would and says what was used. What the game has to post is appended to
    /// [param posted] (`[moves, outcomes]`); the ids come back, for a packed array is a copy. [param guns] is
    /// the exporter, [param fired] `GSSimWorld.fired`, [param at] each player's row in it, [param blank] the outcome's
    /// script, for a protected player who used nothing.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish(
        &self,
        left: PackedInt32Array,
        ids: PackedInt64Array,
        roster: AnyArray,
        tick: i64,
        by_script: AnyDictionary,
        outcomes: AnyDictionary,
        at: AnyDictionary,
        fired: PackedFloat64Array,
        mut guns: Obj,
        mut blank: Obj,
        posted: AnyArray,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFcGunTurns.finish");
        let mut out = PackedInt64Array::new();
        let (Some(ordered), Some(moves), Some(post_moves), Some(post_outcomes)) = (
            list(&roster, 0),
            list(&roster, 1),
            posted.get(0),
            posted.get(1),
        ) else {
            return out;
        };
        KEYS.with(|k| {
            for &i in left.as_slice() {
                let (Some(player), Some(&id)) =
                    (object(&ordered, i), ids.as_slice().get(i as usize))
                else {
                    continue;
                };
                let key = id.to_variant();
                let mut outcome = if by_script.contains_key(&key) {
                    let mut p = player.clone();
                    let took = owed_turn(&mut p, tick);
                    crate::gs_weapon::seat::lane_stale(&mut guns, id);
                    took
                } else {
                    self.ended.set(self.ended.get() + 1);
                    let used = outcomes
                        .get(&key)
                        .and_then(|o| o.try_to::<Option<Obj>>().ok())
                        .flatten();
                    settle_rig(k, player.clone(), tick);
                    if let Some(outcome) = used.as_ref().filter(|o| read::<bool>(o, &k.used)) {
                        let row = at.get(&key).and_then(|r| r.try_to::<i64>().ok());
                        let strike = self.struck.borrow().contains(&id);
                        say_used(k, &player, outcome.clone(), row, fired.as_slice(), strike);
                    }
                    used
                };
                if outcome.is_none() {
                    let guarded = held::<Object>(&player, &k.health).is_some_and(|mut h| {
                        if HEALTH.extends(&h) && HEALTH.own(&h) == 0 {
                            return h.get("invulnerable").booleanize()
                                || tick <= h.get("invulnerable_until_tick").to::<i64>();
                        }
                        h.call(&k.is_protected, &[tick.to_variant()])
                            .try_to()
                            .unwrap_or(false)
                    });
                    if !guarded {
                        continue;
                    }
                    outcome = blank.call(&k.new, &[]).try_to().ok();
                }
                let Some(outcome) = outcome else { continue };
                out.push(id);
                post_moves.call(&k.append, &[moves.at(i as usize)]);
                post_outcomes.call(&k.append, &[outcome.to_variant()]);
            }
        });
        out
    }

    /// Native turns [method finish] has ended since the last call.
    #[func]
    pub(crate) fn take_ended(&self) -> i64 {
        crate::calls::hit("GSSimFcGunTurns.take_ended");
        self.ended.take()
    }

    /// The exporter's copies of all of [param players] are out of date: an unbatched tick, whose turns the script took.
    #[func]
    pub(crate) fn all_stale(&self, players: AnyDictionary, mut guns: Obj) {
        crate::calls::hit("GSSimFcGunTurns.all_stale");
        KEYS.with(|k| {
            for id in players.keys_array().iter_shared() {
                crate::gs_weapon::seat::lane_stale(&mut guns, id.to::<i64>());
            }
        });
    }
}

fn object(of: &AnyArray, at: i32) -> Option<Obj> {
    of.get(at as usize)?.try_to::<Option<Obj>>().ok().flatten()
}

fn list(of: &AnyArray, at: usize) -> Option<AnyArray> {
    of.get(at)?.try_to().ok()
}

fn mark(k: &Keys, by_script: &AnyDictionary, ids: impl Iterator<Item = i64>) {
    let mut into = None;
    for id in ids {
        into.get_or_insert_with(|| by_script.to_variant())
            .call(&k.set, &[id.to_variant(), true.to_variant()]);
    }
}

/// The motor's row of a state a script wrote. The row is the state then, so the mark goes: a state left marked never told
/// gs-sim of a later write, and after a map change (a new motor, the row kept) the snapshots and the rewind held the old
/// place for good.
fn push_state(k: &Keys, player: &Obj) {
    let Some(controller) = held::<Object>(player, &k.controller) else {
        return;
    };
    let (Some(mut state), Some(mut motor)) = (
        held::<Object>(&controller, &k.state),
        held::<Object>(&controller, &k.motor),
    ) else {
        return;
    };
    let slot = read::<i64>(&motor, &k.batch_slot);
    if !read::<bool>(&state, &k.batch_dirty)
        || slot < 0
        || held::<Object>(&motor, &k.batch_slot_state) != Some(state.clone())
    {
        return;
    }
    let Some(mut owner) = held::<Object>(&motor, &k.batch_slot_owner) else {
        return;
    };
    if let Ok(mut batch) = owner.clone().try_cast::<crate::batch::GSSimMotorBatch>() {
        batch.bind_mut().slot_push(slot, state.get(&k._f).to());
    } else {
        owner.call(&k.slot_push, &[slot.to_variant(), state.get(&k._f)]);
    }
    write(&mut state, &k.batch_dirty, false);
    let (position, velocity) = (state.get(&k.position), state.get(&k.velocity));
    motor.set(&k.batch_slot_position, &position);
    motor.set(&k.batch_slot_velocity, &velocity);
}

/// `FcPlayerRow.push_vitals`.
fn push_vitals(k: &Keys, mut row: Obj) {
    let slot = read::<i64>(&row, &k.slot);
    if slot < 0 {
        return;
    }
    let (Some(mut table), Some(health)) = (
        held::<Object>(&row, &k._table),
        held::<Object>(&row, &k._health),
    ) else {
        return;
    };
    let vitals = [
        slot.to_variant(),
        health.get(&k.alive),
        health.get(&k.health),
        health.get(&k.max_health),
        health.get(&k.armour),
        health.get(&k.last_damage_tick),
    ];
    #[cfg(feature = "events")]
    if let Ok(mut native) = table
        .clone()
        .try_cast::<crate::player_state::GSSimPlayerState>()
    {
        native.bind_mut().write_vitals(
            slot,
            vitals[1].booleanize(),
            vitals[2].to(),
            vitals[3].to(),
            vitals[4].to(),
            vitals[5].to(),
        );
        if read::<bool>(&row, &k.owns_regen) {
            write(&mut row, &k.regen_at, native.bind().regen_at(slot));
        }
        return;
    }
    table.call(&k.write_vitals, &vitals);
    if read::<bool>(&row, &k.owns_regen) {
        let next = table.call(&k.regen_at, &[slot.to_variant()]);
        row.set(&k.regen_at, &next);
    }
}

/// What a turn the script did not take leaves on the player and its rig.
fn settle_rig(k: &Keys, mut player: Obj, tick: i64) {
    write(&mut player, &k.fire_weapon, 0_i64);
    write(&mut player, &k._late_behind_now, 0_i64);
    let (Some(mut rig), Some(command)) = (
        held::<Object>(&player, &k.weapons),
        held::<Object>(&player, &k._command),
    ) else {
        return;
    };
    write(&mut rig, &k._last_tick, tick);
    if let Some(mut before) = held::<Object>(&rig, &k._previous_command) {
        before.set(&k.buttons, &command.get(&k.buttons));
        before.set(&k.slot, &command.get(&k.slot));
    } else {
        crate::gs_weapon::keep_command(rig, &command);
    }
}

/// What the arsenal and the rig say when a weapon is used. The rig counts the use, and the turn already has.
fn say_used(
    k: &Keys,
    player: &Obj,
    mut outcome: Obj,
    row: Option<i64>,
    fired: &[f64],
    strike: bool,
) {
    let (Some(mut rig), Some(arsenal)) = (
        held::<Object>(player, &k.weapons),
        held::<Object>(player, &k.arsenal),
    ) else {
        return;
    };
    let (seq, kind) = (rig.get(&k.fire_seq), rig.get(&k.fire_kind));
    if strike {
        let def = crate::held_slot::current_def(&arsenal).try_to::<Option<Obj>>();
        let weapon = def
            .ok()
            .flatten()
            .map(|d| d.get(&k.id).stringify())
            .unwrap_or_default();
        let mut event = VarDictionary::new();
        event.set(&"event".to_variant(), &"bash".to_variant());
        event.set(&"weapon".to_variant(), &weapon.to_variant());
        outcome
            .get("events")
            .to::<Array<VarDictionary>>()
            .push(&event);
    } else {
        let shot = read::<StringName>(&outcome, &k.kind) == k.shot;
        let cells = row.and_then(|at| fired.get(at as usize..at as usize + QUICK + 1));
        if let (true, Some(cells)) = (shot, cells) {
            let shots = outcome.get(&k.shots).try_to::<AnyArray>();
            for shot in shots.iter().flat_map(|s| s.iter_shared()) {
                if let Ok(mut shot) = shot.try_to::<Obj>() {
                    shot.set_meta(&k.ads_progress, &cells[ADS].to_variant());
                    shot.set_meta(&k.quickscope, &(cells[QUICK] != 0.0).to_variant());
                }
            }
        }
        arsenal.emit_signal(&k.used, &[outcome.to_variant()]);
    }
    crate::gs_weapon::record_use(rig.clone(), &outcome);
    rig.set(&k.fire_seq, &seq);
    rig.set(&k.fire_kind, &kind);
    if strike {
        rig.emit_signal(&k.bashed, &[outcome.to_variant()]);
    }
}
