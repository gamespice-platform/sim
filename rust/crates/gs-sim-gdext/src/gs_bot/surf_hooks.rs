//! `GSBotSurfPilot`'s turn for a subclass with hooks of its own, and the once-a-ride ask for the native pilot.
//! Forecast, veto and tracking are `gs_sim_bots::surf_pilot`'s for both; a game's policy and command are called by name.

use crate::names::{names, read, write};
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_bots::Vec3;
use gs_sim_bots::surf_pilot::{Now, Pilot, Point, Rider, Rules};

/// `GSBotSurfCourse.EVENT_NONE` and `EVENT_GOAL`.
const NONE: i64 = 0;
const GOAL: i64 = 1;
/// `GSBotSurfPilotCache.ACTIONS`, `STRIDE` and the action's place in an entry.
const ACTIONS: i64 = 11;
const STRIDE: usize = 7;
const DONE: usize = 6;
/// Where the simulator's `advance` answer keeps the path: six values a tick.
const PATH: usize = 55;
/// What a subclass may define for itself: its futures then step one tick at a time through its own hooks.
static HOOKS: Stock = Stock::new(
    "gs_bot_surf_pilot.gd",
    &["policy", "command_for", "heading_of", "nearest"],
);

names!(Names {
    advance,
    ahead_ok = "_ahead_ok",
    ahead_sim = "_ahead_sim",
    check_every,
    checks,
    command_ahead = "_command_ahead",
    command_for,
    drive = "_drive",
    drive_asked = "_drive_asked",
    drive_base = "_drive_base",
    drive_sim = "_drive_sim",
    entries,
    is_grounded,
    ride_end = "_ride_end",
    duplicate_state,
    forecast_budget,
    future_score = "_future_score",
    hopeless,
    horizon,
    index = "_index",
    follow,
    distance_squared,
    lookahead_ticks,
    nearest,
    native_pilot,
    pilot_turn,
    policy,
    reference_yaw,
    resyncs,
    rolling,
    score,
    scripted = "_scripted",
    sim,
    step,
    track_every,
    tracking,
    turns = "_turns",
    veto_budget,
    veto_ticks,
    vetoes,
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

    /// `GSBotSurfPilot.future`: whether the future lives, its score left in `_future_score`.
    #[func]
    fn survives(&self, mut pilot: Gd<Object>, state: Variant, first: i64, ticks: i64) -> bool {
        crate::calls::hit("GSSimSurfHooks.survives");
        NAMES.with(|k| survives(k, &mut pilot, &state, first, ticks))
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
            let position = crate::fps_state::get(&state, "position")
                .try_to()
                .unwrap_or_default();
            let velocity = crate::fps_state::get(&state, "velocity")
                .try_to()
                .unwrap_or_default();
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

/// A scripted pilot's kept forecast, veto and held action between two turns.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct GSSimSurfTurns {
    pilot: Pilot<Kept>,
}

/// A simulated state: a clone is the script's own copy of it.
struct Kept(Variant);

impl Clone for Kept {
    fn clone(&self) -> Self {
        Self(NAMES.with(|k| duplicate(k, &self.0)))
    }
}

/// One turn of a scripted pilot: the ridden state, ridden on by the pilot's own hooks.
struct Hooked<'a> {
    k: &'a Names,
    pilot: &'a mut Gd<Object>,
    state: &'a Variant,
}

impl Rider for Hooked<'_> {
    type State = Kept;

    fn copy(&mut self) -> Kept {
        Kept(duplicate(self.k, self.state))
    }

    fn run(
        &mut self,
        s: &mut Kept,
        ticks: i64,
        (first, held): (i64, i64),
        path: Option<&mut Vec<Point>>,
    ) -> (i64, i64) {
        run(self.k, self.pilot, &s.0, ticks, first, held, path)
    }

    fn score(&mut self, s: &Kept) -> f64 {
        worth(self.k, self.pilot, &s.0)
    }

    fn policy(&mut self) -> i64 {
        policy(self.k, self.pilot, self.state)
    }

    /// Sticky: the ride followed is kept unless another is much nearer.
    fn aim(&mut self, following: &mut i64, ahead: i64) -> Option<(i64, i64)> {
        const WINDOW: i64 = 48;
        const RATIO: f64 = 4.0;
        const SLACK: f64 = 0.25;
        let k = self.k;
        let anywhere = self
            .pilot
            .call(&k.nearest, std::slice::from_ref(self.state))
            .try_to_relaxed::<i64>()
            .unwrap_or(-1);
        let ends: PackedInt32Array = read(self.pilot, &k.ride_end);
        let end = |i: i64| {
            usize::try_from(i)
                .ok()
                .and_then(|i| ends.get(i))
                .map(i64::from)
        };
        *following = match (
            end(*following),
            self.pilot.get(&k.index).try_to::<Gd<Object>>(),
        ) {
            (Some(end), Ok(mut index)) if anywhere >= 0 => {
                let (at, moving) = place(self.state);
                let args = vslice![
                    *following,
                    end.min(*following + WINDOW),
                    anywhere,
                    at,
                    moving,
                    RATIO,
                    SLACK
                ];
                index.call(&k.follow, args).try_to().unwrap_or(anywhere)
            }
            _ => anywhere,
        };
        let target = (*following + ahead).min(end(*following)? - 1);
        let entries: PackedFloat32Array = read(self.pilot, &k.entries);
        let done = entries.get(*following as usize * STRIDE + DONE)?;
        Some((done as i64, target))
    }

    fn off(&mut self, s: &Kept, target: i64) -> f64 {
        let (at, moving) = place(&s.0);
        let index = self.pilot.get(&self.k.index).try_to::<Gd<Object>>();
        index.map_or(f64::INFINITY, |mut index| {
            crate::game_frame::float(
                &index.call(&self.k.distance_squared, vslice![target, at, moving]),
            )
        })
    }
}

fn duplicate(k: &Names, state: &Variant) -> Variant {
    #[cfg(all(feature = "motor", feature = "surf_cache"))]
    {
        let _ = k;
        crate::surf_sim::duplicate(state)
    }
    #[cfg(not(all(feature = "motor", feature = "surf_cache")))]
    state.call(&k.duplicate_state, &[])
}

/// Where a state is and how it moves.
fn place(state: &Variant) -> (Vector3, Vector3) {
    state.try_to::<Gd<Object>>().map_or_else(
        |_| Default::default(),
        |s| {
            (
                crate::fps_state::read(&s, "position"),
                crate::fps_state::read(&s, "velocity"),
            )
        },
    )
}

fn policy(k: &Names, pilot: &mut Gd<Object>, state: &Variant) -> i64 {
    let action = pilot.call(&k.policy, std::slice::from_ref(state));
    action.try_to_relaxed().unwrap_or(0)
}

/// The course's score of a state, 0 without one.
fn worth(k: &Names, pilot: &Gd<Object>, state: &Variant) -> f64 {
    let score = pilot.get(&k.score).try_to::<Callable>().ok();
    score.filter(Callable::is_valid).map_or(0.0, |score| {
        crate::game_frame::float(&score.call(std::slice::from_ref(state)))
    })
}

fn turn(k: &Names, pilot: &mut Gd<Object>, state: &Variant) -> i64 {
    if pilot.get(&k.sim).is_nil() {
        return policy(k, pilot, state);
    }
    let mut turns = match pilot.get(&k.turns).try_to::<Gd<GSSimSurfTurns>>() {
        Ok(turns) => turns,
        Err(_) => {
            let turns = GSSimSurfTurns::new_gd();
            pilot.set(&k.turns, &turns.to_variant());
            turns
        }
    };
    let number = |name: &StringName| read::<i64>(pilot, name);
    let rules = Rules {
        horizon: number(&k.horizon),
        check_every: number(&k.check_every),
        forecast_budget: number(&k.forecast_budget),
        veto_budget: number(&k.veto_budget),
        actions: ACTIONS,
        rolling: read(pilot, &k.rolling),
        track_every: if read::<bool>(pilot, &k.tracking) {
            number(&k.track_every)
        } else {
            0
        },
    };
    let (position, velocity) = place(state);
    let grounded = state.try_to::<Gd<Object>>().is_ok_and(|mut s| {
        s.has_method(&k.is_grounded) && s.call(&k.is_grounded, &[]).booleanize()
    });
    let vec = |v: Vector3| Vec3::new(v.x, v.y, v.z);
    let now = Now {
        position: vec(position),
        velocity: vec(velocity),
        grounded,
    };
    // Taken out for the turn: a hook may ask the pilot anything, a reset included.
    let mut own = std::mem::take(&mut turns.bind_mut().pilot);
    let before = own.tally;
    let mut rider = Hooked { k, pilot, state };
    let action = own.action(&mut rider, &rules, now);
    let after = own.tally;
    turns.bind_mut().pilot = own;
    for (name, count) in [
        (&k.checks, after.checks - before.checks),
        (&k.vetoes, after.vetoes - before.vetoes),
        (&k.hopeless, after.hopeless - before.hopeless),
        (&k.resyncs, after.resyncs - before.resyncs),
        (
            &k.lookahead_ticks,
            after.lookahead_ticks - before.lookahead_ticks,
        ),
        (&k.veto_ticks, after.veto_ticks - before.veto_ticks),
    ] {
        if count != 0 {
            let total = read::<i64>(pilot, name) + count;
            write(pilot, name, total);
        }
    }
    action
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

/// A simulated state run on, `first` held its next `held` ticks, then the policy: up to `ticks` in one native call,
/// else one here. The ticks run and the last one's event; `path` gets where each left the ride.
fn run(
    k: &Names,
    pilot: &mut Gd<Object>,
    state: &Variant,
    ticks: i64,
    first: i64,
    held: i64,
    path: Option<&mut Vec<Point>>,
) -> (i64, i64) {
    let sim = pilot.get(&k.sim);
    let yaw = pilot.get(&k.reference_yaw);
    let index = pilot.get(&k.index);
    if !index.is_nil() && advances(k, pilot, &sim) {
        let args = [
            state.clone(),
            index,
            ticks.to_variant(),
            if held > 0 { first } else { -1 }.to_variant(),
            held.max(0).to_variant(),
            yaw.clone(),
            path.is_some().to_variant(),
        ];
        #[cfg(all(feature = "motor", feature = "surf_cache"))]
        let told = crate::surf_sim::advance(&sim, &args);
        #[cfg(not(all(feature = "motor", feature = "surf_cache")))]
        let told = sim.call(&k.advance, &args);
        let told: PackedFloat64Array = told.try_to().unwrap_or_default();
        if let [event, ran, ..] = told.as_slice() {
            if let Some(path) = path {
                let ticks = told.as_slice().get(PATH..).unwrap_or_default();
                path.extend(ticks.chunks_exact(6).map(|t| {
                    let at = |i: usize| Vec3::new(t[i] as f32, t[i + 1] as f32, t[i + 2] as f32);
                    (at(0), at(3))
                }));
            }
            return ((*ran as i64).max(1), (*event as i64).max(NONE));
        }
    }
    let action = if held > 0 {
        first
    } else {
        policy(k, pilot, state)
    };
    let args = [sim.clone(), action.to_variant(), state.clone(), yaw];
    let command = pilot.call(&k.command_for, &args);
    #[cfg(all(feature = "motor", feature = "surf_cache"))]
    let event = crate::surf_sim::single(&sim, state, &command);
    #[cfg(not(all(feature = "motor", feature = "surf_cache")))]
    let event = sim.call(&k.step, &[state.clone(), command]);
    if let Some(path) = path {
        let (p, v) = place(state);
        path.push((Vec3::new(p.x, p.y, p.z), Vec3::new(v.x, v.y, v.z)));
    }
    (1, event.try_to().unwrap_or(NONE))
}

fn survives(k: &Names, pilot: &mut Gd<Object>, state: &Variant, first: i64, ticks: i64) -> bool {
    let ahead = duplicate(k, state);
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
        let (ran, event) = run(k, pilot, &ahead, ticks - t, first, held, None);
        t += ran;
        let counted = read::<i64>(pilot, counter) + ran;
        write(pilot, counter, counted);
        match event {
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
    let worth = worth(k, pilot, &ahead);
    write(pilot, &k.future_score, worth);
    true
}
