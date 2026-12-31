//! The roster-wide passes of the players' call: the volume marks, the walk's question (`GSSimPlayerState.run_walk`), the
//! post-head pass and what a held turn leaves out of them. What a map or a rule changed is told by the scripts' hooks.

use std::cell::{Cell, RefCell};

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::bot_world::made;
use super::{as_object, global, object};
use crate::names::{held, names, read, write};

type Obj = Gd<Object>;
#[cfg(feature = "volumes")]
static PREFILTER: crate::stock::Stock =
    crate::stock::Stock::new("fc_volume_prefilter.gd", &["_build", "_tell_batch"]);

/// Floats per row of the walk's answer: 0.0 for a turn to walk whole, else a quiet one, then what the turn needs.
const OUT: usize = 5;
/// Metres above the fall-out height a quiet player's feet stay.
const FLOOR_MARGIN: f64 = 0.01;
/// The furthest a player may have moved from where the tick started and still skip the volumes, in metres.
const SLACK: f64 = 1.0;
/// The controller batch's row of a player without a motor tick.
const NO_MOTOR: i64 = -2;
/// What `run_walk` is asked for: quiet turns, and the weapon turns left out.
const WALK_HOW: i64 = 2 | 16;
/// Floats per row the post-head pass reads.
const HEAD_IN: usize = 3;

names!(Names {
    // The scripts' settled answers.
    checked = "_checked", settled = "_ok", available, ready, runs = "_runs", runs_ready, idle_row_lane, head_verify,
    // The volume set.
    map_id = "_map_id", mech_id = "_mech_id", pits_n = "_pits", pushes_n = "_pushes", gravity_n = "_gravity", conveyors_n = "_conveyors", water_n = "_water", ladders_n = "_ladders", usable = "_usable", boxes = "_boxes", builds = "_builds", build = "_build", told_batch = "_told_batch", told_build = "_told_build", told_gravity = "_told_gravity", told = "_told", tell_batch = "_tell_batch", native_now = "_native", mark, below = "BELOW", above = "ABOVE", slop = "SLOP", top = "TOP",
    // The map.
    map = "_map", mechanics, pits, pushes, gravity, conveyors, water, ladders, size, pit_body = "PIT_BODY",
    // The walk.
    set_walk_rules, tell_rests, run_walk, walk_lanes, rests, stamp, tell, refused, passes, live, light = "BUTTON", weapon_cooling_row, cooling_lane, wide_lanes, spans, leave_turns, roster = "_roster",
    // The turns.
    modes_build = "_modes_build", modes_gravity = "_modes_gravity", tell_modes = "_tell_modes", places, native, run, span_rows, controller, motor, tunables,
    // The heads, the fill and the leave.
    heads, give, post_head, delta = "_delta", follow, ready_to,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// What the passes keep between their hooks.
#[derive(Default)]
pub(super) struct Passes {
    answered: Cell<Option<i64>>,
    out: RefCell<PackedFloat64Array>,
    ruled: RefCell<Option<Obj>>,
    loops: RefCell<Option<Obj>>,
    /// Roster rows from the first on whose turns were over when the passes ran, and in which tick.
    done: Cell<(i64, usize)>,
}

/// One tick's roster as the walk is asked about it.
pub(super) struct Roster<'a> {
    pub tick: i64,
    pub ids: &'a AnyArray,
    pub players: &'a AnyDictionary,
    pub rows: PackedInt32Array,
    pub pairs: Variant,
    pub motor_rows: PackedInt32Array,
}

/// A script's `method`, asked once: its statics `_checked` and `_ok` hold the answer after that.
fn settled(class: &Option<Obj>, method: impl Fn(&Names) -> &StringName) -> bool {
    let Some(mut class) = class.clone() else {
        return false;
    };
    NAMES.with(|k| {
        if read(&class, &k.checked) {
            return read(&class, &k.settled);
        }
        class.call(method(k), &[]).booleanize()
    })
}

/// Whether the libraries hold what the walk's rows need (`FcWalkRows.available`).
pub(super) fn walk_available(walk: &Option<Obj>) -> bool {
    settled(walk, |k| &k.available)
}

/// Whether the walk may run while gs-sim takes the weapon turns after it.
pub(super) fn walk_ready(walk: &Option<Obj>, player: &Option<Obj>) -> bool {
    walk_available(walk)
        && player.as_ref().is_some_and(|p| {
            NAMES.with(|k| read(p, &k.idle_row_lane) && !read::<bool>(p, &k.head_verify))
        })
}

/// Whether the passes may be asked again after a held turn (`FcWalkHeld.ready`).
pub(super) fn held_ready(class: &Option<Obj>) -> bool {
    settled(class, |k| &k.ready)
}

/// Whether gs-player-controller's batch has the run of turns (`FcRosterTurn.runs_ready`).
pub(super) fn runs_ready(class: &Option<Obj>) -> bool {
    let Some(mut class) = class.clone() else {
        return false;
    };
    NAMES.with(|k| match read::<i64>(&class, &k.runs) {
        known if known >= 0 => known == 1,
        _ => class.call(&k.runs_ready, &[]).booleanize(),
    })
}

/// The first of `rows` past place `after` that is zero or more.
pub(super) fn next_row(rows: &PackedInt32Array, after: i64) -> Option<i64> {
    let from = usize::try_from(after + 1).unwrap_or(0);
    let found = rows.as_slice().iter().skip(from).find(|row| **row >= 0);
    found.map(|row| i64::from(*row))
}

/// Whether the motor's answer of the next row after roster row `i` is still to come.
pub(super) fn waits(rows: &PackedInt32Array, i: i64, motor: &Obj) -> bool {
    let Some(next) = next_row(rows, i) else {
        return false;
    };
    #[cfg(all(
        feature = "killview",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    if let Ok(rows) = motor
        .get("_native_rows")
        .try_to::<Gd<crate::player_controller::batch_rows::GSSimMotorRows>>()
    {
        return rows.bind().ready_to(motor.clone(), next, next + 1) == next;
    }
    let args = [next.to_variant(), (next + 1).to_variant()];
    let to = NAMES.with(|k| motor.clone().call(&k.ready_to, &args));
    to.try_to::<i64>().is_ok_and(|to| to == next)
}

fn size(of: &Obj, list: &StringName) -> i64 {
    let list = of.get(list);
    if let Ok(list) = list.try_to::<AnyArray>() {
        return list.len() as i64;
    }
    if list.is_nil() {
        return 0;
    }
    let n = NAMES.with(|k| list.call(&k.size, &[]));
    n.try_to().unwrap_or_default()
}

/// Whether the prefilter's volume set is the one of `map` and what it holds now, built again when it is not.
pub(crate) fn volumes_ready(pre: &mut Obj, map: Option<&Obj>) -> bool {
    let Some(map) = map else {
        return false;
    };
    NAMES.with(|k| {
        let same = |of: &Obj, list: &StringName, told: &StringName| {
            size(of, list) == read::<i64>(pre, told)
        };
        let known = map.instance_id().to_i64() == read::<i64>(pre, &k.map_id)
            && same(map, &k.pits, &k.pits_n)
            && match held::<Object>(map, &k.mechanics) {
                None => read::<i64>(pre, &k.mech_id) == 0,
                Some(mech) => {
                    mech.instance_id().to_i64() == read::<i64>(pre, &k.mech_id)
                        && same(&mech, &k.pushes, &k.pushes_n)
                        && same(&mech, &k.gravity, &k.gravity_n)
                        && same(&mech, &k.conveyors, &k.conveyors_n)
                        && same(&mech, &k.water, &k.water_n)
                        && same(&mech, &k.ladders, &k.ladders_n)
                }
            };
        if known {
            return read(pre, &k.usable);
        }
        #[cfg(feature = "volumes")]
        if PREFILTER.extends(pre) && PREFILTER.own(pre) & 1 == 0 {
            return super::places::build(pre, map);
        }
        pre.call(&k.build, &[map.to_variant()]).booleanize()
    })
}

/// The set of the map [volumes_ready] was last asked about; nil when it has no volume, so every player is clear.
pub(super) fn volumes(pre: &Obj) -> Variant {
    NAMES.with(|k| {
        if read::<i64>(pre, &k.boxes) > 0 {
            pre.get(&k.native_now)
        } else {
            Variant::nil()
        }
    })
}

/// Marks this tick's batched players whose tick start is clear of every volume.
pub(super) fn mark(
    pre: &mut Obj,
    tick: i64,
    ids: &AnyArray,
    players: &AnyDictionary,
    rows: PackedInt32Array,
) {
    let first = rows.as_slice().iter().position(|&row| row != -1);
    let Some(id) = first.and_then(|first| ids.get(first)) else {
        return;
    };
    let Some(first) = players.get(&id).as_ref().and_then(as_object) else {
        return;
    };
    NAMES.with(|k| {
        let ready = volumes_ready(pre, held::<Object>(&first, &k.map).as_ref());
        if let Some(mut native) = held::<Object>(pre, &k.native_now) {
            #[cfg(feature = "volumes")]
            if let Ok(stock) = native.clone().try_cast::<crate::volumes::GSSimVolumes>() {
                stock.bind().mark(
                    tick,
                    ids.to_variant(),
                    players.clone(),
                    rows,
                    ready,
                    read(pre, &k.below),
                    read(pre, &k.above),
                );
                return;
            }
            native.call(
                &k.mark,
                &[
                    tick.to_variant(),
                    ids.to_variant(),
                    players.to_variant(),
                    rows.to_variant(),
                    ready.to_variant(),
                    pre.get(&k.below),
                    pre.get(&k.above),
                ],
            );
        }
    });
}

/// Whether the motor batch runs the pushes, gravity volumes and conveyors of `map` for players of `gravity`. The script
/// tells it once a map, batch and gravity.
fn on_batch(k: &Names, pre: &mut Obj, batch: &Obj, map: &Obj, gravity: f64) -> bool {
    let Some(native) = object(batch, "_native") else {
        return false;
    };
    if map.get(&k.mechanics).is_nil() || read::<i64>(pre, &k.boxes) == 0 {
        return false;
    }
    if native.instance_id().to_i64() == read::<i64>(pre, &k.told_batch)
        && read::<i64>(pre, &k.builds) == read::<i64>(pre, &k.told_build)
        && read::<f64>(pre, &k.told_gravity) == gravity
    {
        return read(pre, &k.told);
    }
    #[cfg(feature = "volumes")]
    if PREFILTER.extends(pre) && PREFILTER.own(pre) & 2 == 0 {
        return super::places::batch(pre, &native, map, gravity);
    }
    let args = [native.to_variant(), map.to_variant(), gravity.to_variant()];
    pre.call(&k.tell_batch, &args).booleanize()
}

/// Lets a run of turns also take the players near a volume of `map`. `any`: one of the players, who all have its gravity
/// and modes.
pub(super) fn turn_places(
    turn: &mut Obj,
    turns: &Obj,
    map: &Variant,
    pre: Option<Obj>,
    batch: &Obj,
    any: &Obj,
) -> Option<()> {
    let mut pre = pre?;
    let map = as_object(map);
    NAMES.with(|k| {
        let motor = held::<Object>(&held::<Object>(any, &k.controller)?, &k.motor)?;
        let gravity: f64 = read(&held::<Object>(&motor, &k.tunables)?, &k.gravity);
        let mut near = Variant::nil();
        if let Some(map) = &map
            && volumes_ready(&mut pre, Some(map))
            && on_batch(k, &mut pre, batch, map, gravity)
        {
            near = volumes(&pre);
            let builds: i64 = read(&pre, &k.builds);
            if builds != read::<i64>(turn, &k.modes_build)
                || gravity != read::<f64>(turn, &k.modes_gravity)
            {
                write(turn, &k.modes_build, builds);
                write(turn, &k.modes_gravity, gravity);
                let args = [map.to_variant(), any.to_variant(), gravity.to_variant()];
                #[cfg(feature = "volumes")]
                {
                    static TURN: crate::stock::Stock =
                        crate::stock::Stock::new("fc_roster_turn.gd", &["_tell_modes"]);
                    if TURN.extends(turn) && TURN.own(turn) == 0 {
                        super::places::modes(turns, map, any, gravity)?;
                    } else {
                        turn.call(&k.tell_modes, &args);
                    }
                }
                #[cfg(not(feature = "volumes"))]
                turn.call(&k.tell_modes, &args);
            }
        }
        let mut turns = turns
            .clone()
            .try_cast::<crate::roster_turn::GSSimRosterTurn>()
            .ok()?;
        turns.bind_mut().places(
            near.try_to().ok(),
            global("res://maps/fc_ladder_mode.gd"),
            global("GSFpsSwimMode"),
            read(&global("res://maps/fc_map.gd")?, &k.pit_body),
            read(&pre, &k.slop),
            read(&pre, &k.top),
        );
        Some(())
    })
}

/// The rows a run of turns leaves alone: the settled runs' (`spans`) and the script's `readers`.
pub(super) fn turn_marks(
    batch: &Obj,
    spans: bool,
    readers: &PackedInt32Array,
    players: usize,
) -> PackedByteArray {
    let mut marks = if spans {
        NAMES.with(|k| read::<PackedByteArray>(batch, &k.span_rows))
    } else {
        PackedByteArray::new()
    };
    if !readers.is_empty() {
        marks.resize(marks.len().max(players));
        let marks = marks.as_mut_slice();
        for &i in readers.as_slice() {
            if let Some(mark) = usize::try_from(i).ok().and_then(|i| marks.get_mut(i)) {
                *mark = 1;
            }
        }
    }
    marks
}

/// The post-head pass over the roster's motor rows, after the motor batch ran.
pub(super) fn heads(reads: Option<Obj>, native: Option<Obj>, on: &Roster) -> Option<()> {
    let mut reads = made(&mut reads?)?
        .try_cast::<crate::roster_reads::GSSimRosterReads>()
        .ok()?;
    let asked =
        reads
            .bind_mut()
            .heads(on.tick, on.ids.clone(), on.players.clone(), on.rows.clone());
    if !asked.is_empty() {
        let n = (asked.len() / HEAD_IN) as i64;
        #[cfg(all(feature = "players", feature = "events"))]
        let said = native?
            .try_cast::<crate::server_tick::GSSimServerTick>()
            .ok()?
            .bind_mut()
            .post_head(asked, n, SLACK);
        #[cfg(not(all(feature = "players", feature = "events")))]
        let said = native?
            .call(
                "post_head",
                &[asked.to_variant(), n.to_variant(), SLACK.to_variant()],
            )
            .try_to()
            .ok()?;
        reads.bind_mut().give(said);
    }
    Some(())
}

/// The roster fill's loops; `keys`: the buttons that always run the input, told when they are made.
pub(super) fn fill(fill: Option<Obj>, keys: impl FnOnce() -> Variant) -> Option<Obj> {
    let mut fill = fill?;
    let known = object(&fill, "_native");
    known.or_else(|| {
        #[cfg(feature = "volumes")]
        {
            static FILL: crate::stock::Stock =
                crate::stock::Stock::new("fc_roster_fill.gd", &["ready"]);
            if FILL.extends(&fill) && FILL.own(&fill) == 0 {
                let command = fill
                    .get("COMMAND")
                    .try_to::<Gd<godot::classes::Script>>()
                    .ok()?;
                let mut native = crate::roster_fill::GSSimRosterFill::new_gd();
                native.bind_mut().setup(
                    Callable::invalid(),
                    command,
                    crate::roster_tick::GROUND,
                    super::int(&keys()),
                );
                fill.set("_native", &native.to_variant());
                return Some(native.upcast());
            }
        }
        as_object(&NAMES.with(|k| fill.call(&k.ready, &[keys()])))
    })
}

/// The roster leave's loops for ticks of `delta`.
pub(super) fn leave(leave: Option<Obj>, delta: f64) -> Option<Obj> {
    let mut leave = leave?;
    NAMES.with(|k| {
        let Some(mut native) = held::<Object>(&leave, &k.native_now) else {
            static LEAVE: crate::stock::Stock =
                crate::stock::Stock::new("fc_roster_leave.gd", &["ready"]);
            if !LEAVE.extends(&leave) || LEAVE.own(&leave) != 0 {
                return as_object(&leave.call(&k.ready, &[delta.to_variant()]));
            }
            let mut made = crate::roster_leave::GSSimRosterLeave::new_gd();
            made.bind_mut().setup(Callable::invalid(), 1 << 8);
            leave.set("_native", &made.to_variant());
            made.bind_mut().follow(delta, SLACK);
            write(&mut leave, &k.delta, delta);
            return Some(made.upcast());
        };
        if read::<f64>(&leave, &k.delta) != delta {
            write(&mut leave, &k.delta, delta);
            let mut table = native
                .clone()
                .try_cast::<crate::roster_leave::GSSimRosterLeave>()
                .ok()?;
            table.bind_mut().follow(delta, SLACK);
        }
        Some(native)
    })
}

fn add(script: &str, of: Option<Obj>, name: &StringName) {
    let Some(mut of) = of else {
        godot_error!("GSSimFcPlayersCall: no {script}");
        return;
    };
    let now: i64 = read(&of, name);
    write(&mut of, name, now + 1);
}

impl Passes {
    /// The turns of the first `count` roster rows are over in tick `tick`.
    pub(super) fn over(&self, count: i64, tick: i64) {
        self.done.set((tick, usize::try_from(count).unwrap_or(0)));
    }

    /// Leaves the rows that are done in tick `tick` out of `rows`; the answer is what they held.
    pub(super) fn hide(&self, rows: &mut PackedInt32Array, tick: i64) -> Vec<i32> {
        let (at, done) = self.done.get();
        if at != tick || done == 0 {
            return Vec::new();
        }
        let n = done.min(rows.len());
        let held = &mut rows.as_mut_slice()[..n];
        let kept = held.to_vec();
        held.fill(-1);
        kept
    }

    pub(super) fn answered(&self, tick: i64) -> bool {
        self.answered.get() == Some(tick)
    }

    pub(super) fn out(&self) -> PackedFloat64Array {
        self.out.borrow().clone()
    }

    /// One byte per roster row, 1 where the walk's answer lets a turn be taken in a run.
    pub(super) fn spans(&self, tick: i64) -> Variant {
        let loops = self.loops.borrow().clone();
        let spans = loops
            .and_then(|l| l.try_cast::<crate::roster_walk::GSSimRosterWalk>().ok())
            .map(|l| l.bind().spans(tick).to_variant());
        spans.unwrap_or_else(|| PackedByteArray::new().to_variant())
    }

    /// One word per row of the run just taken: the player's LEFT flags, or -1 for a turn to walk whole.
    pub(super) fn left(&self, from: i64, to: i64) -> Variant {
        let state = self.ruled.borrow().clone();
        #[cfg(all(
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "volumes"
        ))]
        let words = state
            .and_then(|s| s.try_cast::<crate::player_state::GSSimPlayerState>().ok())
            .map(|mut s| s.bind_mut().leave_turns(from, to).to_variant());
        #[cfg(not(all(
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "volumes"
        )))]
        let words = state.map(|mut s| s.call("leave_turns", &[from.to_variant(), to.to_variant()]));
        words.unwrap_or_else(|| PackedInt32Array::new().to_variant())
    }

    /// Answers the roster in one `run_walk` call and stamps each player's lane and turn; without an answer every turn is
    /// walked whole.
    pub(super) fn walk(
        &self,
        class: &Option<Obj>,
        rows: Option<Obj>,
        state: Option<Obj>,
        pre: Option<Obj>,
        on: &Roster,
    ) -> Option<()> {
        let (mut state, mut pre) = (state?, pre?);
        NAMES.with(|k| {
            let first = as_object(&on.players.get(&on.ids.get(0)?)?)?;
            let map = held::<Object>(&first, &k.map)?;
            if !volumes_ready(&mut pre, Some(&map)) || super::turn_start::acts(&map) {
                return None;
            }
            self.rule(k, &mut state, &pre)?;
            let mut loops = self
                .tell(k, &state, rows?, on)?
                .try_cast::<crate::roster_walk::GSSimRosterWalk>()
                .ok()?;
            let rests = loops.bind().rests(on.motor_rows.clone(), NO_MOTOR as i32);
            #[cfg(all(
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "volumes"
            ))]
            let (out, lanes) = {
                let mut state = state
                    .try_cast::<crate::player_state::GSSimPlayerState>()
                    .ok()?;
                let mut state = state.bind_mut();
                state.tell_rests(on.tick, rests);
                let out = state.run_walk(
                    on.tick,
                    WALK_HOW,
                    map.instance_id().to_i64(),
                    super::turn_start::bottom(&map),
                    volumes(&pre).try_to().ok(),
                );
                (out, state.walk_lanes())
            };
            #[cfg(not(all(
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "volumes"
            )))]
            let (out, lanes) = {
                state.call(&k.tell_rests, &[on.tick.to_variant(), rests.to_variant()]);
                let out: PackedFloat64Array = state
                    .call(
                        &k.run_walk,
                        &[
                            on.tick.to_variant(),
                            WALK_HOW.to_variant(),
                            map.instance_id().to_i64().to_variant(),
                            super::turn_start::bottom(&map).to_variant(),
                            volumes(&pre),
                        ],
                    )
                    .try_to()
                    .ok()?;
                (
                    out,
                    state
                        .call(&k.walk_lanes, &[])
                        .try_to::<PackedInt32Array>()
                        .ok()?,
                )
            };
            *self.out.borrow_mut() = out.clone();
            if out.len() != on.ids.len() * OUT || lanes.len() != on.ids.len() {
                return None;
            }
            loops
                .bind_mut()
                .stamp(on.tick, out, OUT as i64, lanes, false, 0);
            self.answered.set(Some(on.tick));
            add("FcWalkRows", class.clone(), &k.passes);
            Some(())
        })
    }

    /// A new player table is told the walk's rules once.
    fn rule(&self, k: &Names, state: &mut Obj, pre: &Obj) -> Option<()> {
        if self.ruled.borrow().as_ref() == Some(&*state) {
            return Some(());
        }
        let light = global("res://game/fc_flashlight.gd")?.get(&k.light);
        *self.ruled.borrow_mut() = Some(state.clone());
        #[cfg(all(
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "volumes"
        ))]
        state
            .clone()
            .try_cast::<crate::player_state::GSSimPlayerState>()
            .ok()?
            .bind_mut()
            .set_walk_rules(
                SLACK,
                FLOOR_MARGIN,
                super::int(&light),
                read(pre, &k.below),
                read(pre, &k.above),
            );
        #[cfg(not(all(
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "volumes"
        )))]
        state.call(
            &k.set_walk_rules,
            &[
                SLACK.to_variant(),
                FLOOR_MARGIN.to_variant(),
                light,
                pre.get(&k.below),
                pre.get(&k.above),
            ],
        );
        Some(())
    }

    /// gs-sim reads the players and tells the table what changed since the last tick (weapons, commands, gates). `None`
    /// when it does not answer: nobody to ask, commands not told in one call, a player of its own kind.
    fn tell(&self, k: &Names, state: &Obj, rows: Obj, on: &Roster) -> Option<Obj> {
        *self.loops.borrow_mut() = None;
        let told = global("res://game/fc_walk_told.gd");
        let live = held::<Object>(told.as_ref()?, &k.live)?;
        if live != *state {
            return None;
        }
        let walk = global("res://game/fc_roster_walk.gd");
        let mut native = made(&mut held::<Object>(&rows, &k.roster)?)?;
        let body = global("res://game/fc_player_sim.gd")?;
        let wide = global("res://game/fc_arsenal_switches.gd")
            .is_some_and(|switches| read(&switches, &k.wide_lanes));
        let cooling = read(&body, &k.weapon_cooling_row) && read(&body, &k.cooling_lane);
        let mut loops = native
            .clone()
            .try_cast::<crate::roster_walk::GSSimRosterWalk>()
            .ok()?;
        let said = loops.bind_mut().tell(
            state.clone().try_cast().ok()?,
            on.players.clone(),
            on.ids.clone(),
            on.rows.clone(),
            on.pairs.try_to().ok()?,
            on.tick,
            i64::from(cooling) | i64::from(wide) << 1,
            super::int(&super::thrown_slot()?),
        );
        if said < 0 {
            add("FcRosterWalk", walk, &k.refused);
            return None;
        }
        *self.loops.borrow_mut() = Some(native.clone());
        add("FcRosterWalk", walk, &k.passes);
        if said == 0 {
            return None;
        }
        add("FcWalkTold", told, &k.passes);
        Some(native)
    }
}
