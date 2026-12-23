//! `GSSimRosterWalk`: the per-player reads and marks around `GSSimPlayerState.run_walk`, over the players' own objects.
//! Fatal Contact's `FcWalkRows._push`, `_tell_rests` and `_stamp` are the specification.

use crate::roster_tick::{field, is, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::collections::HashMap;

/// The answers of `run_walk`.
const QUIET: f64 = 0.0;
const SETTLED: f64 = 2.0;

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
    // A player.
    controller, state_row, weapons, view, rust_turn, _head_rev, _head_reach, _volumes_clear_tick, _settled_tick,
    _settled_at, _quiet_tick, _aim_tick, _aim_pitch, _aim_at,
    // Its row and weapons.
    gate_stale, gate_rev, guard_linked, lane, lane_tick, arsenal,
    // Its controller, motor and tunables.
    motor, tunables, revision, state, batch_dirty, yaw, pitch,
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
        let n = ids.len();
        self.asked.clear();
        self.pitches.clear();
        self.pitches.resize(n, f64::NAN);
        self.rows.truncate(n);
        self.rows.resize_with(n, || None);
        let refused = PackedInt32Array::from([-1]);
        if rows.len() != n {
            return refused;
        }
        let mut stale = Vec::new();
        for (i, &row) in rows.as_slice().iter().enumerate() {
            if row < 0 {
                continue;
            }
            self.enrol(i, players.get(&ids.at(i)));
            let Some(r) = &self.rows[i] else {
                return refused;
            };
            if !r.plain {
                return refused;
            }
            let k = &self.k;
            if r.weapons.get(&k.arsenal).is_nil() {
                continue;
            }
            let Some((clear, fresh)) = gate(k, r, tick) else {
                return refused;
            };
            if !fresh {
                stale.push(i as i32);
            }
            let Some(pitch) = object(&r.controller, &k.state).and_then(|s| field(&s, &k.pitch))
            else {
                return refused;
            };
            self.pitches[i] = pitch;
            self.asked.push(Asked { at: i, clear });
        }
        PackedInt32Array::from(&stale[..])
    }

    /// Reads the gates of [param rows] again once a script wrote them.
    #[func]
    fn again(&mut self, rows: PackedInt32Array, tick: i64) {
        crate::calls::hit("GSSimRosterWalk.again");
        for a in &mut self.asked {
            if rows.as_slice().binary_search(&(a.at as i32)).is_ok() {
                let read = self.rows[a.at]
                    .as_ref()
                    .and_then(|r| gate(&self.k, r, tick));
                a.clear = read.is_some_and(|(clear, _)| clear);
            }
        }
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
}

impl GSSimRosterWalk {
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
