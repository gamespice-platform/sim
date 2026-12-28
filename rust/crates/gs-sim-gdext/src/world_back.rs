//! [`GSSimWorld::write_back`]: what a turn moved, written into the arsenals the scripts hold. gs-weapon's
//! `gs_weapon_native_world.gd` is the table: it is asked only to make a weapon a turn moved, added or dropped.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_arsenal::CLOCKS;
use std::collections::HashMap;

use crate::any_dict;
use crate::roster_tick::{field, is, put};
use crate::world::{GSSimWorld, event_row};

/// The first of a held row's nine state values.
const STATE: usize = 5;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    _revision_box, _lane_dirty, _slots, _shelf, _ammo, _pools, _caps, set_cap, set_count, _table_is,
    _next_use_tick, _use_index, _switch_to, _holstering, _charge_announced, _previous, _burst_left, _charge_started,
    _held_ticks, _buffer_until, _switch_done_tick, _reload_done_tick, _reloading, _current,
    def, magazine, fire_mode_index, behaviour, state,
    _rebuild, dry_used, reload_started, reload_finished, charge_full, switched, fire_mode_changed, ammo_changed,
    carried_changed,
    since_use, bloom, motion, spread_factor, spread_now, recoil_n, recoil_tick, recoil_ax, recoil_ay,
}

impl Names {
    /// The state keys in a held row's order, and whether the script keeps each as a whole number.
    fn state_keys(&self) -> [(&StringName, bool); 9] {
        [
            (&self.since_use, true),
            (&self.bloom, false),
            (&self.motion, false),
            (&self.spread_factor, false),
            (&self.spread_now, false),
            (&self.recoil_n, true),
            (&self.recoil_tick, true),
            (&self.recoil_ax, false),
            (&self.recoil_ay, false),
        ]
    }
}

thread_local! {
    static NAMES: Names = Names::new();
}

/// What one player's turn left.
struct Row {
    held: Vec<[f64; 14]>,
    pools: Vec<(i64, i64)>,
    clocks: Vec<f64>,
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// Writes what the last [method turns] moved into [param arsenals] (`{player: GSWeaponArsenal}`): the weapons, the pools
    /// (named by [param pools]) and the clocks, then calls [param rig_in] with the player and its [method clocks] and has
    /// the arsenal tell [param table] of the next change. [param defs] are the weapon definitions by number. When a turn
    /// moved, added or dropped a weapon, `table._rebuild(held rows, arsenal)` lays the script's weapons out first.
    /// Returns the players left with nothing written: that failed, or [param table] has no such method.
    #[func(gd_self)]
    fn write_back(
        this: Gd<Self>,
        arsenals: AnyDictionary,
        defs: AnyArray,
        pools: AnyArray,
        mut table: Gd<Object>,
        rig_in: Callable,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.write_back");
        // Copied out first: a setter or [param rig_in] may ask this world something.
        let rows: Vec<(i64, Gd<Object>, Row)> = {
            let me = this.bind();
            let changed = me.world.changed.iter();
            changed
                .filter_map(|&slot| {
                    let id = me.id_of(slot);
                    let arsenal = arsenals.get(id)?.try_to::<Gd<Object>>().ok()?;
                    let p = me.world.player(slot)?;
                    let mut clocks = p.arsenal.clocks().to_vec();
                    clocks.extend(p.extras().0);
                    let row = Row {
                        held: p.arsenal.held(),
                        pools: p.arsenal.pools.rows().to_vec(),
                        clocks,
                    };
                    Some((id, arsenal, row))
                })
                .collect()
        };
        let told = rig_in.is_valid();
        let mut left = Vec::new();
        NAMES.with(|n| {
            let rebuilds = table.has_method(&n._rebuild);
            for (id, mut arsenal, row) in rows {
                if !arsenal.is_instance_valid() {
                    continue;
                }
                let Some(mut told_box) = field::<VarArray>(&arsenal, &n._revision_box) else {
                    left.push(id);
                    continue;
                };
                told_box.set(1, false);
                let mut pieces = pieces_of(n, &arsenal, &row.held, &defs);
                if pieces.is_none() && rebuilds {
                    let held = PackedFloat64Array::from(row.held.concat());
                    let args = [held.to_variant(), arsenal.to_variant()];
                    if table
                        .call(&n._rebuild, &args)
                        .try_to::<bool>()
                        .unwrap_or(false)
                    {
                        pieces = pieces_of(n, &arsenal, &row.held, &defs);
                    }
                }
                let Some(pieces) = pieces else {
                    left.push(id);
                    continue;
                };
                for (mut piece, values) in pieces.into_iter().zip(&row.held) {
                    write_piece(n, &mut piece, values);
                }
                write_pools(n, &arsenal, &row.pools, &pools);
                write_clocks(n, &mut arsenal, &row.clocks);
                if told {
                    let clocks = PackedFloat64Array::from(row.clocks);
                    rig_in.call(&[id.to_variant(), clocks.to_variant()]);
                }
                put(&mut arsenal, &n._lane_dirty, false);
                if is(&told_box.at(2), table.instance_id()) {
                    told_box.set(3, id);
                } else {
                    arsenal.call(&n._table_is, &[table.to_variant(), id.to_variant()]);
                }
                told_box.set(1, true);
            }
        });
        PackedInt64Array::from(left)
    }

    /// Emits what the last [method turns] did ([method events]) on the signals of [param arsenals] (`{player:
    /// GSWeaponArsenal}`), in the order things happened. [param pools] names the pools. A listener may write to any
    /// arsenal, seat or unseat one, or ask this world anything.
    #[func(gd_self)]
    fn raise_events(this: Gd<Self>, arsenals: AnyDictionary, pools: AnyArray) {
        crate::calls::hit("GSSimWorld.raise_events");
        // Copied out first: nothing here may be borrowed while a listener runs.
        let told: Vec<(i64, [f64; 4])> = {
            let me = this.bind();
            let events = me.world.events.iter();
            events
                .map(|(slot, event)| (me.id_of(*slot), event_row(event)))
                .collect()
        };
        if told.is_empty() {
            return;
        }
        NAMES.with(|n| {
            for (id, [kind, a, b, _]) in told {
                let arsenal = arsenals.get(id).map(|v| v.try_to::<Gd<Object>>());
                let Some(Ok(mut arsenal)) = arsenal else {
                    continue;
                };
                if !arsenal.is_instance_valid() {
                    continue;
                }
                emit(n, &mut arsenal, [kind, a, b], &pools);
            }
        });
    }
}

/// One event on the arsenal's own signal.
fn emit(n: &Names, arsenal: &mut Gd<Object>, [kind, a, b]: [f64; 3], pools: &AnyArray) {
    let (a, b) = (a as i64, b as i64);
    let one = [a.to_variant()];
    let two = [a.to_variant(), b.to_variant()];
    match kind as i64 {
        0 => arsenal.emit_signal(&n.dry_used, &one),
        1 => arsenal.emit_signal(&n.reload_started, &one),
        2 => arsenal.emit_signal(&n.reload_finished, &two),
        3 => arsenal.emit_signal(&n.charge_full, &one),
        4 => arsenal.emit_signal(&n.switched, &two),
        5 => arsenal.emit_signal(&n.fire_mode_changed, &two),
        6 => {
            let Some(pool) = pools.get(a as usize) else {
                return;
            };
            arsenal.emit_signal(&n.ammo_changed, &[pool, b.to_variant()])
        }
        _ => arsenal.emit_signal(&n.carried_changed, &[]),
    };
}

/// One turn of an arsenal that has no seat in a world, written into the script. False, with nothing written, when the
/// script carries other weapons than `held`.
pub(crate) fn write_one(
    arsenal: &mut Gd<Object>,
    held: &[[f64; 14]],
    rows: &[(i64, i64)],
    clocks: &[f64],
    defs: &AnyArray,
    pools: &AnyArray,
) -> bool {
    NAMES.with(|n| {
        let Some(pieces) = pieces_of(n, arsenal, held, defs) else {
            return false;
        };
        for (mut piece, values) in pieces.into_iter().zip(held) {
            write_piece(n, &mut piece, values);
        }
        write_pools(n, arsenal, rows, pools);
        write_clocks(n, arsenal, clocks);
        true
    })
}

/// What such a turn did ([`event_row`]), on the arsenal's signals, in the order things happened.
pub(crate) fn raise(arsenal: &mut Gd<Object>, events: &[[f64; 4]], pools: &AnyArray) {
    NAMES.with(|n| {
        for &[kind, a, b, _] in events {
            emit(n, arsenal, [kind, a, b], pools);
        }
    });
}

/// The script's weapon behind each held row; `None` when the script carries others.
fn pieces_of(
    n: &Names,
    arsenal: &Gd<Object>,
    held: &[[f64; 14]],
    defs: &AnyArray,
) -> Option<Vec<Gd<Object>>> {
    let slots = field::<AnyDictionary>(arsenal, &n._slots)?;
    let shelf = field::<AnyDictionary>(arsenal, &n._shelf)?;
    let mut total = slots.len();
    for (_, list) in shelf.iter_shared() {
        total += list.try_to::<AnyArray>().ok()?.len();
    }
    if total != held.len() {
        return None;
    }
    let mut shelved: HashMap<i64, usize> = HashMap::new();
    held.iter()
        .map(|row| {
            let number = row[0] as i64;
            let piece = if row[1] == 0.0 {
                slots.get(number)?
            } else {
                let nth = shelved.entry(number).or_default();
                *nth += 1;
                shelf
                    .get(number)?
                    .try_to::<AnyArray>()
                    .ok()?
                    .get(*nth - 1)?
            };
            let piece = piece.try_to::<Gd<Object>>().ok()?;
            let def = piece.get(&n.def).object_id_unchecked()?;
            let known = defs.get(row[2] as usize)?;
            is(&known, def).then_some(piece)
        })
        .collect()
}

fn write_piece(n: &Names, piece: &mut Gd<Object>, row: &[f64; 14]) {
    put_new(piece, &n.magazine, row[3] as i64);
    put_new(piece, &n.fire_mode_index, row[4] as i64);
    let Some(behaviour) = field::<Gd<Object>>(piece, &n.behaviour) else {
        return;
    };
    let Some(state) = field::<AnyDictionary>(&behaviour, &n.state) else {
        return;
    };
    any_dict::edit(state, |state| {
        for ((key, whole), &value) in n.state_keys().into_iter().zip(&row[STATE..]) {
            if value.is_nan() {
                state.remove(key);
            } else if whole {
                state.set(key, value as i64);
            } else {
                state.set(key, value);
            }
        }
    });
}

fn write_pools(n: &Names, arsenal: &Gd<Object>, rows: &[(i64, i64)], pools: &AnyArray) {
    let Some(mut ammo) = field::<Gd<Object>>(arsenal, &n._ammo) else {
        return;
    };
    let now = |ammo: &Gd<Object>, of: &StringName, pool: &Variant| -> i64 {
        let kept = field::<AnyDictionary>(ammo, of).and_then(|d| d.get(pool));
        kept.and_then(|v| v.try_to().ok()).unwrap_or(0)
    };
    for (i, &(count, cap)) in rows.iter().enumerate() {
        let Some(pool) = pools.get(i) else {
            return;
        };
        if now(&ammo, &n._caps, &pool) != cap {
            ammo.call(&n.set_cap, &[pool.clone(), cap.to_variant()]);
        }
        if now(&ammo, &n._pools, &pool) != count {
            ammo.call(&n.set_count, &[pool, count.to_variant()]);
        }
    }
}

/// `_take_clocks`: the ones another object watches only when they moved, the weapon in hand last.
fn write_clocks(n: &Names, a: &mut Gd<Object>, c: &[f64]) {
    debug_assert!(c.len() >= CLOCKS);
    put_new(a, &n._next_use_tick, c[2] as i64);
    put_new(a, &n._use_index, c[3] as i64);
    put_new(a, &n._switch_to, c[4] as i64);
    put_new(a, &n._holstering, c[6] != 0.0);
    put_new(a, &n._charge_announced, c[11] != 0.0);
    put_new(a, &n._previous, c[1] as i64);
    put_new(a, &n._burst_left, c[9] as i64);
    put_new(a, &n._charge_started, c[10] as i64);
    put_new(a, &n._held_ticks, c[12] as i64);
    put_new(a, &n._buffer_until, c[13] as i64);
    put_new(a, &n._switch_done_tick, c[5] as i64);
    put_new(a, &n._reload_done_tick, c[8] as i64);
    put_new(a, &n._reloading, c[7] != 0.0);
    put_new(a, &n._current, c[0] as i64);
}

/// Writes `value` when the script holds another. The setters only mirror the value into the lane row, so an equal write
/// is not missed.
fn put_new<T: ToGodot + FromGodot + PartialEq>(obj: &mut Gd<Object>, name: &StringName, value: T) {
    if field::<T>(obj, name).as_ref() != Some(&value) {
        put(obj, name, value);
    }
}
