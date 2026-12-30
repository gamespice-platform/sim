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
use super::{as_object, object};
use crate::names::{held, names, read, write};

type Obj = Gd<Object>;

names!(Keys {
    // The game's.
    _tick, _players, _ctl_batch, _ctl_controllers, _motor_batch, _motor_post_row, _rust_tick, _native_tick, _native_tick_on, _batch_rows, _batch_pairs, _head_due, _head_ids, _surf_after, _volume_pre, _walk_rows, _walk_held, _roster_fill, _roster_turn, _roster_leave, _head_pass, _reads, _whole_turn, _activity, _hull_grid, _protect_anchor, _post_native, _demo_gated, demo_stats, map, post_outcome_fast_count, input_keys = "INPUT_KEYS", _pc_ids, _pc_shots, _pc_hull_world, _pc_delta, _pc_surfing, _pc_fine, _pc_mark_due, _pc_post_from, _pc_input_fn, _pc_rest, // A player's.
    health, alive, _quiet_tick, rust_turn, _head_tick, ctl_usec, // The other parts'.
    guns, orders, armed, turns_on, native, state, rows, resize, tick_filled, span, span_post, span_rests, span_rows, active, faults, batch_faults, runs, run_ahead, answered, mechanics, ready, run, reach, left, spans, out, mark, roster, begin_tick, whole_turns, demo_readers, keep_whole, finish, finish_headed, set_roster, runs_ready, take_rest, take_headed, moved_after, walk_rows, take, tallies, hide, show, waits, next_row, over, least, asks, files_alone, walk_lean, lean_tick, head_fast, mechanics_skips, post_outcome_fast, on, add_spent, lap, available, taken, refused, headed, rested, quiet_lean, fill_calls, player_calls, pc_fill, // Script constants.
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
    late: Option<Obj>,
    probe: Option<Probe>,
    sums: Sums,
}

fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

fn stat(class: &Option<Obj>, name: &StringName) -> Variant {
    class.as_ref().map(|c| c.get(name)).unwrap_or_default()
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
fn part(game: &Obj, part: &StringName, method: &StringName, args: &[Variant]) -> Variant {
    held::<Object>(game, part)
        .map(|mut p| p.call(method, args))
        .unwrap_or_default()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
struct GSSimFcPlayersCall {
    state: RefCell<State>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcPlayersCall {
    /// The batched loop's two passes as one gs-player-controller call: the rows filled before the controller,
    /// `live` before a row finishes, `post` after it.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn tick(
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
                if row >= 0 && !told && spans_set && armed && self.held_ready(k) {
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
            let args = [
                ticks,
                t.batch.to_variant(),
                t.motor.to_variant(),
                events,
                from.to_variant(),
                spans_set.to_variant(),
                readers.to_variant(),
                t.players.to_variant(),
                t.ids.to_variant(),
                t.game.get(&k._batch_pairs),
            ];
            let said: PackedInt64Array = part(&t.game, &k._roster_turn, &k.run, &args)
                .try_to()
                .unwrap_or_default();
            if said.is_empty() {
                return said;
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
                lap(k, &classes, "c_run", since);
            }
            let mut state = self.state.borrow_mut();
            state.sums.ctl_spent += usec() - since + at(&k.spent);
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

fn mechanics(k: &Keys, game: &Obj) -> bool {
    held::<Object>(game, &k.map).is_some_and(|m| !m.get(&k.mechanics).is_nil())
}

fn lap(k: &Keys, classes: &Classes, section: &str, since: i64) {
    stat_call(
        &classes.probe,
        &k.lap,
        &[StringName::from(section).to_variant(), since.to_variant()],
    );
}

fn spent(k: &Keys, classes: &Classes, section: &str, usec: i64) {
    stat_call(
        &classes.probe,
        &k.add_spent,
        &[StringName::from(section).to_variant(), usec.to_variant()],
    );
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
        batch.call(&k.resize, &[n.to_variant()]);
        let keys = as_object(&game.get_script().to_variant()).map(|s| s.get(&k.input_keys));
        let filler = part(
            &game,
            &k._roster_fill,
            &k.ready,
            &[keys.unwrap_or_default()],
        );
        let mut fill: Obj = as_object(&filler)?;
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
            // The stock statistics have nothing to do unless they record; a game's own have no `recorder`.
            let on = match object(&stats, "recorder") {
                Some(mut recorder) => recorder.call("is_on", &[]).booleanize(),
                None => !stats.has_method("is_on"),
            };
            if on {
                stats.call(&k.begin_tick, &[]);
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
            walk_available: stat_call(&classes.walk, &k.available, &[]).booleanize(),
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
            && part(&game, &k._hull_grid, &k.files_alone, &[]).booleanize()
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
            spent(k, classes, "p_controller", sums.ctl_spent);
        }
        if sums.posts != [0; 3] {
            GSSimFcClientBits {}.count_posts(t.game.clone(), PackedInt64Array::from(&sums.posts));
        }
    }

    /// The batch's rows gathered and applied, by `GSSimFcLate` over the players' own objects.
    fn fill(&self, k: &Keys, t: &Tick, fill: &Obj) {
        let kept = self.state.borrow().late.clone();
        let late = kept.or_else(|| {
            let made = as_object(&godot::classes::ClassDb::singleton().instantiate("GSSimFcLate"));
            self.state.borrow_mut().late = made.clone();
            made
        });
        if let Some(mut late) = late {
            late.call(&k.pc_fill, &[t.game.to_variant(), fill.to_variant()]);
        }
    }

    fn mark(&self, k: &Keys, t: &mut Tick) {
        write(&mut t.game, &k._pc_mark_due, false);
        let args = [
            t.tick.to_variant(),
            t.ids.to_variant(),
            t.players.to_variant(),
            row_of(k, &t.batch).to_variant(),
        ];
        part(&t.game, &k._volume_pre, &k.mark, &args);
    }

    /// The fine probe's lap from the last hook's return to here.
    fn close_lap(&self, k: &Keys, t: &Tick, section: &str) {
        let since = self.state.borrow().ret;
        if t.fine && since != 0 {
            self.state.borrow_mut().ret = 0;
            spent(k, &self.classes(), section, usec() - since);
        }
    }

    /// Whether quiet neighbours are taken together: the hull world files the cells alone and nothing watches the rows
    /// one by one.
    fn spans_ready(&self, k: &Keys, t: &Tick, classes: &Classes) -> bool {
        t.walk_lean
            && stat(&classes.player, &k.lean_tick).booleanize()
            && !t.surf_after
            && !t.census_on
            && part(&t.game, &k._hull_grid, &k.files_alone, &[]).booleanize()
            && held::<Object>(&t.game, &k._native_tick).is_some_and(|n| !n.get(&k.native).is_nil())
            && read::<bool>(&t.guns, &k.turns_on)
            && stat_call(&classes.walk, &k.ready, &[]).booleanize()
    }

    /// Whether the play statistics leave this tick's turns to gs-sim: they are off, or read only the players of
    /// `readers`, whose turns stay whole.
    fn demo_leaves(&self, k: &Keys, t: &Tick, classes: &Classes) -> bool {
        self.state.borrow_mut().readers = PackedInt32Array::new();
        let Some(mut stats) = held::<Object>(&t.game, &k.demo_stats) else {
            return true;
        };
        let all = stat_int(&classes.demo, &k.whole_all);
        let whole = stats
            .call(&k.whole_turns, &[])
            .try_to::<i64>()
            .unwrap_or(all);
        if whole == stat_int(&classes.demo, &k.whole_read) {
            let readers = part(
                &t.game,
                &k._whole_turn,
                &k.demo_readers,
                &[t.game.to_variant()],
            );
            self.state.borrow_mut().readers = readers.try_to().unwrap_or_default();
        }
        whole != all
    }

    /// Gives this tick's turn roster to the guns, and to gs-player-controller's batch when a run of turns can end whole
    /// in gs-sim.
    fn offer_turns(&self, k: &Keys, t: &Tick, classes: &Classes, active: &Callable) {
        let turns = t.turns.to_variant();
        if let Some(mut orders) = held::<Object>(&t.guns, &k.orders) {
            orders.call(&k.set_roster, std::slice::from_ref(&turns));
        }
        if t.turns.is_some() {
            let held = self.state.borrow().readers.to_variant();
            let (ids, players) = (t.ids.to_variant(), t.players.to_variant());
            let readers = super::gun_turn::with_throwers(&t.guns, held, ids, players);
            self.state.borrow_mut().readers = readers.unwrap_or_default();
        }
        if !stat_call(&classes.turn, &k.runs_ready, &[]).booleanize() {
            return;
        }
        if t.turns.is_some()
            && let Some(first) = player(t, 0)
        {
            let args = [
                t.game.get(&k.map),
                t.game.get(&k._volume_pre),
                t.motor.to_variant(),
                first.to_variant(),
            ];
            part(&t.game, &k._roster_turn, &k.reach, &args);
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

    fn held_ready(&self, k: &Keys) -> bool {
        stat_call(&self.classes().held, &k.ready, &[]).booleanize()
    }

    fn waits(&self, k: &Keys, t: &Tick, i: i64, rows: &PackedInt32Array) -> bool {
        let args = [i.to_variant(), rows.to_variant(), t.motor.to_variant()];
        stat_call(&self.classes().held, &k.waits, &args).booleanize()
    }

    /// [method post] of a player whose motor ran in script: when the players after him wait for theirs, the roster's
    /// passes come after his turn, for the rest of the roster.
    fn post_held(&self, k: &Keys, t: &Tick, i: i64, row: i64) {
        let classes = self.classes();
        let mut game = t.game.clone();
        let rows = row_of(k, &t.batch);
        let mut due: bool = read(&game, &k._head_due);
        let waits = self.waits(k, t, i, &rows);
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
                || !self.waits(k, t, i, &row_of(k, &t.batch)))
        {
            return;
        }
        part(
            &game,
            &k._walk_held,
            &k.over,
            &[(i + 1).to_variant(), t.tick.to_variant()],
        );
        // Still due when the next player's motor is script's too.
        write(&mut game, &k._head_due, due);
        let next = stat_call(
            &classes.held,
            &k.next_row,
            &[i.to_variant(), rows.to_variant()],
        );
        let next: i64 = next.try_to().unwrap_or(-1);
        if next < 0 || !call(&t.motor, &k.answered, &[next.to_variant()]).booleanize() {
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
        let tick = t.tick.to_variant();
        let hidden = part(
            &game,
            &k._walk_held,
            &k.hide,
            &[game.get(&k._batch_rows), tick.clone()],
        );
        game.set(&k._batch_rows, &hidden);
        self.run_roster_passes(k, t);
        let shown = part(&game, &k._walk_held, &k.show, &[game.get(&k._batch_rows)]);
        game.set(&k._batch_rows, &shown);
        if !self.state.borrow().spans_set || !read::<bool>(&t.guns, &k.armed) {
            return;
        }
        let Some(mut walk) = held::<Object>(&game, &k._walk_rows) else {
            return;
        };
        if read::<i64>(&walk, &k.answered) == t.tick {
            let spans = walk.call(&k.spans, &[tick]);
            t.batch.clone().set(&k.span_rows, &spans);
        }
    }

    /// The roster-wide native passes of this tick, once each: the post-head pass and the weapon lanes.
    fn run_roster_passes(&self, k: &Keys, t: &Tick) {
        let mut game = t.game.clone();
        if t.walk_available {
            // The first player may rest: the passes read what the motor answered for the others.
            call(&t.motor, &k.run_ahead, &[]);
        }
        let due: bool = read(&game, &k._head_due);
        if !due {
            return;
        }
        let native_tick = held::<Object>(&game, &k._native_tick);
        let field = |name: &StringName| {
            native_tick
                .as_ref()
                .map(|n| n.get(name))
                .unwrap_or_default()
        };
        let tick = t.tick.to_variant();
        if read::<bool>(&t.guns, &k.armed) && self.state.borrow().spans_set {
            let args = [
                tick.clone(),
                game.get(&k._head_ids),
                t.players.to_variant(),
                game.get(&k._batch_rows),
                game.get(&k._batch_pairs),
                field(&k.state),
                game.get(&k._volume_pre),
                row_of(k, &t.batch).to_variant(),
            ];
            part(&game, &k._walk_rows, &k.run, &args);
        }
        let classes = self.classes();
        if let Some(mut stats) = held::<Object>(&game, &k.demo_stats) {
            let all = stat_int(&classes.demo, &k.whole_all);
            let whole = if read(&game, &k._demo_gated) {
                stats.call(&k.whole_turns, &[]).try_to().unwrap_or(all)
            } else {
                all
            };
            if whole != stat_int(&classes.demo, &k.whole_none) {
                let args = [game.to_variant(), (whole == all).to_variant()];
                part(&game, &k._whole_turn, &k.keep_whole, &args);
            }
        }
        // After the first finish the motor batch's native run has answered every row: the post-head pass for all.
        write(&mut game, &k._head_due, false);
        let since = if t.fine { usec() } else { 0 };
        let reads = part(&game, &k._reads, &k.ready, &[]);
        let args = [
            tick,
            game.get(&k._head_ids),
            t.players.to_variant(),
            game.get(&k._batch_rows),
            field(&k.native),
            reads,
        ];
        part(&game, &k._head_pass, &k.run, &args);
        if t.fine {
            lap(k, &classes, "pb_head_pass", since);
        }
    }

    /// Whether gs-sim finished row `i`'s player (`GSSimRosterTurn`); false left it untouched.
    fn turn_taken(&self, k: &Keys, t: &Tick, i: i64, row: i64, told: bool) -> bool {
        let (Some(id), Some(player), Some(mut turns)) =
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
        let args = [id, player.to_variant(), pair, told.to_variant()];
        let said = if rests {
            turns.call(&k.take_rest, &args[..3])
        } else {
            turns.call(&k.take_headed, &args)
        };
        let said: i64 = said.try_to().unwrap_or_default();
        let classes = self.classes();
        let has = |name: &StringName| said & stat_int(&classes.turn, name) != 0;
        let headed = has(&k.headed_key);
        if headed {
            self.state.borrow_mut().sums.headed += 1;
        }
        if !has(&k.taken_key) {
            self.state.borrow_mut().sums.refused += 1;
            if headed {
                let args = [
                    t.game.to_variant(),
                    stat(&classes.own, &k.own_native),
                    i.to_variant(),
                    row.to_variant(),
                    told.to_variant(),
                    has(&k.carried).to_variant(),
                ];
                self.posted(part(&t.game, &k._whole_turn, &k.finish_headed, &args));
            }
            return headed;
        }
        let ctl = since - read::<i64>(&player, &k.ctl_usec);
        let carried = has(&k.carried) && !rests;
        if carried {
            call(&t.motor, &k.moved_after, &[row.to_variant()]);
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
        let answered = held::<Object>(&t.game, &k._walk_rows)
            .is_some_and(|w| read::<i64>(&w, &k.answered) == t.tick);
        let native =
            held::<Object>(&t.game, &k._native_tick).and_then(|n| held::<Object>(&n, &k.native));
        let (true, Some(native)) = (answered, native) else {
            return from;
        };
        let end: i64 = call(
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
        let Some(mut leave) = as_object(&part(
            game,
            &k._roster_leave,
            &k.ready,
            &[t.delta.to_variant()],
        )) else {
            return;
        };
        let words = part(
            game,
            &k._walk_rows,
            &k.left,
            &[from.to_variant(), to.to_variant()],
        );
        let out = held::<Object>(game, &k._walk_rows)
            .map(|w| w.get(&k.out))
            .unwrap_or_default();
        let gates = stat_int(&classes.leave, &k.hulls)
            + if mechanics(k, game) {
                stat_int(&classes.leave, &k.mechanics_key)
            } else {
                0
            };
        let mut at = 0_i64;
        loop {
            let args = [
                t.players.to_variant(),
                t.ids.to_variant(),
                game.get(&k._batch_pairs),
                words.clone(),
                from.to_variant(),
                at.to_variant(),
                t.tick.to_variant(),
                out.clone(),
                gates.to_variant(),
                game.get(&k._protect_anchor),
            ];
            at = leave.call(&k.take, &args).try_to().unwrap_or(-1);
            // Ahead of the refused row, whose own turn is ordered after these.
            let orders = leave.call(&k.orders, &[]);
            if let Some(mut waiting) = held::<Object>(&t.guns, &k.orders) {
                waiting.call(&k.take, &[orders]);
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
        let told: PackedInt64Array = leave.call(&k.tallies, &[]).try_to().unwrap_or_default();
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
        let args = [
            t.game.to_variant(),
            stat(&classes.own, &k.own_native),
            at.to_variant(),
            row.to_variant(),
            told.to_variant(),
            since.to_variant(),
            if census {
                classes.census.to_variant()
            } else {
                Variant::nil()
            },
            stat(&classes.player, &k.post_outcome_fast),
        ];
        self.posted(part(&t.game, &k._whole_turn, &k.finish, &args));
    }
}
