//! `GSBotSurfPilot`'s turn for a subclass with hooks of its own, and the once-a-ride ask for the native pilot.
//! The order and the counters are here; a game's hooks are called by name.

use crate::names::{names, read, write};
use crate::stock::Stock;
use godot::prelude::*;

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
    advances = "_advances",
    check_name = "_check",
    check_every,
    checks,
    cooldown = "_cooldown",
    drive = "_drive",
    drive_asked = "_drive_asked",
    drive_base = "_drive_base",
    drive_sim = "_drive_sim",
    forecast = "_forecast",
    forecast_budget,
    hopeless,
    horizon,
    index = "_index",
    keep_forecast = "_keep_forecast",
    lookahead_ticks,
    native_pilot,
    over = "_override",
    over_left = "_override_left",
    policy,
    reference_yaw,
    resyncs,
    rolling,
    scripted = "_scripted",
    sim,
    tick = "_tick",
    track = "_track",
    track_every,
    tracked = "_tracked",
    tracked_left = "_tracked_left",
    tracking,
    veto_budget,
    veto_run = "_veto_run",
    veto_ticks,
    vetoes,
    vt_pending = "_vt_pending",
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

    /// This tick's action of a pilot whose subclass has hooks of its own.
    #[func]
    fn turn(&self, mut pilot: Gd<Object>, state: Variant) -> i64 {
        crate::calls::hit("GSSimSurfHooks.turn");
        NAMES.with(|k| turn(k, &mut pilot, &state))
    }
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
    if !pilot.call(&k.advances, &[]).booleanize() {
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
