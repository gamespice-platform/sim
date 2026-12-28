//! `GSSimRosterWalk`: the per-player reads and marks around `GSSimPlayerState.run_walk`, over the players' own objects.
//! It also tells that table what changed on them since the last tick: weapon rows, commands and walk gates.

use crate::player_state::GSSimPlayerState;
use crate::roster_tick::{add, field, is, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::collections::HashMap;

/// The answers of `run_walk`.
const QUIET: f64 = 0.0;
const SETTLED: f64 = 2.0;
/// The answers of `tell`.
const REFUSED: i64 = -1;
const NOBODY: i64 = 0;
const TOLD: i64 = 1;
/// The bits of `how`: the host takes the cooling lane, and its lane rules are the wide ones.
const COOLING: i64 = 1;
const WIDE: i64 = 2;
/// A row's `_buttons` before its first command.
const UNTOLD: i64 = -2;
/// The buttons of the command before when there was none.
const NO_BUTTONS: i64 = -1;

macro_rules! names {
    ($name:ident: $($n:ident),* $(,)?) => {
        /// Script names read and written here, made once.
        pub(crate) struct $name { $($n: StringName),* }
        impl $name {
            pub(crate) fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    LaneNames: slot, lane, lane_tick, hands_rev, buttons, _table, _lane_push, _buttons, _wanted,
}

names! {
    Names:
    // A player.
    controller, state_row, weapons, view, rust_turn, _head_rev, _head_reach, _volumes_clear_tick, _settled_tick,
    _settled_at, _quiet_tick, _aim_tick, _aim_pitch, _aim_at, head_gate, _head_ratio, _fall_out_depth, hull_slot, _map,
    flashlight_cfg, flashlight_ready, _flashlight_held, flag_one_hand, chute_worn, nade_latch, fire_weapon,
    late_fire_behind, late_fire_aim, _rig_viewed, ladder, swim,
    // Its row and weapons.
    gate_stale, gate_rev, guard_linked, push_guard, owns_regen, lane, lane_tick, arsenal, slot, hands_rev,
    _lane_push, _buttons, _wanted, _prev, _cool, role, ads_button, _previous_command, view_model, clock_waits,
    lane_rules, current_slot, buttons,
    // Its controller, motor and tunables.
    motor, tunables, revision, state, batch_dirty, yaw, pitch, sprint_can_shoot,
    // The map, its mechanics and the light.
    mechanics, volumes, battery,
}

/// The objects of one roster row, kept while they stay the same.
struct Enrolled {
    player: Gd<Object>,
    row: Gd<Object>,
    weapons: Gd<Object>,
    controller: Gd<Object>,
    plain: bool,
}

/// One asked player: its roster row, and whether it is marked clear of the map's volumes.
#[derive(Clone, Copy)]
struct Asked {
    at: usize,
    clear: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterWalk {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    plain: HashMap<InstanceId, bool>,
    rows: Vec<Option<Enrolled>>,
    asked: Vec<Asked>,
    pitches: Vec<f64>,
    aim_rows: Vec<i32>,
    aim_pitches: Vec<f64>,
    /// A rig's SERVER role, and the button that aims down the sights.
    #[init(val = -1)]
    server: i64,
    view_aim: i64,
    /// The table whose lane rules are set, and whether they are the wide ones.
    ruled: Option<(InstanceId, bool)>,
    /// The mechanics of the map last seen: a new object is every gate's business.
    mechanics: Option<InstanceId>,
}

#[godot_api]
impl GSSimRosterWalk {
    /// [param is_plain] answers whether a player (asked once per script) keeps the stock gate; any other refuses the pass.
    #[func]
    fn setup(&mut self, is_plain: Callable) {
        crate::calls::hit("GSSimRosterWalk.setup");
        self.is_plain = is_plain;
        self.plain.clear();
        self.clear();
    }

    /// The rig's role value of a server, and the button that aims down the sights.
    #[func]
    fn rules(&mut self, server: i64, view_aim: i64) {
        crate::calls::hit("GSSimRosterWalk.rules");
        self.server = server;
        self.view_aim = view_aim;
    }

    /// Lets go of every player's objects.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimRosterWalk.clear");
        self.rows.clear();
        self.asked.clear();
    }

    /// Asks after the players of [param ids] whose [param rows] entry is not negative and whose weapons are ready. Returns
    /// the rows whose guard or gate a script has to write first (then [method again]), or [-1] when a script must do it all.
    #[func]
    fn gather(
        &mut self,
        players: AnyDictionary,
        ids: AnyArray,
        rows: PackedInt32Array,
        tick: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterWalk.gather");
        match self.take_in(&players, &ids, &rows, tick) {
            Some(stale) => stale.iter().map(|&i| i as i32).collect(),
            None => PackedInt32Array::from([-1]),
        }
    }

    /// [method gather], then tells [param state] what moved since the last tick: the guards and gates, the weapon rows
    /// and the commands [param pairs] holds second. [param how]: 1 the cooling lane is open, 2 the wide lane rules.
    /// [param thrown]: the grenades' weapon slot. 1 told, 0 nobody to ask after, -1 when a script must do it all.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn tell(
        &mut self,
        state: Gd<GSSimPlayerState>,
        players: AnyDictionary,
        ids: AnyArray,
        rows: PackedInt32Array,
        pairs: AnyArray,
        tick: i64,
        how: i64,
        thrown: i64,
    ) -> i64 {
        crate::calls::hit("GSSimRosterWalk.tell");
        let mut state = state;
        self.see_map(&mut state, &players, &ids);
        let Some(stale) = self.take_in(&players, &ids, &rows, tick) else {
            return REFUSED;
        };
        let k = &self.k;
        for &i in &stale {
            if let Some(r) = &mut self.rows[i] {
                tell_gate(k, r, &mut state, tick, thrown);
            }
        }
        self.read_again(&stale, tick);
        if self.asked.is_empty() {
            return NOBODY;
        }
        self.rule(&state, how);
        let waiting = state.bind_mut().stale_lanes();
        let asked: PackedInt32Array = self.asked.iter().map(|a| a.at as i32).collect();
        let k = &self.k;
        for &i in waiting.as_slice() {
            // The row of a weapon gs-sim ticks is written when its turn asks.
            if asked.as_slice().binary_search(&i).is_ok()
                && let Some(r) = &mut self.rows[i as usize]
                && !field(&r.player, &k.rust_turn).unwrap_or(false)
                && field::<i64>(&r.row, &k._buttons) != Some(UNTOLD)
            {
                push_lane(k, &r.row, &state);
                add(&mut r.row, &k.hands_rev, 1);
            }
        }
        let cooling = how & COOLING != 0;
        let moved = state.bind_mut().moved_told(asked, self.view_aim, cooling);
        for &i in moved.as_slice() {
            if let (Some(r), Some(fire)) = (&mut self.rows[i as usize], command(&pairs, i as usize))
                && push_command(k, r, &mut state, &fire, self.server, cooling)
            {
                add(&mut r.row, &k.hands_rev, 1);
            }
        }
        TOLD
    }

    /// Writes what changed of the weapon rows and commands of the players of [param ids] whose [param rows] entry is not
    /// negative and whose weapons are ready, asks [param state] for every lane and hands each row its own. The arguments
    /// are those of [method tell]. False when there is nobody to ask after.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn lanes(
        &mut self,
        state: Gd<GSSimPlayerState>,
        players: AnyDictionary,
        ids: AnyArray,
        rows: PackedInt32Array,
        pairs: AnyArray,
        tick: i64,
        how: i64,
    ) -> bool {
        crate::calls::hit("GSSimRosterWalk.lanes");
        let mut state = state;
        let n = ids.len();
        self.asked.clear();
        self.rows.truncate(n);
        self.rows.resize_with(n, || None);
        for (at, &row) in rows.as_slice().iter().enumerate().take(n) {
            if row < 0 {
                continue;
            }
            self.enrol(at, players.get(&ids.at(at)));
            if self.rows[at]
                .as_ref()
                .is_some_and(|r| !r.weapons.get(&self.k.arsenal).is_nil())
            {
                self.asked.push(Asked { at, clear: false });
            }
        }
        if self.asked.is_empty() {
            return false;
        }
        self.rule(&state, how);
        let waiting = state.bind_mut().stale_lanes();
        let k = &self.k;
        for a in &self.asked {
            let (Some(r), Some(fire)) = (&mut self.rows[a.at], command(&pairs, a.at)) else {
                continue;
            };
            let mut moved = false;
            if waiting.as_slice().binary_search(&(a.at as i32)).is_ok()
                && field::<i64>(&r.row, &k._buttons) != Some(UNTOLD)
            {
                push_lane(k, &r.row, &state);
                moved = true;
            }
            if push_command(k, r, &mut state, &fire, self.server, how & COOLING != 0) || moved {
                add(&mut r.row, &k.hands_rev, 1);
            }
        }
        let lanes = state.bind_mut().run_lanes(tick);
        if lanes.len() == n {
            for a in &self.asked {
                if let Some(r) = &mut self.rows[a.at] {
                    put(&mut r.row, &k.lane, lanes[a.at] as i64);
                    put(&mut r.row, &k.lane_tick, tick);
                }
            }
        }
        true
    }

    /// Reads the gates of [param rows] again once a script wrote them.
    #[func]
    fn again(&mut self, rows: PackedInt32Array, tick: i64) {
        crate::calls::hit("GSSimRosterWalk.again");
        let rows: Vec<usize> = rows.as_slice().iter().map(|&i| i as usize).collect();
        self.read_again(&rows, tick);
    }

    /// The roster rows asked after.
    #[func]
    fn asked(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterWalk.asked");
        self.asked.iter().map(|a| a.at as i32).collect()
    }

    /// Each roster row's view pitch, NaN for one not asked after.
    #[func]
    fn pitches(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimRosterWalk.pitches");
        PackedFloat64Array::from(&self.pitches[..])
    }

    /// Each roster row's yaw where its body rests ([param motor_rows] holds [param none]) and no script moved it since
    /// gs-sim's row was written, NaN for the others.
    #[func]
    fn rests(&self, motor_rows: PackedInt32Array, none: i32) -> PackedFloat64Array {
        crate::calls::hit("GSSimRosterWalk.rests");
        let mut yaws = vec![f64::NAN; self.rows.len()];
        let k = &self.k;
        for a in &self.asked {
            if motor_rows.get(a.at) != Some(none) {
                continue;
            }
            let Some(r) = &self.rows[a.at] else {
                continue;
            };
            if let Some(body) = object(&r.controller, &k.state)
                && !field(&body, &k.batch_dirty).unwrap_or(true)
            {
                yaws[a.at] = field(&body, &k.yaw).unwrap_or(f64::NAN);
            }
        }
        PackedFloat64Array::from(&yaws[..])
    }

    /// Marks each asked player with its answer (the first of [param width] floats a row of [param out]) and lane. With
    /// [param aims], those whose quiet turn may fire are in [method aim_rows]. True when `run_walk` settled a turn the
    /// marks did not.
    #[func]
    fn stamp(
        &mut self,
        tick: i64,
        out: PackedFloat64Array,
        width: i64,
        lanes: PackedInt32Array,
        aims: bool,
        aim_width: i64,
    ) -> bool {
        crate::calls::hit("GSSimRosterWalk.stamp");
        self.aim_rows.clear();
        self.aim_pitches.clear();
        let k = &self.k;
        let mut overruled = false;
        for a in &self.asked {
            let Some(r) = &mut self.rows[a.at] else {
                continue;
            };
            let start = a.at as i64 * width;
            let told = out.get(start as usize).unwrap_or(QUIET);
            // The row of a weapon gs-sim ticks is not kept current here: a turn handed back asks its lane itself.
            if !field(&r.player, &k.rust_turn).unwrap_or(false) {
                put(&mut r.row, &k.lane, lanes.get(a.at).unwrap_or(-1) as i64);
                put(&mut r.row, &k.lane_tick, tick);
            }
            put(&mut r.player, &k._settled_at, start);
            let answer = if a.clear { told } else { QUIET };
            overruled |= !a.clear && told == SETTLED;
            let settled = if answer == SETTLED { tick } else { -1 };
            let quiet = if answer != QUIET { tick } else { -1 };
            put(&mut r.player, &k._settled_tick, settled);
            put(&mut r.player, &k._quiet_tick, quiet);
            if aims
                && answer != QUIET
                && field(&r.row, &k.lane).unwrap_or(1_i64) <= 0
                && r.player.get(&k.view).is_nil()
            {
                let pitch = self.pitches[a.at];
                put(&mut r.player, &k._aim_tick, tick);
                put(&mut r.player, &k._aim_pitch, pitch);
                put(
                    &mut r.player,
                    &k._aim_at,
                    self.aim_rows.len() as i64 * aim_width,
                );
                self.aim_rows.push(a.at as i32);
                self.aim_pitches.push(pitch);
            }
        }
        overruled
    }

    /// The roster rows [method stamp] asked an aim for, and in [method aim_pitches] their pitches.
    #[func]
    fn aim_rows(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterWalk.aim_rows");
        PackedInt32Array::from(&self.aim_rows[..])
    }

    #[func]
    fn aim_pitches(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimRosterWalk.aim_pitches");
        PackedFloat64Array::from(&self.aim_pitches[..])
    }

    /// One byte per roster row, 1 where the turn may be taken in a run (`span` of gs-player-controller's batch): settled or
    /// quiet at [param tick] by [method stamp], with its weapon turn taken in gs-sim after the loop. Empty when there is none.
    #[func]
    fn spans(&self, tick: i64) -> PackedByteArray {
        crate::calls::hit("GSSimRosterWalk.spans");
        let k = &self.k;
        let mut marked = vec![0_u8; self.rows.len()];
        let mut any = false;
        for a in &self.asked {
            let Some(r) = &self.rows[a.at] else {
                continue;
            };
            let quiet = field::<i64>(&r.player, &k._quiet_tick) == Some(tick);
            if quiet && field(&r.player, &k.rust_turn).unwrap_or(false) {
                marked[a.at] = 1;
                any = true;
            }
        }
        if any {
            PackedByteArray::from(&marked[..])
        } else {
            PackedByteArray::new()
        }
    }
}

impl GSSimRosterWalk {
    /// Asks after the players as [method gather] does: the rows whose guard or gate is out of date, `None` when a script
    /// must do it all.
    fn take_in(
        &mut self,
        players: &AnyDictionary,
        ids: &AnyArray,
        rows: &PackedInt32Array,
        tick: i64,
    ) -> Option<Vec<usize>> {
        let n = ids.len();
        self.asked.clear();
        self.pitches.clear();
        self.pitches.resize(n, f64::NAN);
        self.rows.truncate(n);
        self.rows.resize_with(n, || None);
        if rows.len() != n {
            return None;
        }
        let mut stale = Vec::new();
        for (i, &row) in rows.as_slice().iter().enumerate() {
            if row < 0 {
                continue;
            }
            self.enrol(i, players.get(&ids.at(i)));
            let Some(r) = &self.rows[i] else {
                return None;
            };
            if !r.plain {
                return None;
            }
            let k = &self.k;
            if r.weapons.get(&k.arsenal).is_nil() {
                continue;
            }
            let (clear, fresh) = gate(k, r, tick)?;
            if !fresh {
                stale.push(i);
            }
            let pitch = object(&r.controller, &k.state).and_then(|s| field(&s, &k.pitch))?;
            self.pitches[i] = pitch;
            self.asked.push(Asked { at: i, clear });
        }
        Some(stale)
    }

    /// Reads the gates of `rows` (in order) again once they are written.
    fn read_again(&mut self, rows: &[usize], tick: i64) {
        for a in &mut self.asked {
            if rows.binary_search(&a.at).is_ok() {
                let read = self.rows[a.at]
                    .as_ref()
                    .and_then(|r| gate(&self.k, r, tick));
                a.clear = read.is_some_and(|(clear, _)| clear);
            }
        }
    }

    /// Shuts every player's gate when the map's mechanics are not those of the last tick.
    fn see_map(
        &mut self,
        state: &mut Gd<GSSimPlayerState>,
        players: &AnyDictionary,
        ids: &AnyArray,
    ) {
        let k = &self.k;
        let player = |at: usize| -> Option<Gd<Object>> { players.get(&ids.at(at))?.try_to().ok() };
        let now = (!ids.is_empty())
            .then(|| object(&object(&player(0)?, &k._map)?, &k.mechanics))
            .flatten()
            .map(|m| m.instance_id());
        if now == self.mechanics {
            return;
        }
        self.mechanics = now;
        for at in 0..ids.len() {
            let Some(mut row) = player(at).and_then(|p| object(&p, &k.state_row)) else {
                continue;
            };
            let slot = field::<i64>(&row, &k.slot).unwrap_or(-1);
            if slot >= 0 && !field(&row, &k.gate_stale).unwrap_or(false) {
                put(&mut row, &k.gate_stale, true);
                state.bind_mut().write_gate(slot, 0, 1.0, 0.0, -1, 0);
            }
        }
    }

    /// Sets the lane rules of `state` from the first asked player's arsenal, once and again when the wide ones turn.
    fn rule(&mut self, state: &Gd<GSSimPlayerState>, how: i64) {
        let want = Some((state.instance_id(), how & WIDE != 0));
        if self.ruled == want {
            return;
        }
        let first = self.asked.first().and_then(|a| self.rows[a.at].as_ref());
        if let Some(mut arsenal) = first.and_then(|r| object(&r.weapons, &self.k.arsenal)) {
            self.ruled = want;
            arsenal.call(&self.k.lane_rules, &[state.to_variant()]);
        }
    }

    /// Takes the objects of the player in row `i`; the row is empty when it is no player.
    fn enrol(&mut self, i: usize, player: Option<Variant>) {
        let k = &self.k;
        if let (Some(p), Some(r)) = (&player, &self.rows[i])
            && is(p, r.player.instance_id_unchecked())
            && is(&r.player.get(&k.state_row), r.row.instance_id_unchecked())
            && is(&r.player.get(&k.weapons), r.weapons.instance_id_unchecked())
            && is(
                &r.player.get(&k.controller),
                r.controller.instance_id_unchecked(),
            )
        {
            return;
        }
        self.rows[i] = None;
        let Some(player) = player.and_then(|p| p.try_to::<Gd<Object>>().ok()) else {
            return;
        };
        let (Some(row), Some(weapons), Some(controller)) = (
            object(&player, &k.state_row),
            object(&player, &k.weapons),
            object(&player, &k.controller),
        ) else {
            return;
        };
        let plain = player.get_script().is_some_and(|s| {
            *self.plain.entry(s.instance_id()).or_insert_with(|| {
                self.is_plain
                    .call(&[player.to_variant()])
                    .try_to()
                    .unwrap_or(false)
            })
        });
        self.rows[i] = Some(Enrolled {
            player,
            row,
            weapons,
            controller,
            plain,
        });
    }
}

fn object(from: &Gd<Object>, name: &StringName) -> Option<Gd<Object>> {
    field(from, name)
}

/// `head_gate`: whether the player is marked clear on `tick`, and whether its row holds the guard and the gate of its
/// tunables as they are now. A player without motor or tunables is never clear; `None` when its objects are not FC's.
fn gate(k: &Names, r: &Enrolled, tick: i64) -> Option<(bool, bool)> {
    let seen: i64 = field(&r.player, &k._head_rev)?;
    let kept = field(&r.row, &k.guard_linked)?
        && !field::<bool>(&r.row, &k.gate_stale)?
        && field::<i64>(&r.row, &k.gate_rev)? == seen;
    let now = object(&r.controller, &k.motor)
        .and_then(|m| object(&m, &k.tunables))
        .zip(object(&r.controller, &k.tunables))
        .and_then(|(m, t)| {
            let of = |o: &Gd<Object>| field::<i64>(o, &k.revision);
            Some(of(&m)? * 65536 + of(&t)?)
        });
    let Some(now) = now else {
        return Some((false, kept));
    };
    let clear = field(&r.player, &k._head_reach)?
        && field::<i64>(&r.player, &k._volumes_clear_tick)? == tick;
    Some((clear, kept && now == seen))
}

/// The weapon command of roster row `at`: the second of its pair.
fn command(pairs: &AnyArray, at: usize) -> Option<Gd<Object>> {
    let pair = pairs.get(at)?.try_to::<AnyArray>().ok()?;
    pair.get(1)?.try_to().ok()
}

/// Has the arsenal of `row` write its row of the table. No bind of `state` may be out: the arsenal calls it back.
fn push_lane(k: &Names, row: &Gd<Object>, state: &Gd<GSSimPlayerState>) {
    if let (Some(push), Some(slot)) = (
        field::<Callable>(row, &k._lane_push),
        field::<i64>(row, &k.slot),
    ) {
        push.call(&[state.to_variant(), slot.to_variant(), true.to_variant()]);
    }
}

/// Writes the command `fire` a player's next weapon tick runs when it is not the one written last; true when it did.
/// The first of a bind writes the weapon's row too.
fn push_command(
    k: &Names,
    r: &mut Enrolled,
    state: &mut Gd<GSSimPlayerState>,
    fire: &Gd<Object>,
    server: i64,
    cooling: bool,
) -> bool {
    let of = |o: &Gd<Object>, name: &StringName| field::<i64>(o, name).unwrap_or(0);
    let serves = of(&r.weapons, &k.role) == server;
    let told = of(&r.row, &k._buttons);
    if told == UNTOLD {
        // A server rig with no view model draws nothing from a reload's ticks.
        let waits = serves && r.weapons.call(&k.view_model, &[]).is_nil();
        if let Some(mut arsenal) = object(&r.weapons, &k.arsenal) {
            put(&mut arsenal, &k.clock_waits, waits);
        }
        push_lane(k, &r.row, state);
    }
    let (buttons, wanted) = (of(fire, &k.buttons), of(fire, &k.slot));
    let prev = object(&r.weapons, &k._previous_command).map_or(NO_BUTTONS, |c| of(&c, &k.buttons));
    let cool = cooling && serves && buttons & of(&r.weapons, &k.ads_button) == 0;
    if buttons == told
        && wanted == of(&r.row, &k._wanted)
        && prev == of(&r.row, &k._prev)
        && field(&r.row, &k._cool) == Some(cool)
    {
        return false;
    }
    put(&mut r.row, &k._buttons, buttons);
    put(&mut r.row, &k._wanted, wanted);
    put(&mut r.row, &k._prev, prev);
    put(&mut r.row, &k._cool, cool);
    let slot = of(&r.row, &k.slot);
    state
        .bind_mut()
        .write_command(slot, buttons, wanted, prev, cool);
    true
}

/// Writes the guard and gate of one player whose row does not hold them as they are now.
fn tell_gate(
    k: &Names,
    r: &mut Enrolled,
    state: &mut Gd<GSSimPlayerState>,
    tick: i64,
    thrown: i64,
) {
    if !field(&r.row, &k.guard_linked).unwrap_or(true) {
        r.row.call(&k.push_guard, &[]);
    }
    r.player.call(&k.head_gate, &[tick.to_variant()]);
    let seen: i64 = field(&r.player, &k._head_rev).unwrap_or(0);
    if !field(&r.row, &k.gate_stale).unwrap_or(true) && field(&r.row, &k.gate_rev) == Some(seen) {
        return;
    }
    let p = &r.player;
    let on = |name: &StringName| field(p, name).unwrap_or(false);
    let map = object(p, &k._map);
    let mut flags = 0;
    if stands_open(k, r, map.as_ref(), thrown) {
        flags |= GSSimPlayerState::GATE_OPEN;
    }
    if object(&r.controller, &k.tunables).and_then(|t| field(&t, &k.sprint_can_shoot)) == Some(true)
    {
        flags |= GSSimPlayerState::GATE_SHOOTS_SPRINTING;
    }
    if on(&k._flashlight_held) {
        flags |= GSSimPlayerState::GATE_LIGHT_HELD;
    }
    let ratio = field(p, &k._head_ratio).unwrap_or(1.0);
    let depth = field(p, &k._fall_out_depth).unwrap_or(0.0);
    let hull = field(p, &k.hull_slot).unwrap_or(-1);
    let map = map.map_or(0, |m| m.instance_id().to_i64());
    let slot = field(&r.row, &k.slot).unwrap_or(-1);
    put(&mut r.row, &k.gate_stale, false);
    put(&mut r.row, &k.gate_rev, seen);
    state
        .bind_mut()
        .write_gate(slot, flags, ratio, depth, hull, map);
}

/// Whether nothing but what the tick decides (the light button, the tick's marks) keeps the player's turn from the walk:
/// `head_gate`'s and the settled turn's conditions, and nobody watching the rig.
fn stands_open(k: &Names, r: &Enrolled, map: Option<&Gd<Object>>, thrown: i64) -> bool {
    let p = &r.player;
    let is = |name: &StringName, want: bool| field(p, name) == Some(want);
    let none = |name: &StringName| field::<i64>(p, name) == Some(0);
    let Some(map) = map else {
        return false;
    };
    if field(&r.row, &k.owns_regen) != Some(true)
        || !is(&k.flag_one_hand, false)
        || !is(&k.chute_worn, false)
        || !is(&k.nade_latch, false)
        || !is(&k._rig_viewed, false)
        || !is(&k._head_reach, true)
        || !none(&k.fire_weapon)
        || !none(&k.late_fire_behind)
        || !field::<Vector2>(p, &k.late_fire_aim).is_some_and(|a| a.x.is_nan())
    {
        return false;
    }
    if let Some(light) = object(p, &k.flashlight_cfg)
        && (!is(&k.flashlight_ready, true) || field(&light, &k.battery) != Some(false))
    {
        return false;
    }
    let cooks = object(p, &k.arsenal)
        .and_then(|mut a| a.call(&k.current_slot, &[]).try_to::<i64>().ok())
        == Some(thrown);
    let dry = |name: &StringName| {
        object(p, name).is_some_and(|m| {
            m.get(&k.volumes)
                .try_to::<AnyArray>()
                .is_ok_and(|v| v.is_empty())
        })
    };
    !cooks && (object(map, &k.mechanics).is_none() || (dry(&k.ladder) && dry(&k.swim)))
}

/// The lane `row` was handed for `tick` when it was asked about `fire` and the weapon is as it was then, else -1 (and
/// the weapon's row is written again).
pub(crate) fn lane_for(
    k: &LaneNames,
    row: &mut Gd<Object>,
    tick: i64,
    fire: &Gd<Object>,
) -> Option<i64> {
    let slot: i64 = field(row, &k.slot)?;
    let table: Option<Gd<GSSimPlayerState>> = field(row, &k._table);
    let waits = table.as_ref().is_some_and(|t| t.bind().lane_waits(slot));
    let holds = !waits
        && field(row, &k.lane_tick) == Some(tick)
        && field::<i64>(fire, &k.buttons) == field(row, &k._buttons)
        && field::<i64>(fire, &k.slot) == field(row, &k._wanted);
    if holds {
        return field(row, &k.lane);
    }
    if waits && let (Some(push), Some(t)) = (field::<Callable>(row, &k._lane_push), &table) {
        push.call(&[t.to_variant(), slot.to_variant(), true.to_variant()]);
    }
    add(row, &k.hands_rev, 1);
    put(row, &k.lane, -1_i64);
    Some(-1)
}
