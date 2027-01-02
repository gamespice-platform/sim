//! `GSNpcDirectorWaves`' clock: the breather, the release of a wave and when it ends, off the script's own fields. The
//! script runs for what happens: a wave that starts and one that ends.

use godot::prelude::*;

use crate::names::{alive, names, read, write};
use crate::stock::Stock;

/// `GSNpcDirectorWaves.Style`.
pub(crate) const ROUNDS: i64 = 0;
const CYCLE: i64 = 1;
const CLOCK: i64 = 2;

/// `GSNpcDirectorWaves.Stage`.
const QUIET: i64 = 1;
pub(crate) const HORDE: i64 = 2;
const DONE: i64 = 3;

names! {
    Keys {
        style, stage, index, budget, sent, elapsed, stage_elapsed, since_last_sent, living = "alive", players, spec,
        release, release_base, release_growth, growth, growth_accel, first_quiet_seconds, quiet_seconds, horde_seconds,
        overtime_seconds, straggler_count, straggler_seconds, owed = "_owed", quiet_own = "_quiet_own",
        first_pending = "_first_quiet_pending", start = "_start_horde", end = "_end_horde", tick, take, strength,
        twilight_seconds
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

const TICK: u32 = 1;
const TAKE: u32 = 1 << 1;
const STRENGTH: u32 = 1 << 2;
static WAVES: Stock = Stock::new(
    "gs_npc_director_waves.gd",
    &[
        "tick",
        "take",
        "strength",
        "_start_horde",
        "_end_horde",
        "_enter",
        "wave_size",
        "strength_of",
        "is_last",
    ],
);

/// Runs the schedule's tick, its own when its class has another.
pub(crate) fn tick(waves: &Gd<Object>, delta: f64, living: i64, players: i64) {
    KEYS.with(|k| {
        let mut waves = waves.clone();
        if WAVES.own(&waves) & TICK != 0 {
            waves.call(
                &k.tick,
                &[
                    delta.to_variant(),
                    living.to_variant(),
                    players.to_variant(),
                ],
            );
            return;
        }
        advance(k, waves, delta, living.max(0), players.max(1));
    });
}

fn advance(k: &Keys, mut waves: Gd<Object>, delta: f64, living: i64, players: i64) {
    let stage = read::<i64>(&waves, &k.stage);
    if stage != QUIET && stage != HORDE {
        return;
    }
    let elapsed = read::<f64>(&waves, &k.elapsed) + delta;
    let lasted = read::<f64>(&waves, &k.stage_elapsed) + delta;
    write(&mut waves, &k.living, living);
    write(&mut waves, &k.players, players);
    write(&mut waves, &k.elapsed, elapsed);
    write(&mut waves, &k.stage_elapsed, lasted);
    if stage == QUIET {
        if lasted >= quiet_length(k, &waves) {
            let index = read::<i64>(&waves, &k.index);
            if WAVES.own(&waves) & 8 != 0 {
                waves.call(&k.start, vslice![index]);
            } else {
                start(k, &mut waves, index);
            }
        }
        return;
    }
    let length = read::<f64>(&waves, &k.horde_seconds);
    match read::<i64>(&waves, &k.style) {
        ROUNDS => round(k, waves, delta, living),
        CYCLE if lasted >= length => end(k, &mut waves, false),
        CLOCK if length > 0.0 && lasted >= length => end(k, &mut waves, false),
        _ => {}
    }
}

/// A wave in play: what is owed grows at the release rate, and one that is all out ends when it is dead or drags on.
fn round(k: &Keys, mut waves: Gd<Object>, delta: f64, living: i64) {
    let left = read::<i64>(&waves, &k.budget) - read::<i64>(&waves, &k.sent);
    let owed = read::<f64>(&waves, &k.owed) + release_rate(k, &waves) * delta;
    write(&mut waves, &k.owed, owed.min(left as f64));
    if left > 0 {
        return;
    }
    let since = read::<f64>(&waves, &k.since_last_sent) + delta;
    write(&mut waves, &k.since_last_sent, since);
    if living <= 0 {
        end(k, &mut waves, false);
    } else if since >= read::<f64>(&waves, &k.overtime_seconds)
        || (living <= read::<i64>(&waves, &k.straggler_count)
            && since >= read::<f64>(&waves, &k.straggler_seconds))
    {
        end(k, &mut waves, true);
    }
}

fn enter(k: &Keys, waves: &mut Gd<Object>, stage: i64, index: i64) {
    if WAVES.own(waves) & 32 != 0 {
        waves.call("_enter", vslice![stage, index]);
        return;
    }
    write(waves, &k.stage, stage);
    write(waves, &k.index, index);
    write(waves, &k.stage_elapsed, 0.0);
    let quiet = if stage == QUIET {
        crate::game_frame::obj(waves, "wave_set")
            .map_or(-1., |mut set| set.call("quiet_of", vslice![index]).to())
    } else {
        -1.
    };
    write(waves, &k.quiet_own, quiet);
    waves.emit_signal("stage_changed", vslice![stage, index]);
}

fn start(k: &Keys, waves: &mut Gd<Object>, index: i64) {
    write(waves, &k.first_pending, false);
    let players = read::<i64>(waves, &k.players);
    let mut set = crate::game_frame::obj(waves, "wave_set");
    let spec = set
        .as_mut()
        .map_or_else(Variant::nil, |s| s.call("resolve", vslice![index, players]));
    waves.set(&k.spec, &spec);
    let budget = if let Ok(spec) = spec.try_to::<Gd<Object>>() {
        spec.get("size").to::<i64>()
    } else if read::<i64>(waves, &k.style) != ROUNDS {
        0
    } else if WAVES.own(waves) & 192 != 0 {
        waves.call("wave_size", vslice![index, players]).to()
    } else {
        let team = waves.get("wave_base").to::<i64>()
            + waves.get("wave_per_player").to::<i64>() * (players - 1).max(0);
        let step = (index - 1).max(0) as f64;
        let scale = 1.
            + read::<f64>(waves, &k.growth) * step
            + read::<f64>(waves, &k.growth_accel) * step * step;
        ((team as f64 * scale).round() as i64).max(1)
    };
    write(waves, &k.budget, budget);
    write(waves, &k.sent, 0i64);
    write(waves, &k.owed, 0.0);
    write(waves, &k.since_last_sent, 0.0);
    waves.set("overtime", &false.to_variant());
    enter(k, waves, HORDE, index);
    if let Some(set) = set.as_mut() {
        set.call("report_progress", vslice![index, false]);
        waves.emit_signal("wave_started", vslice![spec]);
    }
}

fn end(k: &Keys, waves: &mut Gd<Object>, overtime: bool) {
    if WAVES.own(waves) & 16 != 0 {
        waves.call(&k.end, vslice![overtime]);
        return;
    }
    waves.set("overtime", &overtime.to_variant());
    write(waves, &k.budget, 0i64);
    write(waves, &k.sent, 0i64);
    write(waves, &k.owed, 0.0);
    let index = read::<i64>(waves, &k.index);
    let last = if WAVES.own(waves) & 256 != 0 {
        waves.call("is_last", &[]).booleanize()
    } else {
        read::<i64>(waves, &k.style) == CLOCK || index >= waves.get("count").to::<i64>()
    };
    if last {
        enter(k, waves, DONE, index);
        if let Some(mut set) = crate::game_frame::obj(waves, "wave_set") {
            set.call("report_progress", vslice![index, true]);
        }
        waves.emit_signal("finished", &[]);
    } else {
        enter(k, waves, QUIET, index + 1);
    }
}

fn quiet_length(k: &Keys, waves: &Gd<Object>) -> f64 {
    if read::<bool>(waves, &k.first_pending) {
        return read(waves, &k.first_quiet_seconds);
    }
    let own = read::<f64>(waves, &k.quiet_own);
    if own >= 0.0 {
        own
    } else {
        read(waves, &k.quiet_seconds)
    }
}

/// Enemies a second, of a wave in play.
fn release_rate(k: &Keys, waves: &Gd<Object>) -> f64 {
    let set = alive::<Object>(waves, &k.spec).map_or(0.0, |spec| read::<f64>(&spec, &k.release));
    if set > 0.0 {
        return set;
    }
    let past = (read::<i64>(waves, &k.index) - 1).max(0) as f64;
    read::<f64>(waves, &k.release_base) * (1.0 + read::<f64>(waves, &k.release_growth) * past)
}

/// How many of a wave to release now, at most `most`, taken off what is owed.
pub(crate) fn take(waves: &Gd<Object>, most: i64) -> i64 {
    KEYS.with(|k| {
        let mut waves = waves.clone();
        if WAVES.own(&waves) & TAKE != 0 {
            return waves
                .call(&k.take, &[most.to_variant()])
                .try_to()
                .unwrap_or_default();
        }
        if read::<i64>(&waves, &k.stage) != HORDE
            || read::<i64>(&waves, &k.style) != ROUNDS
            || most <= 0
        {
            return 0;
        }
        let owed = read::<f64>(&waves, &k.owed);
        let sent = read::<i64>(&waves, &k.sent);
        let n = (owed.floor() as i64)
            .min(read::<i64>(&waves, &k.budget) - sent)
            .min(most);
        if n <= 0 {
            return 0;
        }
        write(&mut waves, &k.sent, sent + n);
        write(&mut waves, &k.owed, owed - n as f64);
        write(&mut waves, &k.since_last_sent, 0.0_f64);
        n
    })
}

/// How hard the stretch in play is; an endless clock grows with the time held, the others with the wave.
pub(crate) fn strength(waves: &Gd<Object>) -> f64 {
    KEYS.with(|k| {
        if WAVES.own(waves) & STRENGTH != 0 {
            return waves
                .clone()
                .call(&k.strength, &[])
                .try_to_relaxed()
                .unwrap_or(1.0);
        }
        let step = if read::<i64>(waves, &k.style) == CLOCK {
            let lasted = if read::<i64>(waves, &k.stage) == HORDE {
                read::<f64>(waves, &k.stage_elapsed).max(0.0)
            } else {
                0.0
            };
            lasted / (read::<f64>(waves, &k.quiet_seconds) + 60.0).max(1.0)
        } else {
            (read::<i64>(waves, &k.index).max(1) - 1) as f64
        };
        let (growth, more) = (
            read::<f64>(waves, &k.growth),
            read::<f64>(waves, &k.growth_accel),
        );
        1.0 + growth * step + more * step * step
    })
}

/// The wave schedule's tick for a script: one call a tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDirectorWaves {}

#[godot_api]
impl GSSimDirectorWaves {
    /// `GSNpcDirectorWaves.tick`: `waves` moved on by `delta` with `living` enemies up and `players` in the team.
    #[func]
    fn enter(mut waves: Gd<Object>, stage: i64, index: i64) {
        crate::calls::hit("GSSimDirectorWaves.enter");
        let _entered = crate::stock::entered(&waves, "_enter");
        KEYS.with(|k| enter(k, &mut waves, stage, index));
    }

    #[func]
    fn start(mut waves: Gd<Object>, index: i64) {
        crate::calls::hit("GSSimDirectorWaves.start");
        KEYS.with(|k| start(k, &mut waves, index));
    }

    #[func]
    fn end(mut waves: Gd<Object>, overtime: bool) {
        crate::calls::hit("GSSimDirectorWaves.end");
        let _entered = crate::stock::entered(&waves, "_end_horde");
        KEYS.with(|k| end(k, &mut waves, overtime));
    }

    #[func]
    fn tick(waves: Gd<Object>, delta: f64, living: i64, players: i64) {
        crate::calls::hit("GSSimDirectorWaves.tick");
        KEYS.with(|k| advance(k, waves, delta, living.max(0), players.max(1)));
    }

    /// `GSNpcDirectorWaves.seconds_left`: until the stage ends, -1 when something other than time ends it.
    #[func]
    pub(crate) fn seconds_left(waves: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimDirectorWaves.seconds_left");
        KEYS.with(|k| {
            let length = match read::<i64>(&waves, &k.stage) {
                QUIET => quiet_length(k, &waves),
                HORDE => {
                    let length = read::<f64>(&waves, &k.horde_seconds);
                    let style = read::<i64>(&waves, &k.style);
                    if style == ROUNDS || (style == CLOCK && length <= 0.0) {
                        return -1.0;
                    }
                    length
                }
                _ => return -1.0,
            };
            (length - read::<f64>(&waves, &k.stage_elapsed)).max(0.0)
        })
    }

    /// `GSNpcDirectorWaves.remaining`: what is left of a wave, owed and alive; -1 in the styles without one.
    #[func]
    pub(crate) fn remaining(waves: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimDirectorWaves.remaining");
        KEYS.with(|k| {
            if read::<i64>(&waves, &k.style) != ROUNDS {
                return -1;
            }
            if read::<i64>(&waves, &k.stage) != HORDE {
                return 0;
            }
            let owed = read::<i64>(&waves, &k.budget) - read::<i64>(&waves, &k.sent);
            owed.max(0) + read::<i64>(&waves, &k.living)
        })
    }

    /// `GSNpcDirectorWaves.daylight`: 0 (night) to 1 over a cycle, ramped through dawn and dusk; -1 in the others.
    #[func]
    pub(crate) fn daylight(waves: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimDirectorWaves.daylight");
        KEYS.with(|k| {
            if read::<i64>(&waves, &k.style) != CYCLE {
                return -1.0;
            }
            match read::<i64>(&waves, &k.stage) {
                QUIET => {}
                DONE => return 1.0,
                _ => return 0.0,
            }
            let length = quiet_length(k, &waves);
            let ramp = read::<f64>(&waves, &k.twilight_seconds).min(length * 0.5);
            if ramp <= 0.0 {
                return 1.0;
            }
            let lasted = read::<f64>(&waves, &k.stage_elapsed);
            (lasted / ramp)
                .min((length - lasted) / ramp)
                .clamp(0.0, 1.0)
        })
    }
}
