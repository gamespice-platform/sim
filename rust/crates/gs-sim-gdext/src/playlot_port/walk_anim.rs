//! A player's `GSPlayerAnimDriver` moved on by one tick: the locomotion state machine, the clip it wants, and the events
//! that clip's timeline crossed. A driver or a state machine of a class with its own step is driven by it.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node;
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::player_present::Moving;
use crate::stock::Stock;

names!(Keys {
    action = "_action",
    advance_action = "_advance_action",
    advance_to,
    air_grace,
    air_time = "_air_time",
    air_vertical = "_air_vertical",
    anim_set,
    built = "_built",
    by_id = "_by_id",
    clip,
    clip_event,
    clip_now = "_clip",
    clips,
    crouch_idle,
    crouch_walk,
    drive,
    elapsed = "_elapsed",
    events,
    facing = "_facing",
    fallback,
    fall,
    footstep,
    footsteps,
    fps,
    frames,
    idle,
    is_ready_to_play,
    jump,
    jump_speed,
    land,
    land_stride_speed,
    land_threshold,
    land_time,
    landing = "_land_time",
    loops,
    move_exit_speed,
    move_speed,
    play,
    run,
    run_exit_speed,
    run_speed,
    set_facing,
    speed,
    state = "_state",
    state_changed,
    states,
    touch = "_touch",
    walk,
    was_on_floor = "_was_on_floor",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static DRIVERS: Stock = Stock::new(
    "gs_player_anim_driver.gd",
    &["drive", "_advance_clip", "sinks", "set_facing"],
);
static STATES: Stock = Stock::new(
    "gs_player_anim_state.gd",
    &[
        "advance",
        "state",
        "_hop_touch",
        "_ground_state",
        "_moving",
        "_running",
    ],
);
static SETS: Stock = Stock::new("gs_player_anim_set.gd", &["clip", "_ensure_built"]);
static CLIPS: Stock = Stock::new(
    "gs_player_anim_clip.gd",
    &["events_between", "sheet_duration", "_crossed"],
);
static SINKS: Stock = Stock::new("gs_player_anim_sink.gd", &["is_ready_to_play"]);

/// `GSPlayerAnimState.HOP_TOUCH`: a touch shorter than this, at speed, does not end the air state.
const HOP_TOUCH: f64 = 0.05;

/// `driver.drive` for a player moving as `m`.
pub(super) fn drive(driver: &mut Gd<Node>, m: &Moving, delta: f64) {
    KEYS.with(|k| {
        let states = held::<Object>(driver, &k.states);
        let native =
            DRIVERS.own(driver) == 0 && states.as_ref().is_some_and(|s| STATES.own(s) == 0);
        match states {
            Some(mut states) if native => step(k, driver, &mut states, m, delta),
            _ => {
                let motion = vdict! {
                    "speed" => m.speed(),
                    "vertical" => f64::from(m.velocity.y),
                    "on_floor" => m.grounded,
                    "crouched" => m.crouch > 0.5,
                    "facing" => m.yaw.to_radians(),
                    "alive" => true,
                };
                driver.call(&k.drive, &[motion.to_variant(), delta.to_variant()]);
            }
        }
    });
}

fn step(k: &Keys, driver: &mut Gd<Node>, states: &mut Gd<Object>, m: &Moving, delta: f64) {
    let Some(mut set) = held::<Object>(driver, &k.anim_set) else {
        return;
    };
    let before: StringName = read(states, &k.state);
    let after = advance(k, states, &before, m, delta);
    if after != before {
        write(states, &k.state, after.clone());
        driver.emit_signal(&k.state_changed, &[before.to_variant(), after.to_variant()]);
    }
    if read::<StringName>(driver, &k.action) != StringName::default() {
        // A one-shot: started and heard by script, a few ticks long.
        driver.call(&k.advance_action, &[delta.to_variant()]);
    }
    let wanted = wanted_clip(k, &mut set, &after);
    let playing = held::<Object>(driver, &k.clip_now);
    if wanted.as_ref().map(Gd::instance_id) == playing.as_ref().map(Gd::instance_id) {
        if let Some(clip) = playing {
            advance_clip(k, driver, &clip, delta);
        }
    } else {
        let clip = wanted.to_variant();
        driver.set(&k.clip_now, &clip);
        write(driver, &k.elapsed, 0.0_f64);
        tell_sinks(k, driver, &k.play, &clip, 0.0);
    }
    let facing = m.yaw.to_radians();
    if !same(facing, read(driver, &k.facing)) {
        if sinks(driver).is_empty() {
            write(driver, &k.facing, facing);
        } else {
            driver.call(&k.set_facing, &[facing.to_variant()]);
        }
    }
}

/// `is_equal_approx`.
fn same(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < (1e-5 * a.abs()).max(1e-5)
}

/// `GSPlayerAnimState.advance` for a live player on foot.
fn advance(k: &Keys, s: &mut Gd<Object>, now: &StringName, m: &Moving, delta: f64) -> StringName {
    let speed = m.speed();
    let vertical = f64::from(m.velocity.y);
    let number = |s: &Gd<Object>, name: &StringName| read::<f64>(s, name);
    let air_vertical = number(s, &k.air_vertical);

    // Air with no rise or fall in it was not a hop.
    let touching = (*now == k.jump || *now == k.fall) && air_vertical != 0.0 && m.grounded;
    let touched = number(s, &k.touch);
    let touch = if touching && speed > number(s, &k.move_speed) {
        touched + delta
    } else {
        0.0
    };
    if touch != touched {
        write(s, &k.touch, touch);
    }
    if touch > 0.0 && touch < HOP_TOUCH {
        return now.clone();
    }

    let was_on_floor: bool = read(s, &k.was_on_floor);
    let mut landing = number(s, &k.landing);
    let mut air_time = 0.0;
    if m.grounded {
        if !was_on_floor {
            let land_time = number(s, &k.land_time);
            if vertical.min(air_vertical) < -number(s, &k.land_threshold) && land_time > 0.0 {
                landing = land_time;
                write(s, &k.landing, landing);
            }
            write(s, &k.air_time, 0.0_f64);
            write(s, &k.air_vertical, 0.0_f64);
        }
    } else {
        air_time = number(s, &k.air_time) + delta;
        write(s, &k.air_time, air_time);
        write(s, &k.air_vertical, vertical);
    }
    if was_on_floor != m.grounded {
        write(s, &k.was_on_floor, m.grounded);
    }
    if landing > 0.0 {
        // Counted down before the test, so a long frame ends the landing in the same call.
        landing -= delta;
        let stride = number(s, &k.land_stride_speed);
        if landing > 0.0 && stride > 0.0 && m.grounded && speed >= stride {
            landing = 0.0;
        }
        write(s, &k.landing, landing);
        if landing > 0.0 {
            return k.land.clone();
        }
    }
    if !m.grounded {
        return if air_time < number(s, &k.air_grace) {
            now.clone()
        } else if vertical > number(s, &k.jump_speed) {
            k.jump.clone()
        } else {
            k.fall.clone()
        };
    }
    let was_moving = *now == k.walk || *now == k.run || *now == k.crouch_walk;
    let moves_at = if was_moving {
        &k.move_exit_speed
    } else {
        &k.move_speed
    };
    let moving = speed > number(s, moves_at);
    let runs_at = if *now == k.run {
        &k.run_exit_speed
    } else {
        &k.run_speed
    };
    let state = match (m.crouch > 0.5, moving) {
        (true, true) => &k.crouch_walk,
        (true, false) => &k.crouch_idle,
        (false, false) => &k.idle,
        (false, true) if speed > number(s, runs_at) => &k.run,
        (false, true) => &k.walk,
    };
    state.clone()
}

/// The set's clip for `state`. The script builds its table, and answers for a set of a class with its own rule.
fn wanted_clip(k: &Keys, set: &mut Gd<Object>, state: &StringName) -> Option<Gd<Object>> {
    let table = set.get(&k.by_id).try_to::<AnyDictionary>().ok();
    let clips = set
        .get(&k.clips)
        .try_to::<AnyArray>()
        .map_or(0, |c| c.len());
    let built = read::<bool>(set, &k.built);
    if let Some(table) = table.filter(|t| built && t.len() == clips && SETS.own(set) == 0) {
        let table = crate::any_dict::read(table);
        let of = |id: &StringName| table.get(id).and_then(|clip| super::object(&clip));
        return of(state).or_else(|| of(&read(set, &k.fallback)));
    }
    super::object(&set.call(&k.clip, &[state.to_variant()]))
}

fn advance_clip(k: &Keys, driver: &mut Gd<Node>, clip: &Gd<Object>, delta: f64) {
    let from: f64 = read(driver, &k.elapsed);
    let to = from + delta;
    write(driver, &k.elapsed, to);
    for event in events_between(k, clip, from, to) {
        driver.emit_signal(&k.clip_event, &[event.to_variant(), to.to_variant()]);
    }
    tell_sinks(k, driver, &k.advance_to, &clip.to_variant(), to);
}

/// `GSPlayerAnimClip.events_between`.
fn events_between(k: &Keys, clip: &Gd<Object>, from: f64, to: f64) -> Vec<StringName> {
    if CLIPS.own(clip) != 0 {
        let args = [from.to_variant(), to.to_variant()];
        let named = clip.clone().call("events_between", &args);
        let named = named.try_to::<PackedStringArray>().unwrap_or_default();
        return named.as_slice().iter().map(StringName::from).collect();
    }
    let steps: PackedFloat32Array = read(clip, &k.footsteps);
    let others = clip.get(&k.events).try_to::<AnyDictionary>().ok();
    let others = others.filter(|e| !e.is_empty());
    if to <= from || (steps.is_empty() && others.is_none()) {
        return Vec::new();
    }
    #[allow(clippy::cast_precision_loss)] // a count of frames
    let frames = read::<i64>(clip, &k.frames) as f64;
    let length = frames / (read::<f64>(clip, &k.fps) * read::<f64>(clip, &k.speed)).max(0.01);
    if length <= 0.0 {
        return Vec::new();
    }
    let loops: bool = read(clip, &k.loops);
    let crossed = |part: f64| {
        let moment = part * length;
        if !loops {
            return moment > from && moment <= to;
        }
        // Once a pass: places within the loop, allowing for the wrap.
        let (a, b) = (from.rem_euclid(length), to.rem_euclid(length));
        if b >= a {
            moment > a && moment <= b
        } else {
            moment > a || moment <= b
        }
    };
    let mut out: Vec<StringName> = steps
        .as_slice()
        .iter()
        .filter(|&&part| crossed(f64::from(part)))
        .map(|_| k.footstep.clone())
        .collect();
    for (name, part) in others.iter().flat_map(super::rows) {
        if super::number(&part).is_some_and(crossed) {
            out.push(StringName::from(&name.stringify()));
        }
    }
    out
}

/// The driver's children that play clips. A game that draws a clip adds one; a server has none.
fn sinks(driver: &Gd<Node>) -> Vec<Gd<Node>> {
    let children = driver.get_children();
    children
        .iter_shared()
        .filter(|child| child.has_method("advance_to") && child.has_method("is_ready_to_play"))
        .collect()
}

fn tell_sinks(k: &Keys, driver: &Gd<Node>, method: &StringName, clip: &Variant, elapsed: f64) {
    for mut sink in sinks(driver) {
        let ready = SINKS.own(&sink) == 0 || sink.call(&k.is_ready_to_play, &[]).booleanize();
        if ready {
            sink.call(method, &[clip.clone(), elapsed.to_variant()]);
        }
    }
}
