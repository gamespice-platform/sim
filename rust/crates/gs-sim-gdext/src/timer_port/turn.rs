//! Individual timer turns, including the transitions that leave the quiet batch.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::manager::{GSSimTimerManagerNode, fed_result};
use super::transition;
use super::{CALLER_FLAGS, GSSimRunBook, GSSimRunFeed};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use crate::zones::GSSimZoneIndex;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::RefCounted;
use godot::prelude::*;
type Obj = Gd<Object>;
pub(super) static TIMER: Stock = Stock::new(
    "gs_timer.gd",
    &[
        "tick",
        "take_back",
        "_try_start",
        "_try_finish",
        "_try_stage",
        "_stop",
        "_request_effects",
        "stop",
        "expect_teleport",
        "_start_refusal",
        "_style_id",
    ],
);
pub(super) static RUN: Stock = Stock::new(
    "gs_timer_run.gd",
    &[
        "advance",
        "release",
        "time",
        "is_active",
        "is_running",
        "finish",
        "stop",
        "mark_stage",
        "split_time",
    ],
);
static INDEX: Stock = Stock::new("gs_timer_zone_index.gd", &["zones_at"]);
static RECORDER: Stock = Stock::new(
    "gs_timer_replay_recorder.gd",
    &["feed", "note_fed", "take_trail_done"],
);
pub(super) fn whole(o: &Obj, key: &str) -> i64 {
    o.get(key).to::<i64>()
}
pub(super) fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
pub(super) fn set(o: &mut Obj, key: &str, value: impl ToGodot) {
    o.set(key, &value.to_variant());
}
pub(super) fn active(run: &Obj) -> bool {
    matches!(whole(run, "status"), 1 | 2)
}
fn time(run: &Obj) -> f64 {
    ((whole(run, "ticks") as f64 - num(run, "start_offset") + num(run, "end_offset"))
        * num(run, "tick_interval")
        * num(run, "time_scale"))
    .max(0.)
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimTimerRunHost {
    base: Base<RefCounted>,
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimTimerStateHost {
    base: Base<RefCounted>,
}

fn release(run: &mut Obj) {
    let Ok(mut book) = run.get("_book").try_to::<Gd<GSSimRunBook>>() else {
        return;
    };
    run.set("_book", &Variant::nil());
    let slot = whole(run, "_slot");
    let counts = book.bind().counts(slot);
    let speeds = book.bind().speeds(slot);
    book.bind_mut().detach(slot);
    set(run, "ticks", counts.as_slice()[0]);
    set(run, "paused_ticks", counts.as_slice()[1]);
    set(run, "max_speed", speeds.as_slice()[0]);
    set(run, "_speed_sum", speeds.as_slice()[1]);
}
fn advance(run: &mut Obj, speed: f64) {
    match whole(run, "status") {
        2 => {
            let ticks = whole(run, "paused_ticks") + 1;
            set(run, "paused_ticks", ticks);
        }
        1 => {
            let ticks = whole(run, "ticks") + 1;
            let max_speed = num(run, "max_speed").max(speed);
            let sum = num(run, "_speed_sum") + speed;
            set(run, "ticks", ticks);
            set(run, "max_speed", max_speed);
            set(run, "_speed_sum", sum);
        }
        _ => {}
    }
}
#[godot_api]
impl GSSimTimerRunHost {
    #[func(gd_self)]
    fn release(this: Gd<Self>) {
        release(&mut this.upcast());
    }
    #[func(gd_self)]
    fn advance(this: Gd<Self>, speed: f64) {
        advance(&mut this.upcast(), speed);
    }
    #[func(gd_self)]
    fn time(this: Gd<Self>) -> f64 {
        time(&this.upcast())
    }
    #[func(gd_self)]
    fn is_running(this: Gd<Self>) -> bool {
        whole(&this.upcast(), "status") == 1
    }
    #[func(gd_self)]
    fn is_active(this: Gd<Self>) -> bool {
        active(&this.upcast())
    }
    #[func(gd_self)]
    fn average_speed(this: Gd<Self>) -> f64 {
        let run = this.upcast::<Object>();
        let ticks = whole(&run, "ticks");
        if ticks > 0 {
            num(&run, "_speed_sum") / ticks as f64
        } else {
            0.
        }
    }
}

pub(super) fn take_back(timer: &mut Obj, ticking: bool) {
    let Ok(mut book) = timer.get("_book").try_to::<Gd<GSSimRunBook>>() else {
        return;
    };
    timer.set("_book", &Variant::nil());
    let mut run = timer.get("run").to::<Obj>();
    if RUN.own(&run) & 2 == 0 {
        release(&mut run);
    } else {
        run.call("release", &[]);
    }
    let slot = whole(timer, "_book_slot");
    let counts = book.bind().counts(slot);
    book.bind_mut().detach(slot);
    let counts = counts.as_slice();
    for (key, count) in [
        "_pause_ticks",
        "_ground_ticks",
        "_last_ground_streak",
        "_expect_teleport_ticks",
        "ticks_processed",
    ]
    .into_iter()
    .zip(&counts[2..7])
    {
        set(timer, key, *count);
    }
    if counts[6] == whole(timer, "_book_from") {
        return;
    }
    let motion = book.bind().motion(slot);
    let mut sample = timer.get("_book_sample").to::<Obj>();
    set(&mut sample, "previous_position", motion.as_slice()[0]);
    if ticking {
        return;
    }
    set(&mut sample, "position", motion.as_slice()[0]);
    set(&mut sample, "velocity", motion.as_slice()[1]);
    set(&mut sample, "grounded", counts[7] != 0);
    set(&mut sample, "alive", counts[8] != 0);
    set(&mut sample, "buttons", counts[9]);
}

fn zones(index: &mut Obj, point: Vector3, found: &mut AnyArray) {
    found.clear();
    if index.get("zone_set").is_nil() {
        return;
    }
    if INDEX.own(index) == 0
        && let Ok(native) = index.get("_native").try_to::<Gd<GSSimZoneIndex>>()
    {
        let rows = index.get("_rows").to::<AnyArray>();
        let held = native.bind().zones_at(point);
        let target = found.to_variant();
        for &i in held.as_slice() {
            target.call("append", &[rows.at(i as usize)]);
        }
    } else {
        index.call("zones_at", &[point.to_variant(), found.to_variant()]);
    }
}

fn membership(timer: &mut Obj, found: &AnyArray) {
    let mut now = timer.get("_inside_next").to::<AnyDictionary>();
    let inside = timer.get("_inside").to::<AnyDictionary>();
    let mut entered = timer.get("_entered").to::<AnyArray>();
    now.clear();
    entered.clear();
    let next = now.to_variant();
    for zone in found.iter_shared() {
        let id = zone.to::<Obj>().get("id");
        next.call("set", &[id.clone(), zone.clone()]);
        if !inside.contains_key(&id) {
            entered
                .to_variant()
                .call("append", std::slice::from_ref(&zone));
            timer.emit_signal("zone_entered", &[zone]);
        }
    }
    for (id, zone) in inside.iter_shared() {
        if !now.contains_key(&id) {
            timer.emit_signal("zone_exited", &[zone]);
        }
    }
    timer.set("_inside_next", &inside.to_variant());
    timer.set("_inside", &now.to_variant());

    let mut effects = timer.get("_effects_next").to::<AnyDictionary>();
    effects.clear();
    let next = effects.to_variant();
    for zone in found.iter_shared() {
        let kind = whole(&zone.to::<Obj>(), "kind");
        if matches!(kind, 5 | 6 | 9 | 10 | 11 | 13 | 14 | 15 | 16) {
            next.call("set", &[kind.to_variant(), zone]);
        }
    }
    if next != timer.get("_effects") {
        timer.set("_effects", &next.call("duplicate", &[]));
        timer.emit_signal("effects_changed", &[]);
    }
}
fn stop(timer: &mut Obj, reason: &str) {
    transition::abandon(timer, &StringName::from(reason));
}
fn guard(timer: &mut Obj, sample: &Obj) {
    let streak = whole(timer, "_ground_ticks");
    if flag(sample, "grounded") {
        set(timer, "_ground_ticks", streak + 1);
    } else {
        if streak > 0 {
            set(timer, "_last_ground_streak", streak);
        }
        set(timer, "_ground_ticks", 0i64);
    }
    let expected = whole(timer, "_expect_teleport_ticks");
    if active(&timer.get("run").to::<Obj>()) {
        let limit = num(timer, "teleport_stop_distance");
        if flag(sample, "noclip") {
            stop(timer, "noclip");
        } else if limit > 0.
            && expected <= 0
            && f64::from(
                sample
                    .get("position")
                    .to::<Vector3>()
                    .distance_to(sample.get("previous_position").to::<Vector3>()),
            ) > limit
        {
            stop(timer, "teleport");
        }
    }
    if expected > 0 {
        set(timer, "_expect_teleport_ticks", expected - 1);
    }
}

fn turn(timer: &mut Obj, mut sample: Obj) {
    if TIMER.own(timer) & 2 == 0 {
        take_back(timer, true);
    } else {
        timer.call("take_back", &[true.to_variant()]);
    }
    let ticks = whole(timer, "ticks_processed") + 1;
    set(timer, "ticks_processed", ticks);
    let Some(mut index) = obj(timer, "index") else {
        return;
    };
    let position = sample.get("position").to::<Vector3>();
    let mut found = timer.get("_found").to::<AnyArray>();
    zones(&mut index, position, &mut found);
    membership(timer, &found);
    guard(timer, &sample);
    if !flag(&sample, "alive") {
        if active(&timer.get("run").to::<Obj>()) {
            stop(timer, "death");
        }
        set(timer, "_was_in_start", false);
        set(&mut sample, "previous_position", position);
        return;
    }
    let mut start = false;
    for zone in found.iter_shared() {
        let zone = zone.to::<Obj>();
        if whole(&zone, "track") != whole(timer, "track") {
            continue;
        }
        match whole(&zone, "kind") {
            0 => {
                set(timer, "_start_zone", zone);
                start = true;
            }
            1 => {
                if TIMER.own(timer) & transition::TIMER_TRY_FINISH == 0 {
                    transition::try_finish(timer, &sample);
                } else {
                    timer.call("_try_finish", &[sample.to_variant()]);
                }
            }
            12 => {
                let number = num(&zone, "number") as i64;
                if TIMER.own(timer) & transition::TIMER_TRY_STAGE == 0 {
                    transition::try_stage(timer, &zone, &sample, number);
                } else {
                    timer.call(
                        "_try_stage",
                        &[zone.to_variant(), sample.to_variant(), number.to_variant()],
                    );
                }
            }
            3 if active(&timer.get("run").to::<Obj>()) => stop(timer, "zone"),
            19 => {
                let run = timer.get("run").to::<Obj>();
                if active(&run) {
                    run.get("validated").call(
                        "set",
                        &[
                            (num(&zone, "number") as i64).to_variant(),
                            true.to_variant(),
                        ],
                    );
                }
            }
            _ => {}
        }
    }
    if start && active(&timer.get("run").to::<Obj>()) {
        stop(timer, "reset");
    }
    if flag(timer, "_was_in_start") && !start {
        if TIMER.own(timer) & transition::TIMER_TRY_START == 0 {
            transition::try_start(timer, &sample);
        } else {
            timer.call("_try_start", &[sample.to_variant()]);
        }
    }
    set(timer, "_was_in_start", start);
    if whole(&timer.get("run").to::<Obj>(), "status") == 2 {
        let pause = whole(timer, "_pause_ticks") + 1;
        set(timer, "_pause_ticks", pause);
        if let Some(style) = obj(timer, "style") {
            let limit = num(&style, "maximum_pause");
            if limit > 0. && pause as f64 * (1. / whole(timer, "tick_rate") as f64) > limit {
                stop(timer, "pause_expired");
            }
        }
    }
    let mut run = timer.get("run").to::<Obj>();
    let speed = f64::from(sample.get("velocity").to::<Vector3>().length());
    if RUN.own(&run) & 1 == 0 {
        advance(&mut run, speed);
    } else {
        run.call("advance", &[speed.to_variant()]);
    }
    set(&mut sample, "previous_position", position);
    if TIMER.own(timer) & transition::TIMER_REQUEST_EFFECTS == 0 {
        transition::request_effects(timer);
    } else {
        timer.call("_request_effects", &[]);
    }
}
#[godot_api]
impl GSSimTimerStateHost {
    #[func(gd_self)]
    fn take_back(this: Gd<Self>, #[opt(default = false)] ticking: bool) {
        take_back(&mut this.upcast(), ticking);
    }
    #[func(gd_self)]
    fn tick(this: Gd<Self>, sample: Obj) {
        turn(&mut this.upcast(), sample);
    }
}

/// The spawn of `track`, else the main track's, else none.
fn spawn_zone(manager: &Obj, track: i64) -> Option<Obj> {
    let zones = obj(manager, "zones")?;
    transition::first_zone(&zones, 8, track).or_else(|| {
        (track != 0)
            .then(|| transition::first_zone(&zones, 8, 0))
            .flatten()
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn tick_player(
    manager: &mut Obj,
    id: StringName,
    position: Vector3,
    velocity: Vector3,
    grounded: bool,
    alive: bool,
    yaw: f64,
    pitch: f64,
    buttons: i64,
    replay_flags: i64,
) {
    let Some(player) = manager
        .get("_players")
        .to::<AnyDictionary>()
        .get(&id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    let mut sample = player.get("sample").to::<Obj>();
    set(&mut sample, "position", position);
    set(&mut sample, "velocity", velocity);
    set(&mut sample, "grounded", grounded);
    set(&mut sample, "alive", alive);
    set(&mut sample, "buttons", buttons);
    let mut timer = player.get("timer").to::<Obj>();
    if TIMER.extends(&timer) && TIMER.own(&timer) & 1 == 0 {
        turn(&mut timer, sample);
    } else {
        timer.call("tick", &[sample.to_variant()]);
    }
    if flag(&player, "auto_restart")
        && let Some(mut store) = obj(manager, "store")
        && let Some(zones) = obj(manager, "zones")
    {
        let run = timer.get("run").to::<Obj>();
        if whole(&run, "status") == 1 {
            let best = store.call(
                "peek_best",
                &[
                    zones.get("map_id"),
                    timer.get("track"),
                    run.get("style_id"),
                    id.to_variant(),
                ],
            );
            if let Ok(best) = best.try_to::<Obj>()
                && time(&run) > num(&best, "time")
            {
                let reason = StringName::from("auto_restart");
                transition::stop(&mut timer, &reason);
                let spawn = spawn_zone(manager, whole(&timer, "track")).to_variant();
                manager.emit_signal(
                    "teleport_requested",
                    &[id.to_variant(), spawn, reason.to_variant()],
                );
            }
        }
    }
    if !flag(manager, "record_replays") {
        return;
    }
    let flags = (replay_flags & CALLER_FLAGS) | (i64::from(grounded) * gs_sim_runs::FLAG_GROUNDED);
    let mut recorder = player.get("recorder").to::<Obj>();
    let done = if RECORDER.extends(&recorder)
        && RECORDER.own(&recorder) == 0
        && let Ok(feed) = recorder.get("_feed").try_to::<Gd<GSSimRunFeed>>()
    {
        let flags = feed.bind().feed(position, yaw, pitch, flags, buttons);
        fed_result(&mut recorder, flags)
    } else {
        recorder.call(
            "feed",
            &[
                position.to_variant(),
                yaw.to_variant(),
                pitch.to_variant(),
                flags.to_variant(),
                buttons.to_variant(),
            ],
        );
        recorder.call("take_trail_done", &[]).booleanize()
    };
    // The file itself is written once per kept run, when its run-out ends.
    if done && !player.get("pending_replay_record").is_nil() {
        manager.call("write_pending_replay", &[player.to_variant()]);
    }
}

#[godot_api(secondary)]
impl GSSimTimerManagerNode {
    #[func(gd_self)]
    fn _spawn_zone(this: Gd<Self>, track: i64) -> Option<Obj> {
        spawn_zone(&this.upcast(), track)
    }
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn tick_player(
        this: Gd<Self>,
        id: StringName,
        position: Vector3,
        velocity: Vector3,
        grounded: bool,
        #[opt(default = true)] alive: bool,
        #[opt(default = 0.0)] yaw: f64,
        #[opt(default = 0.0)] pitch: f64,
        #[opt(default = 0)] buttons: i64,
        #[opt(default = 0)] replay_flags: i64,
    ) {
        tick_player(
            &mut this.upcast(),
            id,
            position,
            velocity,
            grounded,
            alive,
            yaw,
            pitch,
            buttons,
            replay_flags,
        );
    }
}
