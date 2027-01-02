//! What a timer does when a turn crosses a line: starts, splits, finishes, stops and requests to the host.
use super::turn::GSSimTimerStateHost;
use super::turn::{RUN, TIMER, active, flag, set, take_back, whole};
use crate::game_frame::{float, num, obj};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Script;
use godot::prelude::*;
type Obj = Gd<Object>;

const RUN_SCRIPT: &str = "res://addons/gs_timer/core/gs_timer_run.gd";
const START: i64 = 0;
const END: i64 = 1;
const CHECKER: i64 = 20;

pub(super) const TIMER_TRY_START: u32 = 1 << 2;
pub(super) const TIMER_TRY_FINISH: u32 = 1 << 3;
pub(super) const TIMER_TRY_STAGE: u32 = 1 << 4;
const TIMER_STOP: u32 = 1 << 5;
pub(super) const TIMER_REQUEST_EFFECTS: u32 = 1 << 6;
const TIMER_PUBLIC_STOP: u32 = 1 << 7;
const TIMER_EXPECT_TELEPORT: u32 = 1 << 8;
const TIMER_START_REFUSAL: u32 = 1 << 9;
const TIMER_STYLE_ID: u32 = 1 << 10;
const RUN_FINISH: u32 = 1 << 5;
const RUN_STOP: u32 = 1 << 6;
const RUN_MARK_STAGE: u32 = 1 << 7;
const RUN_SPLIT_TIME: u32 = 1 << 8;

fn log(level: &str, message: &str, fields: &VarDictionary) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        log.call(
            level,
            &[
                "timer".to_variant(),
                message.to_variant(),
                fields.to_variant(),
            ],
        );
    }
}

fn tick_interval(timer: &Obj) -> f64 {
    1.0 / whole(timer, "tick_rate") as f64
}

/// The run's style, `normal` when the timer has none.
fn style_id(timer: &Obj) -> StringName {
    obj(timer, "style").map_or_else(
        || StringName::from("normal"),
        |style| style.get("id").to::<StringName>(),
    )
}

fn style_of(timer: &mut Obj) -> StringName {
    if TIMER.own(timer) & TIMER_STYLE_ID == 0 {
        style_id(timer)
    } else {
        timer.call("_style_id", &[]).to::<StringName>()
    }
}

/// A new run on the timer's track and style, idle.
fn make_run(timer: &mut Obj) -> Obj {
    let mut run = load::<Script>(RUN_SCRIPT).call("new", &[]).to::<Obj>();
    run.set("track", &timer.get("track"));
    set(&mut run, "style_id", style_of(timer));
    set(&mut run, "tick_interval", tick_interval(timer));
    run
}

/// The first zone of `kind` on `track`.
pub(super) fn first_zone(zones: &Obj, kind: i64, track: i64) -> Option<Obj> {
    zones
        .get("zones")
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|zone| zone.try_to::<Obj>().ok())
        .find(|zone| whole(zone, "kind") == kind && whole(zone, "track") == track)
}

fn signed_distance(zone: &Obj, point: Vector3) -> f64 {
    let from = zone.get("from").to::<Vector3>();
    if whole(zone, "shape") == 1 {
        return f64::from(point.distance_to(from)) - num(zone, "number");
    }
    let to = zone.get("to").to::<Vector3>();
    let half = (to - from) * 0.5;
    let offset = (point - (from + to) * 0.5).abs() - half;
    let outside = Vector3::new(offset.x.max(0.), offset.y.max(0.), offset.z.max(0.));
    f64::from(outside.length()) + f64::from(offset.x.max(offset.y.max(offset.z)).min(0.))
}

/// Where along the last tick's movement the player crossed the zone's boundary, 0..1.
///
/// Both ends strictly on one side is no crossing. A distance of exactly zero is the boundary, neither side.
fn crossing(zone: &Obj, sample: &Obj) -> f64 {
    let from = signed_distance(zone, sample.get("previous_position").to::<Vector3>());
    let to = signed_distance(zone, sample.get("position").to::<Vector3>());
    if (from > 0. && to > 0.) || (from < 0. && to < 0.) {
        return 0.;
    }
    let span = from - to;
    if span.abs() < 1e-9 {
        return 0.;
    }
    (from / span).clamp(0., 1.)
}

/// The crossing of the first zone of `kind` on the timer's track, 0 when the map has none.
fn line_crossing(timer: &Obj, kind: i64, sample: &Obj) -> f64 {
    obj(timer, "zones")
        .and_then(|zones| first_zone(&zones, kind, whole(timer, "track")))
        .map_or(0., |zone| crossing(&zone, sample))
}

fn horizontal(velocity: Vector3) -> f64 {
    f64::from(Vector2::new(velocity.x, velocity.z).length())
}

/// GDScript's `float()` of a start zone's own rule, else the style's.
fn rule(payload: Option<&AnyDictionary>, key: &str, style: &Obj, fallback: &str) -> f64 {
    match payload.and_then(|payload| payload.get(key)) {
        Some(value) if value.get_type() == VariantType::STRING => value
            .to::<GString>()
            .to_string()
            .trim()
            .parse()
            .unwrap_or(0.),
        Some(value) if value.get_type() == VariantType::BOOL => {
            f64::from(u8::from(value.booleanize()))
        }
        Some(value) => float(&value),
        None => num(style, fallback),
    }
}

/// Why leaving the start does not begin a run, or "" when it does. The style's rules, overridden by the start zone's
/// payload (`prespeed`, `no_vertical`, `ground_seconds`) and waived below the style's `start_rules_below`.
fn start_refusal(timer: &Obj, sample: &Obj) -> String {
    let Some(style) = obj(timer, "style") else {
        return String::new();
    };
    let payload = obj(timer, "_start_zone")
        .and_then(|zone| zone.get("payload").try_to::<AnyDictionary>().ok());
    let velocity = sample.get("velocity").to::<Vector3>();
    let speed = horizontal(velocity);
    let vertical = f64::from(velocity.y).abs();
    let below = num(&style, "start_rules_below");
    if speed <= below && vertical <= below {
        return String::new();
    }
    let cap = rule(payload.as_ref(), "prespeed", &style, "start_speed_cap");
    if cap > 0. && speed > cap {
        return format!("Too fast leaving the start: {speed:.1} m/s, the limit is {cap:.1}.");
    }
    let no_vertical = payload
        .as_ref()
        .and_then(|payload| payload.get("no_vertical"))
        .map_or_else(|| flag(&style, "refuse_vertical_start"), |v| v.booleanize());
    if no_vertical && vertical > 0.05 {
        return "Leave the start on the level, not moving up or down.".into();
    }
    let seconds = rule(
        payload.as_ref(),
        "ground_seconds",
        &style,
        "start_ground_seconds",
    );
    if seconds > 0. {
        let streak = if flag(sample, "grounded") {
            whole(timer, "_ground_ticks")
        } else {
            whole(timer, "_last_ground_streak")
        };
        if streak as f64 * tick_interval(timer) < seconds {
            return format!("Stand in the start for {seconds:.1} s before leaving it.");
        }
    }
    String::new()
}

pub(super) fn try_start(timer: &mut Obj, sample: &Obj) {
    if !flag(sample, "alive") {
        return;
    }
    let style = obj(timer, "style");
    if let Some(style) = &style
        && !flag(style, "allow_air_start")
        && !flag(sample, "grounded")
    {
        return;
    }
    let refused = if TIMER.own(timer) & TIMER_START_REFUSAL == 0 {
        start_refusal(timer, sample)
    } else {
        timer
            .call("_start_refusal", &[sample.to_variant()])
            .stringify()
            .to_string()
    };
    if !refused.is_empty() {
        timer.emit_signal("start_refused", &[refused.to_variant()]);
        return;
    }
    let fraction = line_crossing(timer, START, sample);
    let velocity = sample.get("velocity").to::<Vector3>();
    // A new run already has every counter at zero.
    let mut run = make_run(timer);
    let scale = style.map_or(1., |style| num(&style, "timescale"));
    set(&mut run, "time_scale", scale);
    set(&mut run, "status", 1i64);
    set(&mut run, "start_offset", fraction);
    set(&mut run, "start_speed", horizontal(velocity));
    set(&mut run, "start_speed_z", f64::from(velocity.y));
    set(timer, "run", run.clone());
    let started = whole(timer, "runs_started") + 1;
    set(timer, "runs_started", started);
    set(timer, "_pause_ticks", 0i64);
    log(
        "debug",
        "run started",
        &vdict! {
            "track" => &timer.get("track"),
            "style" => &run.get("style_id").stringify(),
            "offset" => fraction,
        },
    );
    let run = timer.get("run");
    timer.emit_signal("run_started", &[run]);
}

pub(super) fn try_finish(timer: &mut Obj, sample: &Obj) {
    let mut run = timer.get("run").to::<Obj>();
    if whole(&run, "status") != 1 {
        return;
    }
    // The part of this tick spent reaching the line. The finishing tick itself is never counted by `advance`.
    let fraction = line_crossing(timer, END, sample);
    if RUN.own(&run) & RUN_FINISH == 0 {
        set(&mut run, "end_offset", fraction);
        set(&mut run, "status", 3i64);
    } else {
        run.call("finish", &[fraction.to_variant()]);
    }
    let finished = whole(timer, "runs_finished") + 1;
    set(timer, "runs_finished", finished);
    let time = run.call("formatted_time", &[]);
    log(
        "info",
        "run finished",
        &vdict! {
            "track" => &timer.get("track"),
            "style" => &run.get("style_id").stringify(),
            "time" => &time,
        },
    );
    let run = timer.get("run");
    timer.emit_signal("run_finished", &[run]);
}

pub(super) fn try_stage(timer: &mut Obj, zone: &Obj, sample: &Obj, number: i64) {
    let mut run = timer.get("run").to::<Obj>();
    if whole(&run, "status") != 1 {
        return;
    }
    let own = RUN.own(&run);
    let splits = run.get("splits").to::<AnyDictionary>();
    if own & RUN_MARK_STAGE == 0 {
        if number <= 0 || splits.contains_key(&number.to_variant()) {
            return;
        }
        let split = whole(&run, "ticks") as f64 + crossing(zone, sample);
        splits
            .to_variant()
            .call("set", &[number.to_variant(), split.to_variant()]);
        let stage = whole(&run, "stage").max(number);
        set(&mut run, "stage", stage);
    } else {
        let fraction = crossing(zone, sample);
        if !run
            .call("mark_stage", &[number.to_variant(), fraction.to_variant()])
            .booleanize()
        {
            return;
        }
    }
    let seconds = if own & RUN_SPLIT_TIME == 0 {
        splits.get(&number.to_variant()).map_or(-1., |split| {
            ((float(&split) - num(&run, "start_offset"))
                * num(&run, "tick_interval")
                * num(&run, "time_scale"))
            .max(0.)
        })
    } else {
        float(&run.call("split_time", &[number.to_variant()]))
    };
    timer.emit_signal(
        "stage_reached",
        &[number.to_variant(), seconds.to_variant()],
    );
}

fn drop_run(timer: &mut Obj, reason: &StringName) {
    let mut stopped = timer.get("run").to::<Obj>();
    let run = make_run(timer);
    set(timer, "run", run);
    set(timer, "_pause_ticks", 0i64);
    if RUN.own(&stopped) & RUN_STOP == 0 {
        set(&mut stopped, "status", 0i64);
    } else {
        stopped.call("stop", &[]);
    }
    timer.emit_signal("run_stopped", &[stopped.to_variant(), reason.to_variant()]);
}

/// Ends the run in progress, through a subclass's `_stop` when it has one.
pub(super) fn abandon(timer: &mut Obj, reason: &StringName) {
    if TIMER.own(timer) & TIMER_STOP == 0 {
        drop_run(timer, reason);
    } else {
        timer.call("_stop", &[reason.to_variant()]);
    }
}

fn own_ticks(timer: &mut Obj) {
    if TIMER.own(timer) & 2 == 0 {
        take_back(timer, false);
    } else {
        timer.call("take_back", &[]);
    }
}

fn stop_if_active(timer: &mut Obj, reason: &StringName) {
    own_ticks(timer);
    if active(&timer.get("run").to::<Obj>()) {
        abandon(timer, reason);
    }
}

/// The public `stop`, through a subclass's own when it has one.
pub(super) fn stop(timer: &mut Obj, reason: &StringName) {
    if TIMER.own(timer) & TIMER_PUBLIC_STOP == 0 {
        stop_if_active(timer, reason);
    } else {
        timer.call("stop", &[reason.to_variant()]);
    }
}

fn expect_teleport(timer: &mut Obj, ticks: i64) {
    own_ticks(timer);
    let ticks = whole(timer, "_expect_teleport_ticks").max(ticks);
    set(timer, "_expect_teleport_ticks", ticks);
}

/// Asks the host to act on the zones entered this tick: once on entry, never every tick inside.
pub(super) fn request_effects(timer: &mut Obj) {
    // A copy: the host acts inside the signal, and a handler that rebinds the zones clears the array.
    let entered: Vec<Variant> = timer
        .get("_entered")
        .to::<AnyArray>()
        .iter_shared()
        .collect();
    for held in entered {
        let zone = held.to::<Obj>();
        if whole(&zone, "track") != whole(timer, "track") {
            continue;
        }
        let kind = whole(&zone, "kind");
        if kind == CHECKER {
            // Only a checker that was not validated sends anybody back, and only during a run.
            let mut run = timer.get("run").to::<Obj>();
            let number = num(&zone, "number") as i64;
            if !active(&run)
                || run
                    .get("validated")
                    .to::<AnyDictionary>()
                    .contains_key(&number.to_variant())
            {
                continue;
            }
            set(&mut run, "skipped", true);
        } else if !matches!(kind, 2 | 4 | 7 | 18) {
            continue;
        }
        if matches!(kind, 2 | 7 | CHECKER) {
            if TIMER.own(timer) & TIMER_EXPECT_TELEPORT == 0 {
                expect_teleport(timer, 2);
            } else {
                timer.call("expect_teleport", &[]);
            }
        }
        timer.emit_signal("effect_requested", &[held]);
    }
}

#[godot_api(secondary)]
impl GSSimTimerStateHost {
    /// Abandons any run in progress. Idempotent.
    #[func(gd_self)]
    fn stop(this: Gd<Self>, #[opt(default = "reset")] reason: StringName) {
        stop_if_active(&mut this.upcast(), &reason);
    }
    #[func(gd_self)]
    fn _stop(this: Gd<Self>, reason: StringName) {
        drop_run(&mut this.upcast(), &reason);
    }
    /// Declares that the host is about to move the player, so the move does not stop the run.
    #[func(gd_self)]
    fn expect_teleport(this: Gd<Self>, #[opt(default = 2)] ticks: i64) {
        expect_teleport(&mut this.upcast(), ticks);
    }
    /// Marks the run as helped by something the game considers disqualifying.
    #[func(gd_self)]
    fn taint(this: Gd<Self>) {
        let mut run = this.upcast::<Object>().get("run").to::<Obj>();
        if active(&run) {
            set(&mut run, "tainted", true);
        }
    }
    #[func(gd_self)]
    fn _style_id(this: Gd<Self>) -> StringName {
        style_id(&this.upcast())
    }
    #[func(gd_self)]
    fn _start_refusal(this: Gd<Self>, sample: Obj) -> GString {
        GString::from(&start_refusal(&this.upcast(), &sample))
    }
    #[func(gd_self)]
    fn _try_start(this: Gd<Self>, sample: Obj) {
        try_start(&mut this.upcast(), &sample);
    }
    #[func(gd_self)]
    fn _try_finish(this: Gd<Self>, sample: Obj) {
        try_finish(&mut this.upcast(), &sample);
    }
    #[func(gd_self)]
    fn _try_stage(this: Gd<Self>, zone: Obj, sample: Obj, number: i64) {
        try_stage(&mut this.upcast(), &zone, &sample, number);
    }
    #[func(gd_self)]
    fn _request_effects(this: Gd<Self>) {
        request_effects(&mut this.upcast());
    }
}
