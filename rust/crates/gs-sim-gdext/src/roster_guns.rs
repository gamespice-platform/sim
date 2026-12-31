//! `GSSimRosterGuns`: the per-player loops around `GSSimWorld.turns`, over the players' own objects.
//! Fatal Contact's `fc_rust_weapons.gd` (`begin`, `_send`, `_take_turns` and `_finish`) is the specification; a row that
//! fired, stays protected or went to script is handed back.

use crate::roster_tick::{field, is, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::collections::{HashMap, HashSet};

/// Flags of [method GSSimRosterGuns.look]: the state was written by a script, the sprint rules are not the first
/// player's, and the client named the weapon it fired.
const DIRTY: i32 = 1;
const OTHER_RULES: i32 = 2;
const FIRED: i32 = 4;
/// Flags of [method GSSimRosterGuns.throwers]: the throwable is up, and its last throw's trigger is still down.
const IN_HAND: i32 = 1;
const LATCHED: i32 = 2;
/// Flags of [method GSSimRosterGuns.behind]: a living player's state was written by a script, a living player has no motor
/// row, and the player is dead.
const WRITTEN: i32 = 1;
const NO_ROW: i32 = 2;
const DEAD: i32 = 4;
/// The jump button of a player command (`GSFpsCommand.BUTTON_JUMP`), and the break rule's bit for moving or jumping.
const JUMP: i64 = 1;
const BREAK_MOVED: i64 = 2;
/// Floats per row of `GSSimWorld.sights`.
const SIGHT: usize = 4;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n).trim_start_matches("r#"))),* }
            }
        }
    };
}

names! {
    // A player.
    controller, weapons, arsenal, health, _command, rust_turn, fire_weapon, fire_settle_slack_ticks, _late_behind_now,
    nade_latch,
    // Its controller.
    state, tunables, batch_dirty, sprint_can_shoot, sprint_shot_follows_barrel,
    // Its rig, health and commands.
    _last_tick, _previous_command, _aim_ticks, _ads_progress, _ads_move, buttons, slot, invulnerable,
    invulnerable_until_tick,
    // Its arsenal.
    _current,
    // Its motor.
    motor, alive, batch_slot, batch_slot_state,
    // What a protected player's turn is judged by and leaves.
    r#move, global_position, protected_view, invulnerable_view,
}

/// A player's objects, kept while they stay the same.
struct Enrolled {
    player: Gd<Object>,
    rig: Gd<Object>,
    health: Gd<Object>,
    command: Gd<Object>,
    plain: bool,
}

/// How [`GSSimRosterGuns::end`] left a turn.
#[derive(PartialEq)]
enum Ended {
    /// Nothing written: a script has to.
    No,
    Yes,
    /// Ended, and the player is spawn protected.
    Protected,
}

/// A protected player whose unused turn ended here, until [method GSSimRosterGuns.note_guarded].
struct Guarded {
    id: i64,
    player: Gd<Object>,
    health: Gd<Object>,
    command: Variant,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterGuns {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    plain: HashMap<InstanceId, bool>,
    /// Whether an arsenal's script leaves `current_slot` as the stock one has it.
    stock: HashMap<InstanceId, bool>,
    players: HashMap<i64, Enrolled>,
    guarded: Vec<Guarded>,
    rules: Vector3,
}

#[godot_api]
impl GSSimRosterGuns {
    /// [param is_plain] answers whether a player (asked once per script of its health) is protected as the stock one is.
    #[func]
    fn setup(&mut self, is_plain: Callable) {
        crate::calls::hit("GSSimRosterGuns.setup");
        self.is_plain = is_plain;
        self.plain.clear();
        self.players.clear();
        self.guarded.clear();
    }

    /// Lets go of every player's objects.
    #[func]
    pub(crate) fn clear(&mut self) {
        crate::calls::hit("GSSimRosterGuns.clear");
        self.players.clear();
        self.guarded.clear();
    }

    /// Takes the weapon turns of [param roster] back to script; the rows whose arsenal is not the one [param tried] holds
    /// for their id.
    #[func]
    pub(crate) fn begin(
        &self,
        ids: PackedInt64Array,
        roster: AnyArray,
        tried: AnyDictionary,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterGuns.begin");
        let mut out = Vec::new();
        for (i, id) in ids.as_slice().iter().enumerate().take(roster.len()) {
            let Ok(mut p) = roster.at(i).try_to::<Gd<Object>>() else {
                continue;
            };
            put(&mut p, &self.k.rust_turn, false);
            let Some(now) = p.get(&self.k.arsenal).object_id_unchecked() else {
                continue;
            };
            if !tried.get(&id.to_variant()).is_some_and(|t| is(&t, now)) {
                out.push(i as i32);
            }
        }
        PackedInt32Array::from(&out[..])
    }

    /// Leaves the weapon turns of the seated [param players] to the world.
    #[func]
    pub(crate) fn arm(&self, players: AnyDictionary) {
        crate::calls::hit("GSSimRosterGuns.arm");
        for p in players.values_array().iter_shared() {
            if let Ok(mut p) = p.try_to::<Gd<Object>>() {
                put(&mut p, &self.k.rust_turn, true);
            }
        }
    }

    /// What the turns of [param ordered] need from script first, as pairs of index and flags (1 a state a script wrote, 2
    /// other sprint rules than [method rules], 4 a weapon its client fired). Other rows need nothing.
    #[func]
    pub(crate) fn look(&mut self, ordered: AnyArray) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterGuns.look");
        let k = &self.k;
        let mut out = Vec::new();
        for i in 0..ordered.len() {
            let read = ordered.at(i).try_to::<Gd<Object>>().ok().and_then(|p| {
                let ctl: Gd<Object> = field(&p, &k.controller)?;
                let state: Gd<Object> = field(&ctl, &k.state)?;
                let tune: Gd<Object> = field(&ctl, &k.tunables)?;
                let rules = Vector3::new(
                    number(&p, &k.fire_settle_slack_ticks)? as f32,
                    f32::from(u8::from(!field::<bool>(&tune, &k.sprint_can_shoot)?)),
                    number(&tune, &k.sprint_shot_follows_barrel)? as f32,
                );
                let dirty: bool = field(&state, &k.batch_dirty)?;
                Some((dirty, rules, number(&p, &k.fire_weapon)? > 0.0))
            });
            let mut flags = DIRTY | OTHER_RULES | FIRED;
            if let Some((dirty, rules, fired)) = read {
                if i == 0 {
                    self.rules = rules;
                }
                flags = if dirty { DIRTY } else { 0 };
                if rules != self.rules {
                    flags |= OTHER_RULES;
                }
                if fired {
                    flags |= FIRED;
                }
            }
            if flags != 0 {
                out.extend([i as i32, flags]);
            }
        }
        PackedInt32Array::from(&out[..])
    }

    /// The rows of [param ordered] with a throwable up or its trigger latched, as pairs of index and flags (1 in hand, 2
    /// latched). [param slot] is the throwables' slot; [param is_stock] answers, once per script of an arsenal, whether its
    /// `current_slot` is the stock one. Any other arsenal is asked itself.
    #[func]
    pub(crate) fn throwers(
        &mut self,
        ordered: AnyArray,
        slot: i64,
        is_stock: Callable,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterGuns.throwers");
        let mut out = Vec::new();
        for i in 0..ordered.len() {
            self.note_thrower(i, &ordered.at(i), slot, &is_stock, &mut out);
        }
        PackedInt32Array::from(&out[..])
    }

    /// [method throwers] for the players [param ids] names in [param players], by index into [param ids].
    #[func]
    fn throwers_of(
        &mut self,
        ids: AnyArray,
        players: AnyDictionary,
        slot: i64,
        is_stock: Callable,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterGuns.throwers_of");
        let mut out = Vec::new();
        for i in 0..ids.len() {
            if let Some(player) = players.get(&ids.at(i)) {
                self.note_thrower(i, &player, slot, &is_stock, &mut out);
            }
        }
        PackedInt32Array::from(&out[..])
    }

    /// [param readers] and every index of [method throwers_of] it does not hold yet.
    #[func]
    pub(crate) fn join_throwers(
        &mut self,
        readers: PackedInt32Array,
        ids: AnyArray,
        players: AnyDictionary,
        slot: i64,
        is_stock: Callable,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterGuns.join_throwers");
        let mut held = Vec::new();
        for i in 0..ids.len() {
            if let Some(player) = players.get(&ids.at(i)) {
                self.note_thrower(i, &player, slot, &is_stock, &mut held);
            }
        }
        let mut out = readers.to_vec();
        for pair in held.as_chunks::<2>().0 {
            if !out.contains(&pair[0]) {
                out.push(pair[0]);
            }
        }
        PackedInt32Array::from(&out[..])
    }

    /// The players [param ids] names in [param players] a shot's world does not see by their motor row, as pairs of index
    /// and flags (1 alive with a state a script wrote, 2 alive without a row, 4 dead). A player it cannot read says 7.
    #[func]
    fn behind(&self, ids: AnyArray, players: AnyDictionary) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterGuns.behind");
        let mut out = Vec::new();
        for i in 0..ids.len() {
            let flags = players
                .get(&ids.at(i))
                .and_then(|p| p.try_to::<Gd<Object>>().ok())
                .and_then(|p| self.row_flags(&p))
                .unwrap_or(WRITTEN | NO_ROW | DEAD);
            if flags != 0 {
                out.extend([i as i32, flags]);
            }
        }
        PackedInt32Array::from(&out[..])
    }

    /// The first player's settle slack, whether a sprint blocks fire, and whether a sprint's shot follows the barrel.
    #[func]
    pub(crate) fn rules(&self) -> Vector3 {
        crate::calls::hit("GSSimRosterGuns.rules");
        self.rules
    }

    /// The ids of [param ids] that [param seated] does not hold.
    #[func]
    pub(crate) fn unseated(
        &self,
        ids: PackedInt64Array,
        seated: AnyDictionary,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterGuns.unseated");
        let gone = |id: &&i64| !seated.contains_key(&id.to_variant());
        ids.as_slice().iter().filter(gone).copied().collect()
    }

    /// The seated [param players] without a native turn: in [param by_script], or not in [param ids].
    #[func]
    pub(crate) fn left_out(
        &self,
        players: AnyDictionary,
        ids: PackedInt64Array,
        by_script: AnyDictionary,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterGuns.left_out");
        let asked: HashSet<i64> = ids.as_slice().iter().copied().collect();
        players
            .keys_array()
            .iter_shared()
            .filter_map(|v| v.try_to::<i64>().ok())
            .filter(|id| !asked.contains(id) || by_script.contains_key(&id.to_variant()))
            .collect()
    }

    /// Hands the rigs what `GSSimWorld.sights` says of the players a script did not take.
    #[func]
    pub(crate) fn sights(
        &self,
        rows: PackedFloat64Array,
        players: AnyDictionary,
        by_script: AnyDictionary,
    ) {
        crate::calls::hit("GSSimRosterGuns.sights");
        let k = &self.k;
        for row in rows.as_slice().as_chunks::<SIGHT>().0 {
            let id = (row[0] as i64).to_variant();
            if by_script.contains_key(&id) {
                continue;
            }
            let rig = players
                .get(&id)
                .and_then(|p| p.try_to::<Gd<Object>>().ok())
                .and_then(|p| field::<Gd<Object>>(&p, &k.weapons));
            if let Some(mut rig) = rig {
                put(&mut rig, &k._aim_ticks, row[1] as i64);
                put(&mut rig, &k._ads_progress, row[2]);
                put(&mut rig, &k._ads_move, row[3]);
            }
        }
    }

    /// Ends the turns that used nothing. Returns the indices a script has to end, untouched: those in [param by_script] or
    /// [param outcomes], the protected, and a rig's first.
    #[func]
    pub(crate) fn finish(
        &mut self,
        ids: PackedInt64Array,
        ordered: AnyArray,
        tick: i64,
        by_script: AnyDictionary,
        outcomes: AnyDictionary,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterGuns.finish");
        let mut out = Vec::new();
        for (i, &id) in ids.as_slice().iter().enumerate().take(ordered.len()) {
            let key = id.to_variant();
            if by_script.contains_key(&key)
                || outcomes.contains_key(&key)
                || self.end(id, &ordered.at(i), tick, false) != Ended::Yes
            {
                out.push(i as i32);
            }
        }
        PackedInt32Array::from(&out[..])
    }

    /// [method finish] that also ends the turns of the protected and holds those players, with their row of
    /// [param moves], for [method note_guarded]. The indices returned are those in [param by_script] or
    /// [param outcomes], a health with its own `is_protected`, and a rig's first turn.
    #[func]
    pub(crate) fn finish_guarded(
        &mut self,
        ids: PackedInt64Array,
        ordered: AnyArray,
        moves: AnyArray,
        tick: i64,
        by_script: AnyDictionary,
        outcomes: AnyDictionary,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterGuns.finish_guarded");
        self.guarded.clear();
        let mut out = Vec::new();
        let n = ordered.len().min(moves.len());
        for (i, &id) in ids.as_slice().iter().enumerate().take(n) {
            let key = id.to_variant();
            if by_script.contains_key(&key) || outcomes.contains_key(&key) {
                out.push(i as i32);
                continue;
            }
            match self.end(id, &ordered.at(i), tick, true) {
                Ended::No => out.push(i as i32),
                Ended::Yes => {}
                Ended::Protected => {
                    if let Some(r) = self.players.get(&id) {
                        self.guarded.push(Guarded {
                            id,
                            player: r.player.clone(),
                            health: r.health.clone(),
                            command: moves.at(i),
                        });
                    }
                }
            }
        }
        PackedInt32Array::from(&out[..])
    }

    /// `_note_protected_action` of the players [method finish_guarded] held, none of whom fired: their
    /// [param anchors] (where the protection started, by id) and their two views. [param breaks] is
    /// `spawn_protection_break`, [param reach] how far from the anchor they may go in metres (0: any), [param bubble]
    /// whether a protected player is shown as one. Returns the ids whose protection the game has to end now.
    #[func]
    pub(crate) fn note_guarded(
        &mut self,
        mut anchors: Dictionary<i64, Vector3>,
        tick: i64,
        breaks: i64,
        reach: f64,
        bubble: bool,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterGuns.note_guarded");
        let k = &self.k;
        let mut over = Vec::new();
        for mut row in self.guarded.drain(..) {
            let held = field::<bool>(&row.health, &k.invulnerable).unwrap_or(false);
            let until = field::<i64>(&row.health, &k.invulnerable_until_tick).unwrap_or(-1);
            let spawned = tick <= until;
            if !held && !spawned {
                // An earlier player's turn ended it.
                anchors.remove(row.id);
                put(&mut row.player, &k.protected_view, false);
                put(&mut row.player, &k.invulnerable_view, false);
                continue;
            }
            let ends = if breaks & BREAK_MOVED != 0 && moved(k, &row.command) {
                true
            } else if reach > 0.0 {
                let here: Vector3 = field(&row.player, &k.global_position).unwrap_or_default();
                match anchors.get(row.id) {
                    Some(from) => f64::from(from.distance_to(here)) > reach,
                    None => {
                        anchors.set(row.id, here);
                        false
                    }
                }
            } else {
                false
            };
            if ends {
                over.push(row.id);
            }
            put(
                &mut row.player,
                &k.protected_view,
                bubble && spawned && !ends,
            );
            put(&mut row.player, &k.invulnerable_view, held || !ends);
        }
        PackedInt64Array::from(&over[..])
    }
}

/// Whether a player command walks or jumps.
fn moved(k: &Names, command: &Variant) -> bool {
    let Ok(command) = command.try_to::<Gd<Object>>() else {
        return false;
    };
    field::<Vector2>(&command, &k.r#move).is_some_and(|m| m != Vector2::ZERO)
        || field::<i64>(&command, &k.buttons).is_some_and(|b| b & JUMP != 0)
}

impl GSSimRosterGuns {
    /// [method behind] of one player.
    pub(crate) fn row_flags(&self, player: &Gd<Object>) -> Option<i32> {
        let k = &self.k;
        let health: Gd<Object> = field(player, &k.health)?;
        if !field::<bool>(&health, &k.alive)? {
            return Some(DEAD);
        }
        let ctl: Gd<Object> = field(player, &k.controller)?;
        let state: Gd<Object> = field(&ctl, &k.state)?;
        let motor: Gd<Object> = field(&ctl, &k.motor)?;
        let seated = field::<i64>(&motor, &k.batch_slot)? >= 0
            && is(&motor.get(&k.batch_slot_state), state.instance_id());
        if !seated {
            return Some(NO_ROW);
        }
        Some(if field::<bool>(&state, &k.batch_dirty)? {
            WRITTEN
        } else {
            0
        })
    }

    /// Adds `player`'s row to `out` when it holds a throwable or has the latch on.
    fn note_thrower(
        &mut self,
        row: usize,
        player: &Variant,
        slot: i64,
        is_stock: &Callable,
        out: &mut Vec<i32>,
    ) {
        let Ok(player) = player.try_to::<Gd<Object>>() else {
            return;
        };
        let mut flags = 0;
        if field::<bool>(&player, &self.k.nade_latch).unwrap_or(false) {
            flags |= LATCHED;
        }
        if let Some(arsenal) = field::<Gd<Object>>(&player, &self.k.arsenal)
            && self.slot_up(arsenal, is_stock) == Some(slot)
        {
            flags |= IN_HAND;
        }
        if flags != 0 {
            out.extend([row as i32, flags]);
        }
    }

    /// The slot `arsenal` has up; an overriding script answers for itself.
    fn slot_up(&mut self, mut arsenal: Gd<Object>, is_stock: &Callable) -> Option<i64> {
        let stock = arsenal.get_script().is_some_and(|s| {
            *self.stock.entry(s.instance_id()).or_insert_with(|| {
                is_stock
                    .call(&[arsenal.to_variant()])
                    .try_to()
                    .unwrap_or(false)
            })
        });
        if stock {
            return field(&arsenal, &self.k._current);
        }
        crate::held_slot::current_slot(&arsenal).try_to().ok()
    }

    /// Ends one unused turn. A protected player's is left to the script unless `guarded`.
    fn end(&mut self, id: i64, player: &Variant, tick: i64, guarded: bool) -> Ended {
        self.enrol(id, player);
        let k = &self.k;
        let Some(r) = self.players.get_mut(&id) else {
            return Ended::No;
        };
        let read = || {
            let safe = !field::<bool>(&r.health, &k.invulnerable)?
                && tick > field::<i64>(&r.health, &k.invulnerable_until_tick)?;
            let before: Gd<Object> = field(&r.rig, &k._previous_command)?;
            let buttons: i64 = field(&r.command, &k.buttons)?;
            let slot: i64 = field(&r.command, &k.slot)?;
            (r.plain && (safe || guarded)).then_some((before, buttons, slot, safe))
        };
        let Some((mut before, buttons, slot, safe)) = read() else {
            return Ended::No;
        };
        put(&mut r.player, &k.fire_weapon, 0_i64);
        put(&mut r.player, &k._late_behind_now, 0_i64);
        put(&mut r.rig, &k._last_tick, tick);
        put(&mut before, &k.buttons, buttons);
        put(&mut before, &k.slot, slot);
        if safe { Ended::Yes } else { Ended::Protected }
    }

    /// Takes the objects of player `id`; it is dropped when it is no player.
    fn enrol(&mut self, id: i64, player: &Variant) {
        let k = &self.k;
        if let Some(r) = self.players.get(&id)
            && is(player, r.player.instance_id_unchecked())
            && is(&r.player.get(&k.weapons), r.rig.instance_id_unchecked())
            && is(&r.player.get(&k.health), r.health.instance_id_unchecked())
            && is(
                &r.player.get(&k._command),
                r.command.instance_id_unchecked(),
            )
        {
            return;
        }
        self.players.remove(&id);
        let Ok(player) = player.try_to::<Gd<Object>>() else {
            return;
        };
        let (Some(rig), Some(health), Some(command)) = (
            field::<Gd<Object>>(&player, &k.weapons),
            field::<Gd<Object>>(&player, &k.health),
            field::<Gd<Object>>(&player, &k._command),
        ) else {
            return;
        };
        let plain = health.get_script().is_some_and(|s| {
            *self.plain.entry(s.instance_id()).or_insert_with(|| {
                self.is_plain
                    .call(&[player.to_variant()])
                    .try_to()
                    .unwrap_or(false)
            })
        });
        let row = Enrolled {
            player,
            rig,
            health,
            command,
            plain,
        };
        self.players.insert(id, row);
    }
}

/// Reads a script's int, float or bool as a float.
fn number(obj: &Gd<Object>, name: &StringName) -> Option<f64> {
    let v = obj.get(name);
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
        .or_else(|_| v.try_to::<bool>().map(|b| f64::from(u8::from(b))))
        .ok()
}
