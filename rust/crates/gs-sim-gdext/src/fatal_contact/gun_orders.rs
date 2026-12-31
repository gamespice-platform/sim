//! `GSSimFcGunOrders`: the weapon turns ordered in one tick of Fatal Contact's roster (`fc_rust_weapons.gd`), in the order
//! the loop reached the players, and the rig's own clocks for an arsenal that goes over.
//!
//! Every method borrows this object shared: the roster asked for its orders is another gs-sim object of the same tick.

use crate::names::{held, names, read};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::cell::RefCell;

type Obj = Gd<Object>;

/// Columns of a `GSSimWorld` clock row the rig and its player keep: the first and the one after the last.
const RIG_FROM: usize = 14;
const RIG_TO: usize = 23;

names!(Keys {
    orders,
    append_array,
    controller,
    state,
    sprinting,
    weapons,
    _command,
    buttons,
    slot,
    yaw,
    pitch,
    _late_behind_now,
    _previous_command,
    _aim_ticks,
    _bash_ready_tick,
    fire_seq,
    fire_kind,
    _ads_progress,
    _ads_move,
    _switch_seen_tick,
    _switch_seen_from,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The orders of one tick, a row of ten numbers each.
#[derive(Default)]
struct Queue {
    rows: Vec<f64>,
    ids: Vec<i64>,
    players: VarArray,
    moves: VarArray,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub(crate) struct GSSimFcGunOrders {
    queue: RefCell<Queue>,
    /// The tick's `GSSimRosterTurn`, which orders turns of its own.
    roster: RefCell<Option<Obj>>,
}

#[godot_api]
impl GSSimFcGunOrders {
    /// The tick's `GSSimRosterTurn`: what it ordered goes before every order that comes after. Null for none.
    #[func]
    pub(crate) fn set_roster(&self, roster: Option<Obj>) {
        crate::calls::hit("GSSimFcGunOrders.set_roster");
        *self.roster.borrow_mut() = roster;
    }

    /// The body and head of [param player] are done: its weapon turn waits for the roster's.
    #[func]
    fn order(&self, id: i64, player: Obj, motion: Variant) {
        crate::calls::hit("GSSimFcGunOrders.order");
        self.ordered(id, &player, &motion);
    }

    /// The turns gs-sim ordered itself ([method GSSimRosterLeave.orders]).
    #[func]
    pub(crate) fn take(&self, orders: VarArray) {
        crate::calls::hit("GSSimFcGunOrders.take");
        self.drain();
        self.add(&orders);
    }

    /// The rows of every order so far, those of the roster included.
    #[func]
    pub(crate) fn rows(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimFcGunOrders.rows");
        self.drain();
        PackedFloat64Array::from(&self.queue.borrow().rows[..])
    }

    /// Who ordered, a player for each row.
    #[func]
    pub(crate) fn ids(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimFcGunOrders.ids");
        PackedInt64Array::from(&self.queue.borrow().ids[..])
    }

    /// Appends the players and their movement commands to the script's typed arrays, then forgets every order.
    #[func]
    pub(crate) fn hand_over(&self, players: Variant, moves: Variant) {
        crate::calls::hit("GSSimFcGunOrders.hand_over");
        let queue = self.queue.take();
        KEYS.with(|k| {
            players.call(&k.append_array, &[queue.players.to_variant()]);
            moves.call(&k.append_array, &[queue.moves.to_variant()]);
        });
    }

    /// Forgets every order.
    #[func]
    pub(crate) fn clear(&self) {
        crate::calls::hit("GSSimFcGunOrders.clear");
        self.queue.take();
    }

    /// The rig's own clocks of player [param id], columns 14 to 22 of a `GSSimWorld` clock row.
    #[func]
    pub(crate) fn rig_out(
        &self,
        id: i64,
        mut clocks: PackedFloat64Array,
        players: AnyDictionary,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFcGunOrders.rig_out");
        let player = players
            .get(&id.to_variant())
            .and_then(|p| p.try_to::<Obj>().ok());
        if let Some(player) = player
            && clocks.len() >= RIG_TO
        {
            KEYS.with(|k| rig_clocks(k, &player, &mut clocks.as_mut_slice()[RIG_FROM..RIG_TO]));
        }
        clocks
    }
}

impl GSSimFcGunOrders {
    /// [method order] for a caller in gs-sim.
    pub(crate) fn ordered(&self, id: i64, player: &Obj, motion: &Variant) {
        self.drain();
        let row = KEYS.with(|k| order_row(k, id, player));
        let mut queue = self.queue.borrow_mut();
        queue.rows.extend(row);
        queue.ids.push(id);
        queue.players.push(&player.to_variant());
        queue.moves.push(motion);
    }

    /// Turns the roster ordered since the last one: every later order comes after them.
    fn drain(&self) {
        // Cloned out first: no borrow is held across the call.
        let roster = self.roster.borrow().clone();
        if let Some(mut roster) = roster {
            let orders = KEYS.with(|k| roster.call(&k.orders, &[]));
            self.add(&orders.try_to::<VarArray>().unwrap_or_default());
        }
    }

    /// [param orders]: rows, ids, players and movement commands, or nothing.
    fn add(&self, orders: &VarArray) {
        if orders.len() < 4 {
            return;
        }
        let rows: PackedFloat64Array = orders.at(0).try_to().unwrap_or_default();
        let ids: PackedInt64Array = orders.at(1).try_to().unwrap_or_default();
        let players: AnyArray = orders
            .at(2)
            .try_to()
            .unwrap_or_else(|_| crate::any_dict::no_array());
        let moves: AnyArray = orders
            .at(3)
            .try_to()
            .unwrap_or_else(|_| crate::any_dict::no_array());
        let mut queue = self.queue.borrow_mut();
        queue.rows.extend_from_slice(rows.as_slice());
        queue.ids.extend_from_slice(ids.as_slice());
        for player in players.iter_shared() {
            queue.players.push(&player);
        }
        for motion in moves.iter_shared() {
            queue.moves.push(&motion);
        }
    }
}

fn order_row(k: &Keys, id: i64, player: &Obj) -> [f64; 10] {
    let mut row = [id as f64, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -1.0, -1.0];
    if let Some(cmd) = held::<Object>(player, &k._command) {
        row[1] = read::<i64>(&cmd, &k.buttons) as f64;
        row[2] = read::<i64>(&cmd, &k.slot) as f64;
        // Always given (column 4): the state's own pitch column is not written by the native tick.
        row[5] = read(&cmd, &k.yaw);
        row[6] = read(&cmd, &k.pitch);
    }
    let state = held::<Object>(player, &k.controller).and_then(|c| held::<Object>(&c, &k.state));
    row[3] = f64::from(u8::from(
        state.is_some_and(|s| read::<bool>(&s, &k.sprinting)),
    ));
    row[7] = number(player, &k._late_behind_now);
    row
}

fn rig_clocks(k: &Keys, player: &Obj, out: &mut [f64]) {
    let Some(rig) = held::<Object>(player, &k.weapons) else {
        return;
    };
    let before = held::<Object>(&rig, &k._previous_command);
    out[0] = before.map_or(0.0, |c| number(&c, &k.buttons));
    out[1] = number(&rig, &k._aim_ticks);
    out[2] = number(&rig, &k._bash_ready_tick);
    out[3] = number(&rig, &k.fire_seq);
    out[4] = number(&rig, &k.fire_kind);
    out[5] = number(&rig, &k._ads_progress);
    out[6] = number(&rig, &k._ads_move);
    out[7] = number(player, &k._switch_seen_tick);
    out[8] = number(player, &k._switch_seen_from);
}

/// A property the script keeps as a whole number or a float.
fn number(of: &Obj, name: &StringName) -> f64 {
    let value = of.get(name);
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|n| n as f64))
        .unwrap_or(0.0)
}
