//! The turns of a bot's surf ride: begun at its route's edge, handed to a recording at the takeoff, and ended with its
//! counts. `surf_legs.rs` steers what lies between. A pilot script of a game's own (`fc_surf.gd` extended) is asked for
//! the turns it replaces.
//!
//! Script is called for what a game or an addon owns: the edge's simulator (`_sim_for`), the recorded rides' pick, the
//! ride's own `begin` and the brain's `ride_ended`.

use godot::builtin::AnyDictionary;
use godot::classes::GDScript;
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// Longest a ride may take, seconds (`fc_surf.gd`'s `RIDE_SECONDS`).
const RIDE_SECONDS: f64 = 30.0;
/// `GSBotSurfRide`'s statuses.
const LANDED: i64 = 1;
const TIMED_OUT: i64 = 3;
/// A pilot's counts, summed over the rides it ended.
const COUNTS: [&str; 6] = [
    "checks",
    "vetoes",
    "hopeless",
    "resyncs",
    "lookahead_ticks",
    "veto_ticks",
];

const BEGIN: u32 = 1;
const TAKE_OVER: u32 = 1 << 1;
const END: u32 = 1 << 2;
static SURF: Stock = Stock::new("fc_surf.gd", &["begin_ride", "take_over", "end_ride"]);

names!(Keys {
    begin_ride, take_over, end_ride,
    // The surf pilot and an edge.
    rides, ride_script, sim_for = "_sim_for", begun, landed, fell, timed_out, pilot_totals,
    veto, course, cache, id,
    // A ride, its mind and the recorder.
    begin, recording, picked, recorded, decode, ticks, pilot, ride, brain, ride_ended, controller,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Puts `bot` on `edge`, the surf pilot's edge `id`.
pub(crate) fn begin(
    surf: &mut Obj,
    bot: &Obj,
    mind: &mut Obj,
    id: i64,
    edge: &Obj,
    tick: i64,
    tick_rate: f64,
) {
    KEYS.with(|k| {
        if SURF.own(surf) & BEGIN != 0 {
            surf.call(
                &k.begin_ride,
                &[
                    bot.to_variant(),
                    mind.to_variant(),
                    id.to_variant(),
                    tick.to_variant(),
                    tick_rate.to_variant(),
                ],
            );
            return;
        }
        let sim = if read::<bool>(edge, &k.veto) {
            surf.call(&k.sim_for, &[edge.to_variant(), bot.get(&k.controller)])
        } else {
            Variant::nil()
        };
        let Some(mut script) = held::<GDScript>(surf, &k.ride_script) else {
            godot_error!("gs-sim: fc_surf.gd has no ride_script, so no ride begins");
            return;
        };
        let Ok(mut ride) = script.call("new", &[]).try_to::<Obj>() else {
            return;
        };
        ride.call(
            &k.begin,
            &[
                edge.get(&k.cache),
                edge.get(&k.course),
                sim,
                tick.to_variant(),
                tick_rate.to_variant(),
                RIDE_SECONDS.to_variant(),
            ],
        );
        // A recording starts at the takeoff the recorder saw (airborne above no island), so the pilot runs up and the
        // recording takes over there.
        if let Some(mut rides) = held::<Object>(surf, &k.rides) {
            let entry = crate::surf_book::pick(&mut rides, read(edge, &k.id)).to_variant();
            if entry.try_to::<AnyDictionary>().is_ok_and(|e| !e.is_empty()) {
                ride.set_meta(&k.recording, &entry);
            }
        }
        write(mind, &k.ride, ride);
        write(surf, &k.begun, read::<i64>(surf, &k.begun) + 1);
    });
}

/// The recording `ride` was picked with takes over.
pub(crate) fn take_over(surf: &mut Obj, ride: &mut Obj) {
    KEYS.with(|k| {
        if SURF.own(surf) & TAKE_OVER != 0 {
            surf.call(&k.take_over, &[ride.to_variant()]);
            return;
        }
        let entry = ride.get_meta(&k.recording);
        ride.remove_meta(&k.recording);
        let data = entry
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|e| e.get("data"));
        write(ride, &k.picked, entry);
        if let Some(data) = data {
            write(ride, &k.recorded, data);
        }
        if let Some(rides) = held::<Object>(surf, &k.rides) {
            static RECORDER: Stock = Stock::new("fc_surf_rides.gd", &["decode"]);
            let stock = RECORDER.extends(&rides) && RECORDER.own(&rides) == 0;
            ride.set("fc_recording", &stock.to_variant());
            write(
                ride,
                &k.decode,
                Callable::from_object_method(&rides, &k.decode),
            );
        }
        write(ride, &k.ticks, 1_i64);
    });
}

/// Counts how `ride` ended and tells the brain, which asks for its route again.
pub(crate) fn end(surf: &mut Obj, mind: &mut Obj, ride: &Obj, status: i64) {
    KEYS.with(|k| {
        if SURF.own(surf) & END != 0 {
            surf.call(
                &k.end_ride,
                &[mind.to_variant(), ride.to_variant(), status.to_variant()],
            );
            return;
        }
        let count = match status {
            LANDED => &k.landed,
            TIMED_OUT => &k.timed_out,
            _ => &k.fell,
        };
        write(surf, count, read::<i64>(surf, count) + 1);
        tally(k, surf, ride);
        write(mind, &k.ride, Variant::nil());
        if let Some(mut brain) = held::<Object>(mind, &k.brain) {
            brain.call(&k.ride_ended, &[(status == LANDED).to_variant()]);
        }
    });
}

/// Adds the ended ride's pilot to the totals, or counts it as a recorded one.
fn tally(k: &Keys, surf: &Obj, ride: &Obj) {
    let Ok(totals) = surf.get(&k.pilot_totals).try_to::<AnyDictionary>() else {
        return;
    };
    let recorded = ride
        .get(&k.recorded)
        .try_to::<AnyDictionary>()
        .is_ok_and(|r| !r.is_empty());
    let pilot = held::<Object>(ride, &k.pilot);
    crate::any_dict::edit(totals, |totals| {
        let mut add = |key: &str, by: i64| {
            let was = totals
                .get(key)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or(0);
            totals.set(key, was + by);
        };
        if recorded {
            add("recorded", 1);
        } else if let Some(pilot) = &pilot {
            for key in COUNTS {
                add(key, pilot.get(key).try_to_relaxed().unwrap_or(0));
            }
        }
    });
}
