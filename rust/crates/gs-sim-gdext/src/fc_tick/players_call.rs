//! `GSSimFcPlayersCall`: the batched loop's one gs-player-controller call and the rows' hooks it makes (live, post,
//! span, active, input). Counters are summed here and written to the game once, at the end of the tick.
//!
//! Hooks re-enter through overrides, so no state is borrowed across a call into the game.

use std::cell::RefCell;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Time;
use godot::prelude::*;

use super::client_bits::GSSimFcClientBits;
use super::input::{activity_stride, batched_input};
use super::probe::Probe;
use super::roster_passes::{self as passes, Passes, Roster};
use super::{as_object, object};
use crate::fatal_contact::demo_stats;
use crate::names::{held, names, read, read_array, write};

type Obj = Gd<Object>;

names!(Keys {
    // The game's.
    _tick, _players, _ctl_batch, _ctl_controllers, _motor_batch, _motor_post_row, _rust_tick, _native_tick, _native_tick_on, _batch_rows, _batch_pairs, _head_due, _head_ids, _surf_after, _volume_pre, _walk_rows, _roster_fill, _roster_turn, _roster_leave, _reads, _whole_turn, _activity, _hull_grid, _protect_anchor, _post_native, _demo_gated, demo_stats, map, post_outcome_fast_count, input_keys = "INPUT_KEYS", _pc_ids, _pc_shots, _pc_hull_world, _pc_delta, _pc_surfing, _pc_fine, _pc_mark_due, _pc_post_from, _pc_input_fn, _pc_rest, // A player's.
    health, alive, _quiet_tick, rust_turn, _head_tick, ctl_usec, // The other parts'.
    live, ran, guns, orders, armed, turns_on, native, state, rows, resize, tick_filled, span, span_post, span_rests, span_rows, active, faults, batch_faults, runs, run_ahead, answered, mechanics, run, roster, begin_tick, whole_turns, demo_readers, keep_whole, finish, finish_headed, set_roster, take_rest, take_headed, walk_rows, take, tallies, least, asks, walk_lean, lean_tick, head_fast, mechanics_skips, post_outcome_fast, on, taken, refused, headed, rested, quiet_lean, fill_calls, player_calls, pc_fill, // Script constants.
    player = "FcPlayer", turn_class = "FcRosterTurn", leave_class = "FcRosterLeave", walk_class = "FcWalkRows", held_class = "FcWalkHeld", census = "FcWeaponCensus", probe = "FcFrameProbe", pass_class = "FcPlayerPass", tick_class = "FcNativeTick", grid_class = "FcHullGrid", own_class = "FcOwnTick", demo_class = "FcDemoSource", own_native = "native", headed_key = "HEADED", taken_key = "TAKEN", carried = "CARRIED", unprotected = "UNPROTECTED", turns = "TURNS", let_go = "LET_GO", spent = "SPENT", quiets = "QUIETS", firsts = "FIRSTS", hulls = "HULLS", mechanics_key = "MECHANICS", whole_all = "WHOLE_ALL", whole_none = "WHOLE_NONE", whole_read = "WHOLE_READ",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The scripts whose static members the hooks read and count on.
#[derive(Clone, Default)]
struct Classes {
    player: Option<Obj>,
    turn: Option<Obj>,
    leave: Option<Obj>,
    walk: Option<Obj>,
    held: Option<Obj>,
    census: Option<Obj>,
    probe: Option<Obj>,
    pass: Option<Obj>,
    tick: Option<Obj>,
    grid: Option<Obj>,
    own: Option<Obj>,
    demo: Option<Obj>,
}

/// What the tick's counters gained.
#[derive(Clone, Copy, Default)]
struct Sums {
    taken: i64,
    refused: i64,
    headed: i64,
    rested: i64,
    head_fast: i64,
    mechanics_skips: i64,
    let_go: i64,
    left: i64,
    left_refused: i64,
    quiet_lean: i64,
    walked: i64,
    asks: i64,
    ctl_spent: i64,
    ran: i64,
    posts: [i64; 3],
}

/// One tick's loop, as its hooks read it.
#[derive(Clone)]
struct Tick {
    game: Obj,
    ids: AnyArray,
    players: AnyDictionary,
    batch: Obj,
    motor: Obj,
    guns: Obj,
    turns: Option<Obj>,
    tick: i64,
    delta: f64,
    knife: bool,
    surf_after: bool,
    fine: bool,
    walk_lean: bool,
    census_on: bool,
    walk_available: bool,
}

#[derive(Default)]
struct State {
    classes: Option<Classes>,
    now: Option<Tick>,
    readers: PackedInt32Array,
    spans_set: bool,
    ret: i64,
    ret_runs: i64,
    late: Option<Gd<super::late::GSSimFcLate>>,
    probe: Option<Probe>,
    sums: Sums,
}

/// The last word of a run of turns' answer (`FcRosterTurn.SPENT`): a shorter one took none.
const RUN_WORDS: usize = 8;

fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

fn stat(class: &Option<Obj>, name: &StringName) -> Variant {
    class.as_ref().map(|c| c.get(name)).unwrap_or_default()
}

/// Whose turns the play statistics keep whole this tick: `FcDemoSource.WHOLE_*`.
fn whole_turns(stats: &mut Obj, classes: &Classes, k: &Keys) -> i64 {
    if demo_stats::stock(stats).is_some() {
        let said = if demo_stats::on(stats) {
            &k.whole_read
        } else {
            &k.whole_none
        };
        return stat_int(&classes.demo, said);
    }
    stats
        .call(&k.whole_turns, &[])
        .try_to()
        .unwrap_or_else(|_| stat_int(&classes.demo, &k.whole_all))
}

fn stat_int(class: &Option<Obj>, name: &StringName) -> i64 {
    stat(class, name).try_to().unwrap_or_default()
}

fn stat_call(class: &Option<Obj>, method: &StringName, args: &[Variant]) -> Variant {
    class
        .clone()
        .map(|mut c| c.call(method, args))
        .unwrap_or_default()
}

/// Adds `by` to a script's static counter or a property.
fn add(of: Option<Obj>, name: &StringName, by: i64) {
    if by != 0
        && let Some(mut of) = of
    {
        let now: i64 = read(&of, name);
        write(&mut of, name, now + by);
    }
}

fn call(of: &Obj, method: &StringName, args: &[Variant]) -> Variant {
    of.clone().call(method, args)
}

/// Calls `method` on the object in the game's property `part`.
#[cfg(all(feature = "present", feature = "players"))]
fn whole_turn(
    game: &Obj,
    k: &Keys,
) -> Option<Gd<crate::fatal_contact::whole_turn::GSSimFcWholeTurn>> {
    held(game, &k._whole_turn)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub(crate) struct GSSimFcPlayersCall {
    state: RefCell<State>,
    passes: Passes,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcPlayersCall {
    /// The batched loop's two passes as one gs-player-controller call: the rows filled before the controller,
    /// `live` before a row finishes, `post` after it.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick(
        &self,
        game: Obj,
        delta: f64,
        hull_world: Variant,
        shots: Variant,
        ids: Variant,
        knife_charge: bool,
        surfing: bool,
        rows: Variant,
        fine: bool,
    ) {
        crate::calls::hit("GSSimFcPlayersCall.tick");
        KEYS.with(|k| {
            if self
                .run_tick(
                    k,
                    game,
                    delta,
                    hull_world,
                    shots,
                    ids,
                    knife_charge,
                    surfing,
                    rows,
                    fine,
                )
                .is_none()
            {
                godot_error!("GSSimFcPlayersCall: the game lacks a part of its players' call");
            }
        });
    }

    /// Row `i`'s input for the roster fill: 1 when the row ticks, plus 2 while the rows after it may count as idle.
    #[func]
    fn input(&self, i: i64) -> i64 {
        KEYS.with(|k| {
            let Some(t) = self.now() else {
                return 0;
            };
            let rest = if read(&t.game, &k._pc_rest) { 2_i64 } else { 0 };
            let (Some(id), Some(pairs)) = (t.ids.get(i as usize), array(&t.game, &k._batch_pairs))
            else {
                return rest;
            };
            let Some(pair) = pairs.get(i as usize) else {
                return rest;
            };
            let (Ok(pair), Some(player)) = (
                pair.try_to::<AnyArray>(),
                as_object(&t.players.get(&id).unwrap_or_default()),
            ) else {
                return rest;
            };
            // Out of the state while the input runs: it can call hooks of the game, which may come back here.
            let probe = self.state.borrow_mut().probe.take();
            let Some(mut probe) =
                probe.or_else(|| Some(Probe::new(object(&t.game, "FcFrameProbe")?)))
            else {
                return rest;
            };
            let made = batched_input(&t.game, &id, &player, &pair, t.knife, &mut probe);
            self.state.borrow_mut().probe = Some(probe);
            let Some(made) = made else {
                return rest;
            };
            pairs
                .to_variant()
                .call("set", &[i.to_variant(), made.to_variant()]);
            rest | 1
        })
    }

    /// Whether row `i`'s player is still alive to finish; the first one asked runs the volume marks over every row.
    #[func]
    fn live(&self, i: i64) -> bool {
        KEYS.with(|k| {
            let Some(mut t) = self.now() else {
                return false;
            };
            self.close_lap(k, &t, "c_begin_add");
            if read(&t.game, &k._pc_mark_due) {
                self.mark(k, &mut t);
            }
            if t.fine {
                let runs = read(&t.motor, &k.runs);
                let mut state = self.state.borrow_mut();
                state.ret_runs = runs;
                state.ret = usec();
            }
            player(&t, i)
                .and_then(|p| held::<Object>(&p, &k.health))
                .is_some_and(|h| read(&h, &k.alive))
        })
    }

    /// The rest of row `i`'s tick after its controller (`told`: the motor batch's answer).
    #[func]
    fn post(&self, i: i64, row: i64, told: bool) {
        KEYS.with(|k| {
            let Some(t) = self.now() else {
                return;
            };
            if t.fine && self.state.borrow().ret != 0 {
                let ran = read::<i64>(&t.motor, &k.runs) != self.state.borrow().ret_runs;
                self.close_lap(
                    k,
                    &t,
                    if ran {
                        "c_fin_end_run"
                    } else {
                        "c_fin_end_apply"
                    },
                );
            }
            let spans_set = self.state.borrow().spans_set;
            let armed = read::<bool>(&t.guns, &k.armed);
            if t.walk_lean && (row >= 0 || (spans_set && armed)) && !t.surf_after && !t.census_on {
                if row >= 0
                    && !told
                    && spans_set
                    && armed
                    && passes::held_ready(&self.classes().held)
                {
                    self.post_held(k, &t, i, row);
                    return;
                }
                if read(&t.game, &k._head_due) {
                    self.run_roster_spans(k, &t);
                }
                if t.turns.is_some() && self.turn_taken(k, &t, i, row, told) {
                    return;
                }
            }
            self.finish_row(k, &t, i, row, told);
        })
    }

    /// The row the run of quiet turns from `from` on ends before.
    #[func]
    fn span(&self, from: i64, limit: i64) -> i64 {
        KEYS.with(|k| self.now().map_or(from, |t| self.reach(k, &t, from, limit)))
    }

    /// What the turns [method span] took leave behind.
    #[func]
    fn span_post(&self, from: i64, to: i64) {
        KEYS.with(|k| {
            if let Some(t) = self.now() {
                self.leave(k, &t, from, to);
            }
        })
    }

    /// gs-sim ends the controllers and takes the turns of the moving and fighting players from row `from` on, until a
    /// row is the script's. Empty took none.
    #[func]
    fn active(&self, ticks: Variant, events: Variant, from: i64) -> PackedInt64Array {
        KEYS.with(|k| {
            let none = PackedInt64Array::new();
            let Some(t) = self.now() else {
                return none;
            };
            // The first row to finish runs the roster's passes, which the turns read.
            if read(&t.game, &k._pc_mark_due) || read(&t.game, &k._head_due) {
                return none;
            }
            let since = usec();
            let (spans_set, readers) = {
                let state = self.state.borrow();
                (state.spans_set, state.readers.clone())
            };
            let Some(mut run) = t
                .turns
                .clone()
                .and_then(|r| r.try_cast::<crate::roster_turn::GSSimRosterTurn>().ok())
            else {
                return none;
            };
            let marks = passes::turn_marks(&t.batch, spans_set, &readers, t.ids.len());
            let (Ok(ticks), Ok(events), Ok(pairs)) = (
                ticks.try_to(),
                events.try_to(),
                t.game.get(&k._batch_pairs).try_to(),
            ) else {
                return none;
            };
            let said = run.bind_mut().run(
                ticks,
                t.batch.clone(),
                t.motor.clone(),
                events,
                from,
                marks,
                t.players.clone(),
                t.ids.clone(),
                pairs,
            );
            if said.len() <= RUN_WORDS || said.get(2) == Some(0) {
                return none;
            }
            let classes = self.classes();
            let at = |name: &StringName| {
                said.get(stat_int(&classes.turn, name) as usize)
                    .unwrap_or_default()
            };
            let turns = at(&k.turns);
            let skips = if mechanics(k, &t.game) { turns } else { 0 };
            if t.fine {
                // The run covers what the rows' own laps would: the motor's finish, the controller's end and the turn.
                self.state.borrow_mut().ret = 0;
                lap(&classes, "c_run", since);
            }
            let mut state = self.state.borrow_mut();
            state.sums.ctl_spent += usec() - since + at(&k.spent);
            state.sums.taken += turns;
            state.sums.ran += turns;
            state.sums.head_fast += turns;
            state.sums.mechanics_skips += skips;
            state.sums.let_go += at(&k.let_go);
            said
        })
    }
}

fn array(of: &Obj, name: &StringName) -> Option<AnyArray> {
    of.get(name).try_to().ok()
}

fn player(t: &Tick, i: i64) -> Option<Obj> {
    let id = t.ids.get(usize::try_from(i).ok()?)?;
    t.players.get(&id)?.try_to().ok()
}

/// Whether this tick's hull world is filed, so gs-sim's calls re-file every player themselves.
fn filed(k: &Keys, game: &Obj) -> bool {
    held::<Object>(game, &k._hull_grid).is_some_and(|grid| read(&grid, &k.live))
}

fn mechanics(k: &Keys, game: &Obj) -> bool {
    held::<Object>(game, &k.map).is_some_and(|m| !m.get(&k.mechanics).is_nil())
}

fn lap(classes: &Classes, section: &str, since: i64) {
    if let Some(probe) = &classes.probe {
        Probe::new(probe.clone()).lap(section, since);
    }
}

fn spent(classes: &Classes, section: &str, usec: i64) {
    if let Some(probe) = &classes.probe {
        Probe::new(probe.clone()).add_spent(&StringName::from(section), usec);
    }
}

fn row_of(k: &Keys, batch: &Obj) -> PackedInt32Array {
    read(batch, &k.rows)
}

impl GSSimFcPlayersCall {
    fn now(&self) -> Option<Tick> {
        self.state.borrow().now.clone()
    }

    fn classes(&self) -> Classes {
        self.state.borrow().classes.clone().unwrap_or_default()
    }

    fn resolve(&self, k: &Keys, game: &Obj) {
        if self.state.borrow().classes.is_some() {
            return;
        }
        let script = as_object(&game.get_script().to_variant());
        let of = |name: &StringName| script.as_ref().and_then(|s| as_object(&s.get(name)));
        let classes = Classes {
            player: of(&k.player),
            turn: of(&k.turn_class),
            leave: of(&k.leave_class),
            walk: of(&k.walk_class),
            held: of(&k.held_class),
            census: of(&k.census),
            probe: of(&k.probe),
            pass: of(&k.pass_class),
            tick: of(&k.tick_class),
            grid: of(&k.grid_class),
            own: of(&k.own_class),
            demo: of(&k.demo_class),
        };
        self.state.borrow_mut().classes = Some(classes);
    }

    #[allow(clippy::too_many_arguments)]
    fn run_tick(
        &self,
        k: &Keys,
        mut game: Obj,
        delta: f64,
        hull_world: Variant,
        shots: Variant,
        ids: Variant,
        knife: bool,
        surfing: bool,
        rows: Variant,
        fine: bool,
    ) -> Option<()> {
        self.resolve(k, &game);
        let classes = self.classes();
        let me = self.to_gd();
        let hook = |name: &str| Callable::from_object_method(&me, name);
        let list: AnyArray = ids.try_to().ok()?;
        let n = list.len() as i64;
        let mut batch: Obj = held(&game, &k._ctl_batch)?;
        let motor: Obj = held(&game, &k._motor_batch)?;
        let rust: Obj = held(&game, &k._rust_tick)?;
        let guns: Obj = held(&rust, &k.guns)?;
        #[cfg(all(
            feature = "killview",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        crate::player_controller::batch_loop::resize(&mut batch, n as usize);
        #[cfg(not(all(
            feature = "killview",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        )))]
        batch.call(&k.resize, &[n.to_variant()]);
        let mut fill = passes::fill(held(&game, &k._roster_fill), || {
            let script = as_object(&game.get_script().to_variant());
            script.map(|s| s.get(&k.input_keys)).unwrap_or_default()
        })?;
        #[cfg(feature = "volumes")]
        fill.clone()
            .try_cast::<crate::roster_fill::GSSimRosterFill>()
            .ok()?
            .bind_mut()
            .roster(
                game.get(&k._players).try_to().ok()?,
                ids.try_to().ok()?,
                game.get(&k._ctl_controllers).try_to().ok()?,
            );
        #[cfg(not(feature = "volumes"))]
        fill.call(
            &k.roster,
            &[
                game.get(&k._players),
                ids.clone(),
                game.get(&k._ctl_controllers),
            ],
        );
        write(&mut game, &k._pc_ids, ids.clone());
        write(&mut game, &k._pc_shots, shots);
        write(&mut game, &k._pc_hull_world, hull_world.clone());
        write(&mut game, &k._pc_delta, delta);
        write(&mut game, &k._pc_surfing, surfing);
        write(&mut game, &k._pc_fine, fine);
        write(&mut game, &k._pc_input_fn, hook("input"));
        if game.get(&k._post_native).is_nil() {
            game.set(&k._post_native, &super::posture::batch_post());
        }
        let posts_row = read::<bool>(&game, &k._motor_post_row);
        let post_from = if posts_row {
            motor.to_variant()
        } else {
            Variant::nil()
        };
        write(&mut game, &k._pc_post_from, post_from);
        let stats = held::<Object>(&game, &k.demo_stats);
        write(&mut game, &k._demo_gated, stats.is_some());
        if let Some(mut stats) = stats {
            // The stock statistics only follow the map, while they record.
            if demo_stats::stock(&stats).is_none() {
                stats.call(&k.begin_tick, &[]);
            } else if demo_stats::on(&stats) {
                demo_stats::follow_map(&mut stats);
            }
        }
        write(&mut game, &k._pc_mark_due, true);
        let tick: i64 = read(&game, &k._tick);
        let now = Tick {
            players: game.get(&k._players).try_to().ok()?,
            game: game.clone(),
            ids: list,
            batch: batch.clone(),
            motor: motor.clone(),
            guns: guns.clone(),
            turns: None,
            tick,
            delta,
            knife,
            surf_after: read(&game, &k._surf_after),
            fine,
            walk_lean: stat(&classes.player, &k.walk_lean).booleanize(),
            census_on: stat(&classes.census, &k.on).booleanize(),
            walk_available: passes::walk_available(&classes.walk),
        };
        self.state.borrow_mut().sums = Sums::default();

        let spans = self.spans_ready(k, &now, &classes);
        if spans || self.state.borrow().spans_set {
            self.state.borrow_mut().spans_set = spans;
            let (span, span_post) = if spans {
                (hook("span"), hook("span_post"))
            } else {
                (Callable::invalid(), Callable::invalid())
            };
            write(&mut batch, &k.span, span);
            write(&mut batch, &k.span_post, span_post);
            if now.walk_available {
                write(
                    &mut batch,
                    &k.span_rests,
                    spans && read::<bool>(&guns, &k.turns_on),
                );
            }
        }
        let turns = if read::<bool>(&guns, &k.armed)
            && self.demo_leaves(k, &now, &classes)
            && filed(k, &game)
        {
            held::<Object>(&game, &k._roster_turn).and_then(|mut turn| {
                let anchors = game.get(&k._protect_anchor);
                super::turn_start::begin(
                    &mut turn,
                    tick,
                    delta,
                    &game.get(&k.map),
                    hull_world,
                    anchors,
                )
            })
        } else {
            None
        };
        let now = Tick { turns, ..now };
        self.state.borrow_mut().now = Some(now.clone());
        self.offer_turns(k, &now, &classes, &hook("active"));
        add(classes.pass.clone(), &k.fill_calls, 1);
        // Every row's input, then the roster's body gates and ladder wishes in one call, then the controller batch.
        self.fill(k, &now, &fill);
        let args = [
            motor.to_variant(),
            tick.to_variant(),
            rows,
            hook("live").to_variant(),
            hook("post").to_variant(),
        ];
        #[cfg(all(
            feature = "killview",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        if let Ok(driver) = batch
            .get("_loop")
            .try_to::<Gd<crate::player_controller::batch_loop::GSSimControllerBatch>>()
        {
            driver.bind().filled(
                batch.clone(),
                motor.clone(),
                tick,
                args[2].to(),
                args[3].to(),
                args[4].to(),
            );
        }
        #[cfg(not(all(
            feature = "killview",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        )))]
        batch.call(&k.tick_filled, &args);
        // The roster's activity in one call: the fill marked every row that reached the note with 0.
        if let (Some(mut lane), Ok(rows)) = (
            held::<Object>(&game, &k._activity),
            game.get(&k._batch_rows).try_to(),
        ) {
            super::activity::note(&game, &mut lane, &ids, rows, tick, activity_stride(&game));
        }
        if read(&game, &k._pc_mark_due) {
            // No row reached its finish: the marks still run, as between the two passes.
            let mut now = now.clone();
            self.mark(k, &mut now);
        }
        add(
            classes.grid.clone(),
            &k.batch_faults,
            read(&batch, &k.faults),
        );
        write(&mut batch, &k.faults, 0_i64);
        write(&mut game, &k._pc_hull_world, Variant::nil());
        write(&mut game, &k._pc_post_from, Variant::nil());
        add(classes.tick.clone(), &k.player_calls, 1);
        self.close(k, &now, &classes);
        Some(())
    }

    /// The tick's counters, each written once.
    fn close(&self, k: &Keys, t: &Tick, classes: &Classes) {
        let sums = {
            let mut state = self.state.borrow_mut();
            state.now = None;
            state.probe = None;
            std::mem::take(&mut state.sums)
        };
        add(classes.turn.clone(), &k.taken, sums.taken);
        add(classes.turn.clone(), &k.ran, sums.ran);
        add(classes.turn.clone(), &k.refused, sums.refused);
        add(classes.turn.clone(), &k.headed, sums.headed);
        add(classes.turn.clone(), &k.rested, sums.rested);
        add(classes.player.clone(), &k.head_fast, sums.head_fast);
        add(
            classes.player.clone(),
            &k.mechanics_skips,
            sums.mechanics_skips,
        );
        add(classes.leave.clone(), &k.taken, sums.left);
        add(classes.leave.clone(), &k.refused, sums.left_refused);
        add(classes.walk.clone(), &k.quiet_lean, sums.quiet_lean);
        add(classes.walk.clone(), &k.taken, sums.walked);
        add(classes.held.clone(), &k.asks, sums.asks);
        add(
            Some(t.game.clone()),
            &k.post_outcome_fast_count,
            sums.let_go,
        );
        if sums.ctl_spent != 0 {
            spent(classes, "p_controller", sums.ctl_spent);
        }
        if sums.posts != [0; 3] {
            GSSimFcClientBits {}.count_posts(t.game.clone(), PackedInt64Array::from(&sums.posts));
        }
    }

    /// The batch's rows gathered and applied, by `GSSimFcLate` over the players' own objects.
    fn fill(&self, _k: &Keys, t: &Tick, fill: &Obj) {
        let kept = self.state.borrow().late.clone();
        let late = kept.unwrap_or_else(|| {
            let made = super::late::GSSimFcLate::new_gd();
            self.state.borrow_mut().late = Some(made.clone());
            made
        });
        late.bind().pc_fill(t.game.clone(), fill.clone());
    }

    fn mark(&self, k: &Keys, t: &mut Tick) {
        write(&mut t.game, &k._pc_mark_due, false);
        if let Some(mut pre) = held::<Object>(&t.game, &k._volume_pre) {
            passes::mark(&mut pre, t.tick, &t.ids, &t.players, row_of(k, &t.batch));
        }
    }

    /// The fine probe's lap from the last hook's return to here.
    fn close_lap(&self, k: &Keys, t: &Tick, section: &str) {
        let since = self.state.borrow().ret;
        if t.fine && since != 0 {
            self.state.borrow_mut().ret = 0;
            spent(&self.classes(), section, usec() - since);
        }
    }

    /// Whether quiet neighbours are taken together: the hull world files the cells alone and nothing watches the rows
    /// one by one.
    fn spans_ready(&self, k: &Keys, t: &Tick, classes: &Classes) -> bool {
        t.walk_lean
            && stat(&classes.player, &k.lean_tick).booleanize()
            && !t.surf_after
            && !t.census_on
            && filed(k, &t.game)
            && held::<Object>(&t.game, &k._native_tick).is_some_and(|n| !n.get(&k.native).is_nil())
            && read::<bool>(&t.guns, &k.turns_on)
            && passes::walk_ready(&classes.walk, &classes.player)
    }

    /// Whether the play statistics leave this tick's turns to gs-sim: they are off, or read only the players of
    /// `readers`, whose turns stay whole.
    fn demo_leaves(&self, k: &Keys, t: &Tick, classes: &Classes) -> bool {
        self.state.borrow_mut().readers = PackedInt32Array::new();
        let Some(mut stats) = held::<Object>(&t.game, &k.demo_stats) else {
            return true;
        };
        let all = stat_int(&classes.demo, &k.whole_all);
        let whole = whole_turns(&mut stats, classes, k);
        if whole == stat_int(&classes.demo, &k.whole_read) {
            #[cfg(all(feature = "present", feature = "players"))]
            if let Some(turn) = whole_turn(&t.game, k) {
                self.state.borrow_mut().readers = turn.bind().demo_readers(t.game.clone());
            }
        }
        whole != all
    }

    /// Gives this tick's turn roster to the guns, and to gs-player-controller's batch when a run of turns can end whole
    /// in gs-sim.
    fn offer_turns(&self, k: &Keys, t: &Tick, classes: &Classes, active: &Callable) {
        #[cfg(all(feature = "players", feature = "present"))]
        if let Some(orders) =
            held::<crate::fatal_contact::gun_orders::GSSimFcGunOrders>(&t.guns, &k.orders)
        {
            orders.bind().set_roster(t.turns.clone());
        }
        if t.turns.is_some() {
            let held = self.state.borrow().readers.to_variant();
            let (ids, players) = (t.ids.to_variant(), t.players.to_variant());
            let readers = super::gun_turn::with_throwers(&t.guns, held, ids, players);
            self.state.borrow_mut().readers = readers.unwrap_or_default();
        }
        if !passes::runs_ready(&classes.turn) {
            return;
        }
        if let Some(turns) = &t.turns
            && let Some(first) = player(t, 0)
            && let Some(mut turn) = held::<Object>(&t.game, &k._roster_turn)
        {
            let pre = held(&t.game, &k._volume_pre);
            passes::turn_places(&mut turn, turns, &t.game.get(&k.map), pre, &t.motor, &first);
        }
        let lean = t.turns.is_some() && t.walk_lean && !t.surf_after && !t.census_on;
        let mut batch = t.batch.clone();
        write(
            &mut batch,
            &k.active,
            if lean {
                active.clone()
            } else {
                Callable::invalid()
            },
        );
    }

    /// [method post] of a player whose motor ran in script: when the players after him wait for theirs, the roster's
    /// passes come after his turn, for the rest of the roster.
    fn post_held(&self, k: &Keys, t: &Tick, i: i64, row: i64) {
        let classes = self.classes();
        let mut game = t.game.clone();
        let rows = row_of(k, &t.batch);
        let mut due: bool = read(&game, &k._head_due);
        let waits = passes::waits(&rows, i, &t.motor);
        if due && !waits {
            self.run_roster_spans(k, t);
            due = false;
        }
        // His own turn asks for itself while the passes wait.
        write(&mut game, &k._head_due, false);
        if due || t.turns.is_none() || !self.turn_taken(k, t, i, row, false) {
            self.finish_row(k, t, i, row, false);
        }
        if !due
            && (rows.len() as i64 - i <= stat_int(&classes.held, &k.least)
                || !passes::waits(&row_of(k, &t.batch), i, &t.motor))
        {
            return;
        }
        self.passes.over(i + 1, t.tick);
        // Still due when the next player's motor is script's too.
        write(&mut game, &k._head_due, due);
        let Some(next) = passes::next_row(&rows, i) else {
            return;
        };
        let answered = held::<crate::player_controller::batch_rows::GSSimMotorRows>(
            &t.motor,
            &"_native_rows".into(),
        )
        .is_some_and(|rows| rows.bind().answered(t.motor.clone(), next));
        if !answered {
            return;
        }
        let on: bool = read(&game, &k._native_tick_on);
        write(&mut game, &k._head_due, on);
        if on {
            self.state.borrow_mut().sums.asks += 1;
            self.run_roster_spans(k, t);
        }
    }

    /// The roster's passes for the players whose turns are to come, and the runs their turns may be taken in.
    fn run_roster_spans(&self, k: &Keys, t: &Tick) {
        let mut game = t.game.clone();
        let mut rows: PackedInt32Array = read(&game, &k._batch_rows);
        let kept = self.passes.hide(&mut rows, t.tick);
        if !kept.is_empty() {
            write(&mut game, &k._batch_rows, rows);
        }
        self.run_roster_passes(k, t);
        if !kept.is_empty() {
            let mut rows: PackedInt32Array = read(&game, &k._batch_rows);
            for (row, kept) in rows.as_mut_slice().iter_mut().zip(kept) {
                *row = kept;
            }
            write(&mut game, &k._batch_rows, rows);
        }
        if self.state.borrow().spans_set
            && read::<bool>(&t.guns, &k.armed)
            && self.passes.answered(t.tick)
        {
            let spans = self.passes.spans(t.tick);
            t.batch.clone().set(&k.span_rows, &spans);
        }
    }

    /// The roster-wide native passes of this tick, once each: the post-head pass and the weapon lanes.
    fn run_roster_passes(&self, k: &Keys, t: &Tick) {
        let mut game = t.game.clone();
        if t.walk_available {
            // The first player may rest: the passes read what the motor answered for the others.
            let stages: PackedByteArray = read(&t.motor, &"_stage".into());
            if read::<bool>(&t.motor, &"_use_states".into())
                && read::<i64>(&t.motor, &"_out_to".into()) == 0
                && read::<i64>(&t.motor, &"_count".into()) > 0
                && stages.get(0) == Some(2)
                && let Some(rows) = held::<crate::player_controller::batch_rows::GSSimMotorRows>(
                    &t.motor,
                    &"_native_rows".into(),
                )
            {
                rows.bind().run(t.motor.clone(), 0);
            }
        }
        let due: bool = read(&game, &k._head_due);
        if !due {
            return;
        }
        let native_tick = held::<Object>(&game, &k._native_tick);
        let field = |name: &StringName| native_tick.as_ref().and_then(|n| held::<Object>(n, name));
        let classes = self.classes();
        let ids = read_array(&game, &k._head_ids);
        let roster = |game: &Obj| Roster {
            tick: t.tick,
            ids: &ids,
            players: &t.players,
            rows: read(game, &k._batch_rows),
            pairs: game.get(&k._batch_pairs),
            motor_rows: row_of(k, &t.batch),
        };
        if read::<bool>(&t.guns, &k.armed)
            && self.state.borrow().spans_set
            && passes::walk_ready(&classes.walk, &classes.player)
        {
            let (rows, pre) = (held(&game, &k._walk_rows), held(&game, &k._volume_pre));
            let state = field(&k.state);
            self.passes
                .walk(&classes.walk, rows, state, pre, &roster(&game));
        }
        if let Some(mut stats) = held::<Object>(&game, &k.demo_stats) {
            let all = stat_int(&classes.demo, &k.whole_all);
            let whole = if read(&game, &k._demo_gated) {
                whole_turns(&mut stats, &classes, k)
            } else {
                all
            };
            if whole != stat_int(&classes.demo, &k.whole_none) {
                #[cfg(all(feature = "present", feature = "players"))]
                if let Some(turn) = whole_turn(&game, k) {
                    turn.bind().keep_whole(game.clone(), whole == all);
                }
            }
        }
        // After the first finish the motor batch's native run has answered every row: the post-head pass for all.
        write(&mut game, &k._head_due, false);
        let since = if t.fine { usec() } else { 0 };
        passes::heads(held(&game, &k._reads), field(&k.native), &roster(&game));
        if t.fine {
            lap(&classes, "pb_head_pass", since);
        }
    }

    /// Whether gs-sim finished row `i`'s player (`GSSimRosterTurn`); false left it untouched.
    fn turn_taken(&self, k: &Keys, t: &Tick, i: i64, row: i64, told: bool) -> bool {
        let (Some(id), Some(player), Some(turns)) =
            (t.ids.get(i as usize), player(t, i), t.turns.clone())
        else {
            return false;
        };
        if read::<i64>(&player, &k._quiet_tick) == t.tick {
            // Answered as a quiet turn: the head pass left it out, and his turn is a run of one.
            if !told || row < 0 || !self.state.borrow().spans_set || self.reach(k, t, i, i + 1) <= i
            {
                return false;
            }
            self.leave(k, t, i, i + 1);
            return true;
        }
        let rests = row < 0;
        if !read::<bool>(&player, &k.rust_turn)
            || (!rests && read::<i64>(&player, &k._head_tick) != t.tick)
            || self.state.borrow().readers.contains(i as i32)
        {
            return false;
        }
        let since = usec();
        let pair = array(&t.game, &k._batch_pairs)
            .and_then(|p| p.get(i as usize))
            .unwrap_or_default();
        let (Ok(turns), Ok(pair)) = (
            turns.try_cast::<crate::roster_turn::GSSimRosterTurn>(),
            pair.try_to::<AnyArray>(),
        ) else {
            return false;
        };
        let id = super::int(&id);
        let said = if rests {
            crate::roster_turn::GSSimRosterTurn::take_rest(turns, id, player.clone(), pair)
        } else {
            crate::roster_turn::GSSimRosterTurn::take_headed(turns, id, player.clone(), pair, told)
        };
        let classes = self.classes();
        let has = |name: &StringName| said & stat_int(&classes.turn, name) != 0;
        let headed = has(&k.headed_key);
        if headed {
            self.state.borrow_mut().sums.headed += 1;
        }
        if !has(&k.taken_key) {
            self.state.borrow_mut().sums.refused += 1;
            if headed {
                #[cfg(all(feature = "present", feature = "players"))]
                if let (Some(turn), Ok(own)) = (
                    whole_turn(&t.game, k),
                    stat(&classes.own, &k.own_native).try_to(),
                ) {
                    let counts = turn.bind().finish_headed(
                        t.game.clone(),
                        own,
                        i,
                        row,
                        told,
                        has(&k.carried),
                    );
                    self.posted(counts.to_variant());
                }
            }
            return headed;
        }
        let ctl = since - read::<i64>(&player, &k.ctl_usec);
        let carried = has(&k.carried) && !rests;
        if carried {
            crate::player_controller::batch_rows::moved_after(&mut t.motor.clone(), row);
        }
        let skips = !headed && mechanics(k, &t.game);
        let unprotected = has(&k.unprotected);
        let mut state = self.state.borrow_mut();
        state.sums.taken += 1;
        state.sums.rested += i64::from(rests);
        state.sums.ctl_spent += ctl;
        state.sums.head_fast += i64::from(!headed);
        state.sums.mechanics_skips += i64::from(skips);
        state.sums.let_go += i64::from(unprotected);
        true
    }

    fn reach(&self, k: &Keys, t: &Tick, from: i64, limit: i64) -> i64 {
        let answered = self.passes.answered(t.tick);
        let native =
            held::<Object>(&t.game, &k._native_tick).and_then(|n| held::<Object>(&n, &k.native));
        let (true, Some(native)) = (answered, native) else {
            return from;
        };
        #[cfg(all(feature = "players", feature = "events", feature = "weapon"))]
        let end = native
            .try_cast::<crate::server_tick::GSSimServerTick>()
            .ok()
            .map_or(from, |mut native| native.bind_mut().walk_rows(from, limit));
        #[cfg(not(all(feature = "players", feature = "events", feature = "weapon")))]
        let end = call(
            &native,
            &k.walk_rows,
            &[from.to_variant(), limit.to_variant()],
        )
        .try_to()
        .unwrap_or(from);
        self.state.borrow_mut().sums.walked += end - from;
        end
    }

    /// What the turns [method reach] took leave behind: gs-sim writes the players' own objects and filed their hulls.
    /// It stops at a row it does not know (hooks of its own), whose whole turn is walked here.
    fn leave(&self, k: &Keys, t: &Tick, from: i64, to: i64) {
        let game = &t.game;
        let classes = self.classes();
        let Some(leave) = passes::leave(held(game, &k._roster_leave), t.delta) else {
            return;
        };
        let Ok(mut leave) = leave.try_cast::<crate::roster_leave::GSSimRosterLeave>() else {
            return;
        };
        let Ok(words) = self.passes.left(from, to).try_to::<PackedInt32Array>() else {
            return;
        };
        let Ok(pairs) = game.get(&k._batch_pairs).try_to::<AnyArray>() else {
            return;
        };
        let out = self.passes.out();
        let gates = stat_int(&classes.leave, &k.hulls)
            + if mechanics(k, game) {
                stat_int(&classes.leave, &k.mechanics_key)
            } else {
                0
            };
        let mut at = 0_i64;
        loop {
            at = leave.bind_mut().take(
                t.players.clone(),
                t.ids.clone(),
                pairs.clone(),
                words.clone(),
                from,
                at,
                t.tick,
                out.clone(),
                gates,
                game.get(&k._protect_anchor),
            );
            let orders = leave.bind_mut().orders();
            #[cfg(all(feature = "players", feature = "present"))]
            if let Some(waiting) =
                held::<crate::fatal_contact::gun_orders::GSSimFcGunOrders>(&t.guns, &k.orders)
            {
                waiting.bind().take(orders);
            }
            if at < 0 {
                break;
            }
            let i = from + at;
            let row = row_of(k, &t.batch).get(i as usize).map_or(-1, i64::from);
            self.finish_row(k, t, i, row, true);
            self.state.borrow_mut().sums.left_refused += 1;
            at += 1;
        }
        let told = leave.bind().tallies();
        let of = |name: &StringName| {
            told.get(stat_int(&classes.leave, name) as usize)
                .unwrap_or_default()
        };
        let quiet = of(&k.quiets);
        let skips = if mechanics(k, game) { quiet } else { 0 };
        let mut state = self.state.borrow_mut();
        state.sums.quiet_lean += quiet - of(&k.firsts);
        state.sums.head_fast += quiet;
        state.sums.mechanics_skips += skips;
        state.sums.left += quiet;
        state.sums.let_go += of(&k.unprotected);
        state.sums.ctl_spent += of(&k.spent);
    }

    fn posted(&self, counts: Variant) {
        let Ok(counts) = counts.try_to::<PackedInt64Array>() else {
            return;
        };
        let mut state = self.state.borrow_mut();
        for (sum, n) in state.sums.posts.iter_mut().zip(counts.as_slice()) {
            *sum += n;
        }
    }

    /// The second half of one player's batched tick, in `GSSimFcWholeTurn`.
    fn finish_row(&self, k: &Keys, t: &Tick, at: i64, row: i64, told: bool) {
        let since = usec();
        if read(&t.game, &k._head_due) {
            self.run_roster_passes(k, t);
        }
        let classes = self.classes();
        let census = stat(&classes.census, &k.on).booleanize();
        #[cfg(all(feature = "present", feature = "players"))]
        if let (Some(turn), Ok(own)) = (
            whole_turn(&t.game, k),
            stat(&classes.own, &k.own_native).try_to(),
        ) {
            let active = if census { classes.census.clone() } else { None };
            let counts = turn.bind().finish(
                t.game.clone(),
                own,
                at,
                row,
                told,
                since,
                active,
                stat(&classes.player, &k.post_outcome_fast).booleanize(),
            );
            self.posted(counts.to_variant());
        }
    }
}
