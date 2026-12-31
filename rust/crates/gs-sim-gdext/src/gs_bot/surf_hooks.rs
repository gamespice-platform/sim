//! `GSBotSurfPilot`'s turn for a subclass with hooks of its own, and the once-a-ride ask for the native pilot.
//! The order and the counters are here; a game's hooks are called by name.

use crate::names::{names, read, write};
use crate::stock::Stock;
use godot::prelude::*;

/// `GSBotSurfCourse.EVENT_NONE` and `EVENT_GOAL`.
const NONE: i64 = 0;
const GOAL: i64 = 1;
/// `GSBotSurfPilot.VETO_STEPS`.
const VETO_STEPS: f64 = 2000.0;
/// Where the simulator's `advance` answer keeps the path: six values a tick.
const PATH: usize = 55;
/// `_run`'s bit in `HOOKS`.
const RUN: u32 = 1 << 7;

/// What a subclass may define for itself: the pilot then stays in script.
static HOOKS: Stock = Stock::new(
    "gs_bot_surf_pilot.gd",
    &[
        "_keep_forecast",
        "_forecast",
        "_judge",
        "_check",
        "_veto",
        "_veto_run",
        "_veto_apply",
        "_run",
        "_track",
        "_follow",
        "policy",
        "command_for",
        "heading_of",
        "nearest",
    ],
);

names!(Names {
    advance,
    ahead_ok = "_ahead_ok",
    ahead_sim = "_ahead_sim",
    check_name = "_check",
    check_every,
    checks,
    command_ahead = "_command_ahead",
    command_for,
    cooldown = "_cooldown",
    drive = "_drive",
    drive_asked = "_drive_asked",
    drive_base = "_drive_base",
    drive_sim = "_drive_sim",
    duplicate_state,
    forecast = "_forecast",
    forecast_budget,
    future_score = "_future_score",
    hopeless,
    horizon,
    index = "_index",
    keep_forecast = "_keep_forecast",
    lookahead_ticks,
    native_pilot,
    over = "_override",
    over_left = "_override_left",
    pilot_turn,
    policy,
    position,
    pred_p = "_pred_p",
    pred_v = "_pred_v",
    ran_event = "_ran_event",
    reference_yaw,
    resyncs,
    rolling,
    run_name = "_run",
    score,
    scripted = "_scripted",
    sim,
    step,
    tick = "_tick",
    track = "_track",
    track_every,
    tracked = "_tracked",
    tracked_left = "_tracked_left",
    tracking,
    velocity,
    veto_budget,
    veto_run = "_veto_run",
    veto_ticks,
    vetoes,
    vt_pending = "_vt_pending",
    worth = "_worth",
});

thread_local! {
    static NAMES: Names = Names::default();
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct GSSimSurfHooks;

#[godot_api]
impl GSSimSurfHooks {
    /// Once a ride: whether a subclass decides in script, else the simulator's native pilot.
    #[func]
    fn open(&self, mut pilot: Gd<Object>) {
        crate::calls::hit("GSSimSurfHooks.open");
        NAMES.with(|k| open(k, &mut pilot));
    }

    /// `GSBotSurfPilot.action`: this tick's action, from the native pilot while it has an answer.
    #[func]
    fn act(&self, pilot: Gd<Object>, state: Variant) -> i64 {
        action(pilot, state)
    }

    /// `GSBotSurfPilot._run`: a simulated state run on, `first` held its next `held` ticks. Returns the ticks run.
    #[func]
    fn run(
        &self,
        mut pilot: Gd<Object>,
        state: Variant,
        ticks: i64,
        first: i64,
        held: i64,
        keep: bool,
    ) -> i64 {
        crate::calls::hit("GSSimSurfHooks.run");
        NAMES.with(|k| run(k, &mut pilot, &state, ticks, first, held, keep))
    }

    /// `GSBotSurfPilot._survives`: whether the future lives, its score left in `_future_score`.
    #[func]
    fn survives(&self, mut pilot: Gd<Object>, state: Variant, first: i64, ticks: i64) -> bool {
        crate::calls::hit("GSSimSurfHooks.survives");
        NAMES.with(|k| survives(k, &mut pilot, &state, first, ticks))
    }

    /// `GSBotSurfPilot._advance_for_latency`: a spread veto starts from where its answer will land.
    #[func]
    fn advance_for_latency(&self, mut pilot: Gd<Object>, state: Variant) {
        crate::calls::hit("GSSimSurfHooks.advance_for_latency");
        NAMES.with(|k| {
            let budget = read::<i64>(&pilot, &k.veto_budget).max(1) as f64;
            let late = (VETO_STEPS / budget).ceil() as i64;
            let late = late.min(read(&pilot, &k.check_every));
            let mut i = 0;
            while i < late {
                let first = read(&pilot, &k.over);
                let held = read::<i64>(&pilot, &k.over_left) - i;
                i += step_on(k, &mut pilot, &state, late - i, first, held).max(1);
                if read::<i64>(&pilot, &k.ran_event) != NONE {
                    return;
                }
            }
        });
    }

    /// This tick's action of a pilot whose subclass has hooks of its own.
    #[func]
    fn turn(&self, mut pilot: Gd<Object>, state: Variant) -> i64 {
        crate::calls::hit("GSSimSurfHooks.turn");
        NAMES.with(|k| turn(k, &mut pilot, &state))
    }
}

pub(crate) fn action(mut pilot: Gd<Object>, state: Variant) -> i64 {
    crate::calls::hit("GSSimSurfHooks.act");
    NAMES.with(|k| {
        if !read::<bool>(&pilot, &k.drive_asked) {
            open(k, &mut pilot);
        }
        if let Some(action) = driven(k, &mut pilot, &state) {
            return action;
        }
        if read::<bool>(&pilot, &k.scripted) {
            return turn(k, &mut pilot, &state);
        }
        #[cfg(feature = "surf_cache")]
        if let Ok(index) = pilot
            .get(&k.index)
            .try_to::<Gd<crate::surf_cache::GSSimSurfCache>>()
            && let Ok(state) = state.try_to::<Gd<Object>>()
        {
            let position = state.get("position").try_to().unwrap_or_default();
            let velocity = state.get("velocity").try_to().unwrap_or_default();
            let at = index.bind().nearest(position, velocity);
            let entries = pilot
                .get("entries")
                .try_to::<PackedFloat32Array>()
                .unwrap_or_default();
            return if at < 0 {
                0
            } else {
                entries.get(at as usize * 7 + 6).unwrap_or_default() as i64
            };
        }
        0
    })
}

fn open(k: &Names, pilot: &mut Gd<Object>) {
    write(pilot, &k.drive_asked, true);
    let scripted = HOOKS.own(pilot) != 0;
    write(pilot, &k.scripted, scripted);
    let sim_value = pilot.get(&k.sim);
    let index = pilot.get(&k.index);
    if scripted || sim_value.is_nil() || index.is_nil() {
        return;
    }
    if !advances(k, pilot, &sim_value) {
        return;
    }
    let Ok(mut sim) = sim_value.try_to::<Gd<Object>>() else {
        return;
    };
    if !sim.has_method(&k.native_pilot) {
        return;
    }
    let track_every = if read::<bool>(pilot, &k.tracking) {
        read::<i64>(pilot, &k.track_every)
    } else {
        0
    };
    let shape = PackedInt64Array::from(&[
        read::<i64>(pilot, &k.horizon),
        read::<i64>(pilot, &k.check_every),
        read::<i64>(pilot, &k.forecast_budget),
        read::<i64>(pilot, &k.veto_budget),
        i64::from(read::<bool>(pilot, &k.rolling)),
        track_every,
    ]);
    pilot.set(&k.drive_sim, &sim_value);
    let yaw = pilot.get(&k.reference_yaw);
    #[cfg(all(feature = "motor", feature = "surf_cache"))]
    let drive = crate::surf_sim::pilot(&mut sim, index, shape, yaw);
    #[cfg(not(all(feature = "motor", feature = "surf_cache")))]
    let drive = sim.call(&k.native_pilot, &[index, shape.to_variant(), yaw]);
    pilot.set(&k.drive, &drive);
    let base = [
        &k.checks,
        &k.vetoes,
        &k.hopeless,
        &k.resyncs,
        &k.lookahead_ticks,
        &k.veto_ticks,
    ]
    .map(|name| read::<i64>(pilot, name));
    pilot.set(&k.drive_base, &PackedInt64Array::from(&base).to_variant());
}

fn turn(k: &Names, pilot: &mut Gd<Object>, state: &Variant) -> i64 {
    let simulated = !pilot.get(&k.sim).is_nil();
    let tracking = read::<bool>(pilot, &k.tracking);
    let looks = simulated && read::<i64>(pilot, &k.horizon) > 0;
    let due = |pilot: &Gd<Object>| {
        read::<i64>(pilot, &k.over_left) <= 0
            && read::<i64>(pilot, &k.tick) % read::<i64>(pilot, &k.check_every).max(1) == 0
    };
    if read::<bool>(pilot, &k.vt_pending) {
        pilot.call(&k.veto_run, &[]);
        if !read::<bool>(pilot, &k.vt_pending) && read::<bool>(pilot, &k.rolling) {
            let first = pilot.get(&k.over);
            let left = pilot.get(&k.over_left);
            pilot.call(&k.forecast, &[state.clone(), first, left]);
        }
    } else if looks && !tracking && read::<bool>(pilot, &k.rolling) {
        pilot.call(&k.keep_forecast, std::slice::from_ref(state));
    } else if looks && due(pilot) {
        pilot.call(&k.check_name, std::slice::from_ref(state));
    }
    let tick = read::<i64>(pilot, &k.tick);
    write(pilot, &k.tick, tick + 1);
    let cooldown = read::<i64>(pilot, &k.cooldown);
    if cooldown > 0 {
        write(pilot, &k.cooldown, cooldown - 1);
    }
    let left = read::<i64>(pilot, &k.over_left);
    if left > 0 {
        write(pilot, &k.over_left, left - 1);
        return read::<i64>(pilot, &k.over);
    }
    if tracking && simulated {
        let mut hold = read::<i64>(pilot, &k.tracked_left);
        if hold <= 0 {
            let best = pilot.call(&k.track, std::slice::from_ref(state));
            pilot.set(&k.tracked, &best);
            hold = read::<i64>(pilot, &k.track_every);
        }
        write(pilot, &k.tracked_left, hold - 1);
        return read::<i64>(pilot, &k.tracked);
    }
    pilot
        .call(&k.policy, std::slice::from_ref(state))
        .try_to()
        .unwrap_or(0)
}

/// The native pilot's action, the counters kept in step; `None` without one or once the simulator has changed.
fn driven(k: &Names, pilot: &mut Gd<Object>, state: &Variant) -> Option<i64> {
    let drive = pilot.get(&k.drive);
    if drive.is_nil() {
        return None;
    }
    let sim = pilot.get(&k.sim);
    if !sim.is_nil() && sim == pilot.get(&k.drive_sim) {
        let args = [
            drive,
            state.clone(),
            Callable::from_object_method(pilot, &k.command_ahead).to_variant(),
            Callable::from_object_method(pilot, &k.worth).to_variant(),
        ];
        #[cfg(all(feature = "motor", feature = "surf_cache"))]
        let told = crate::surf_sim::turn(&sim, &args);
        #[cfg(not(all(feature = "motor", feature = "surf_cache")))]
        let told = sim.call(&k.pilot_turn, &args);
        let told: PackedFloat64Array = told.try_to().unwrap_or_default();
        if let Some([action, counts @ ..]) = told.as_slice().get(..7) {
            let base: PackedInt64Array = read(pilot, &k.drive_base);
            let counters = [
                &k.checks,
                &k.vetoes,
                &k.hopeless,
                &k.resyncs,
                &k.lookahead_ticks,
                &k.veto_ticks,
            ];
            for (i, (name, count)) in counters.into_iter().zip(counts).enumerate() {
                write(pilot, name, base.get(i).unwrap_or(0) + *count as i64);
            }
            return (*action >= 0.0).then_some(*action as i64);
        }
    }
    pilot.set(&k.drive, &Variant::nil());
    None
}

/// `_advances`, asked of the script once a simulator.
fn advances(k: &Names, pilot: &mut Gd<Object>, sim: &Variant) -> bool {
    if pilot.get(&k.ahead_sim) == *sim {
        return read(pilot, &k.ahead_ok);
    }
    let ok = sim
        .try_to::<Gd<Object>>()
        .is_ok_and(|sim| sim.has_method("advance"))
        && pilot
            .get(&k.index)
            .try_to::<Gd<Object>>()
            .is_ok_and(|index| index.has_method("set_moves"))
        && HOOKS.own(pilot) == 0;
    pilot.set(&k.ahead_sim, sim);
    write(pilot, &k.ahead_ok, ok);
    ok
}

/// `run`, or the subclass's own `_run`.
fn step_on(
    k: &Names,
    pilot: &mut Gd<Object>,
    state: &Variant,
    ticks: i64,
    first: i64,
    held: i64,
) -> i64 {
    if HOOKS.own(pilot) & RUN == 0 {
        return run(k, pilot, state, ticks, first, held, false);
    }
    let args = [
        state.clone(),
        ticks.to_variant(),
        first.to_variant(),
        held.to_variant(),
    ];
    pilot.call(&k.run_name, &args).try_to().unwrap_or(1)
}

fn run(
    k: &Names,
    pilot: &mut Gd<Object>,
    state: &Variant,
    ticks: i64,
    first: i64,
    held: i64,
    keep: bool,
) -> i64 {
    let sim = pilot.get(&k.sim);
    let yaw = pilot.get(&k.reference_yaw);
    let index = pilot.get(&k.index);
    let mut path: Vec<(Vector3, Vector3)> = Vec::new();
    let mut native = None;
    if !index.is_nil() && advances(k, pilot, &sim) {
        let args = [
            state.clone(),
            index,
            ticks.to_variant(),
            if held > 0 { first } else { -1 }.to_variant(),
            held.max(0).to_variant(),
            yaw.clone(),
            keep.to_variant(),
        ];
        #[cfg(all(feature = "motor", feature = "surf_cache"))]
        let told = crate::surf_sim::advance(&sim, &args);
        #[cfg(not(all(feature = "motor", feature = "surf_cache")))]
        let told = sim.call(&k.advance, &args);
        let told: PackedFloat64Array = told.try_to().unwrap_or_default();
        if let [event, ran, ..] = told.as_slice() {
            native = Some(((*event as i64).max(NONE), *ran as i64));
            if keep {
                let ticks = told.as_slice().get(PATH..).unwrap_or_default();
                path.extend(ticks.chunks_exact(6).map(|t| {
                    let at = |i: usize| Vector3::new(t[i] as f32, t[i + 1] as f32, t[i + 2] as f32);
                    (at(0), at(3))
                }));
            }
        }
    }
    let (event, ran) = native.unwrap_or_else(|| {
        let action = if held > 0 {
            first.to_variant()
        } else {
            pilot.call(&k.policy, std::slice::from_ref(state))
        };
        let command = pilot.call(&k.command_for, &[sim.clone(), action, state.clone(), yaw]);
        #[cfg(all(feature = "motor", feature = "surf_cache"))]
        let event = crate::surf_sim::single(&sim, state, &command);
        #[cfg(not(all(feature = "motor", feature = "surf_cache")))]
        let event = sim.call(&k.step, &[state.clone(), command]);
        if keep && let Ok(moved) = state.try_to::<Gd<Object>>() {
            path.push((read(&moved, &k.position), read(&moved, &k.velocity)));
        }
        (event.try_to().unwrap_or(NONE), 1)
    });
    write(pilot, &k.ran_event, event);
    if !path.is_empty() {
        let mut at: PackedVector3Array = read(pilot, &k.pred_p);
        let mut moving: PackedVector3Array = read(pilot, &k.pred_v);
        for (position, velocity) in path {
            at.push(position);
            moving.push(velocity);
        }
        pilot.set(&k.pred_p, &at.to_variant());
        pilot.set(&k.pred_v, &moving.to_variant());
    }
    ran
}

fn survives(k: &Names, pilot: &mut Gd<Object>, state: &Variant, first: i64, ticks: i64) -> bool {
    #[cfg(all(feature = "motor", feature = "surf_cache"))]
    let ahead = crate::surf_sim::duplicate(state);
    #[cfg(not(all(feature = "motor", feature = "surf_cache")))]
    let ahead = state.call(&k.duplicate_state, &[]);
    let counter = if first >= 0 {
        &k.veto_ticks
    } else {
        &k.lookahead_ticks
    };
    let mut t = 0;
    while t < ticks {
        let held = if first >= 0 {
            read::<i64>(pilot, &k.check_every) - t
        } else {
            0
        };
        let ran = step_on(k, pilot, &ahead, ticks - t, first, held).max(1);
        t += ran;
        let counted = read::<i64>(pilot, counter) + ran;
        write(pilot, counter, counted);
        match read::<i64>(pilot, &k.ran_event) {
            NONE => {}
            GOAL => {
                write(pilot, &k.future_score, f64::INFINITY);
                return true;
            }
            _ => {
                write(pilot, &k.future_score, (t - 1) as f64);
                return false;
            }
        }
    }
    let score = pilot.get(&k.score).try_to::<Callable>();
    let worth = score
        .ok()
        .filter(Callable::is_valid)
        .map_or(0.0, |score| crate::game_frame::float(&score.call(&[ahead])));
    write(pilot, &k.future_score, worth);
    true
}
