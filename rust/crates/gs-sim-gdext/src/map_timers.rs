//! Dated map clocks. Timers, round clocks and beats use the same ordered queue,
//! with generation numbers invalidating a scheduled input when a clock changes.

use crate::map_io::GSSimMapIo;
use godot::prelude::*;

use crate::map_entities::{event, output, report};
use crate::map_movers::{flag, number, whole};
use crate::map_queue::{schedule, ticks_for};
use crate::stock::Stock;

type Obj = Gd<Object>;

static TIMER: Stock = Stock::new(
    "gs_map_timer.gd",
    &[
        "_input",
        "_enabled_changed",
        "_arm",
        "_beat",
        "_beat_once",
        "_interval",
    ],
);
static ROUND: Stock = Stock::new(
    "gs_map_round_timer.gd",
    &[
        "_input",
        "_enabled_changed",
        "_run",
        "_first",
        "_round",
        "_end",
        "_ticks_left",
        "_phase_is_timed",
        "_report",
        "_tell",
        "_clock_state",
        "_add",
        "again",
        "seconds_left",
    ],
);
static BEAT: Stock = Stock::new("gs_map_beats.gd", &["_input", "_enabled_changed", "_arm"]);
static IO: Stock = Stock::new("gs_map_io.gd", &["stream_for", "schedule_self"]);
static STREAM: Stock = Stock::new(
    "gs_random_stream.gd",
    &["next_range_f", "next_unit", "range_f_at"],
);
const SETUP: i64 = 1;
const ROUND_PHASE: i64 = 2;
const DONE: i64 = 3;
const MARKS: [(i64, &str); 12] = [
    (300, "On5MinRemain"),
    (240, "On4MinRemain"),
    (180, "On3MinRemain"),
    (120, "On2MinRemain"),
    (60, "On1MinRemain"),
    (30, "On30SecRemain"),
    (10, "On10SecRemain"),
    (5, "On5SecRemain"),
    (4, "On4SecRemain"),
    (3, "On3SecRemain"),
    (2, "On2SecRemain"),
    (1, "On1SecRemain"),
];

fn generation(node: &mut Obj) -> i64 {
    let next = whole(node, "_gen") + 1;
    node.set("_gen", &next.to_variant());
    next
}

fn queue(io: &mut Obj, node: &Obj, input: &str, param: GString, delay: f64) {
    if IO.own(io) & 2 != 0 {
        io.call("schedule_self", vslice![*node, input, param, delay]);
    } else {
        schedule(io, node.clone(), input.into(), param, delay);
    }
}

fn fire(io: &mut Obj, node: &Obj, name: &str, actor: Variant) {
    output(io, node, name, actor, GString::new());
}

fn interval(io: &mut Obj, node: &Obj) -> f64 {
    if !flag(node, "_random") {
        return number(node, "_refire");
    }
    let a = number(node, "_lo");
    let b = number(node, "_hi");
    let (lo, hi) = (a.min(b), a.max(b));
    let mut stream = stream(io, node);
    if STREAM.own(&stream) != 0 {
        return stream
            .call("next_range_f", vslice![lo, hi])
            .try_to()
            .unwrap_or(lo);
    }
    lo + crate::random::next_unit(&mut stream) * (hi - lo)
}

fn arm(io: &mut Obj, node: &mut Obj) {
    let generation = generation(node);
    node.set("_armed", &true.to_variant());
    let delay = interval(io, node).max(1.0 / number(io, "rate"));
    queue(
        io,
        node,
        "__timer",
        GString::from(&generation.to_string()),
        delay,
    );
}

fn timer(io: &mut Obj, node: &mut Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    match name {
        "__timer" | "firetimer" => {
            if name == "__timer"
                && (!flag(node, "enabled")
                    || !flag(node, "_armed")
                    || param.to_string() != whole(node, "_gen").to_string())
            {
                return true;
            }
            let high = flag(node, "_high");
            fire(io, node, "OnTimer", actor.clone());
            fire(
                io,
                node,
                if high { "OnTimerHigh" } else { "OnTimerLow" },
                actor.clone(),
            );
            node.set("_high", &(!high).to_variant());
            if name == "__timer" && flag(node, "enabled") && flag(node, "_armed") {
                arm(io, node);
            }
        }
        "refiretime" => node.set("_refire", &param.to_float().to_variant()),
        "lowerrandombound" => node.set("_lo", &param.to_float().to_variant()),
        "upperrandombound" => node.set("_hi", &param.to_float().to_variant()),
        "resettimer" => {
            if flag(node, "enabled") {
                arm(io, node);
            }
        }
        _ => return false,
    }
    true
}

fn beats(io: &mut Obj, node: &mut Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    match name {
        "__beat" => {
            let bpm = number(node, "_bpm");
            if !flag(node, "enabled")
                || param.to_string() != whole(node, "_gen").to_string()
                || bpm <= 0.0
            {
                return true;
            }
            let count = whole(node, "_count") + 1;
            node.set("_count", &count.to_variant());
            let per = whole(node, "beats_per_bar").max(1);
            let in_bar = (count - 1) % per;
            event(
                io,
                "beat",
                vdict! {"entity" => &node.get("index"),"beat" => count,"bar" => (count-1)/per,
                "in_bar" => in_bar,"downbeat" => in_bar==0,"bpm" => bpm},
            );
            output(
                io,
                node,
                "OnBeat",
                actor.clone(),
                GString::from(&count.to_string()),
            );
            queue(
                io,
                node,
                "__beat",
                GString::from(&whole(node, "_gen").to_string()),
                60.0 / bpm,
            );
        }
        "setbpm" | "start" => {
            if name == "setbpm" {
                node.set("_bpm", &param.to_float().clamp(0.0, 600.0).to_variant());
            }
            arm_beat(io, node);
        }
        "stop" => {
            generation(node);
        }
        _ => return false,
    }
    true
}

fn arm_beat(io: &mut Obj, node: &mut Obj) {
    let generation_id = generation(node);
    node.set("_count", &0i64.to_variant());
    let bpm = number(node, "_bpm");
    if flag(node, "enabled") && bpm > 0.0 {
        queue(
            io,
            node,
            "__beat",
            GString::from(&generation_id.to_string()),
            60.0 / bpm,
        );
    }
}

fn timed(node: &Obj) -> bool {
    whole(node, "ends") >= 0 && matches!(whole(node, "phase"), SETUP | ROUND_PHASE)
}

fn left(io: &Obj, node: &Obj) -> i64 {
    if flag(node, "paused") {
        whole(node, "_left")
    } else {
        (whole(node, "ends") - whole(io, "now")).max(0)
    }
}

fn seconds_left(io: &Obj, node: &Obj) -> f64 {
    if timed(node) {
        left(io, node) as f64 / number(io, "rate")
    } else {
        -1.0
    }
}

fn tell(io: &mut Obj, node: &Obj) {
    let data = vdict! {"entity" => &node.get("index"),"phase" => &node.get("phase"),"ends" => &node.get("ends"),"left" => seconds_left(io,node)};
    event(io, "round_phase", data);
}

fn clock_state(node: &Obj) -> VarArray {
    let left = if flag(node, "paused") {
        whole(node, "_left")
    } else {
        -1
    };
    varray![&node.get("phase"), &node.get("ends"), left]
}

fn announce(io: &mut Obj, node: &Obj) {
    report(io, node, "clock", clock_state(node).to_variant());
    tell(io, node);
}

fn run(io: &mut Obj, node: &mut Obj, seconds: f64) {
    let generation_id = generation(node);
    if seconds <= 0.0 {
        node.set("ends", &(-1i64).to_variant());
        announce(io, node);
        return;
    }
    let ticks = ticks_for(io, seconds);
    node.set("ends", &(whole(io, "now") + ticks).to_variant());
    node.set("_left", &ticks.to_variant());
    if flag(node, "paused") && (flag(node, "_clock") || whole(node, "phase") == ROUND_PHASE) {
        announce(io, node);
        return;
    }
    node.set("paused", &false.to_variant());
    for (mark, _) in MARKS {
        if (mark as f64) < seconds {
            queue(
                io,
                node,
                "__mark",
                GString::from(&format!("{generation_id}:{mark}")),
                seconds - mark as f64,
            );
        }
    }
    queue(
        io,
        node,
        "__end",
        GString::from(&generation_id.to_string()),
        seconds,
    );
    announce(io, node);
}

fn round(io: &mut Obj, node: &mut Obj) {
    node.set("phase", &ROUND_PHASE.to_variant());
    let length = if flag(node, "_clock") {
        number(node, "length")
    } else {
        0.0
    };
    run(io, node, length);
    fire(io, node, "OnRoundStart", Variant::nil());
}

fn first(io: &mut Obj, node: &mut Obj) {
    let length = number(node, "setup_length");
    let given = number(node, "_setup_as");
    let setup = if length > 0.0 && given >= 0.0 {
        given
    } else {
        length
    };
    if setup > 0.0 {
        node.set("phase", &SETUP.to_variant());
        run(io, node, setup);
        fire(io, node, "OnSetupStart", Variant::nil());
        return;
    }
    if length > 0.0 {
        fire(io, node, "OnSetupFinished", Variant::nil());
    }
    round(io, node);
}

fn end(io: &mut Obj, node: &mut Obj) {
    if whole(node, "phase") == SETUP {
        fire(io, node, "OnSetupFinished", Variant::nil());
        round(io, node);
        return;
    }
    node.set("phase", &DONE.to_variant());
    node.set("ends", &(-1i64).to_variant());
    generation(node);
    fire(io, node, "OnFinished", Variant::nil());
    announce(io, node);
}

fn add(io: &mut Obj, node: &mut Obj, seconds: f64) {
    if !timed(node) {
        return;
    }
    let max = number(node, "max_length");
    let mut to = seconds_left(io, node) + seconds;
    if max > 0.0 {
        to = to.min(max);
    }
    let min = 1.0 / number(io, "rate");
    run(io, node, to.max(min));
}

fn resume(io: &mut Obj, node: &mut Obj) {
    node.set("paused", &false.to_variant());
    if timed(node) {
        let seconds = number(node, "_left") / number(io, "rate");
        run(io, node, seconds);
    }
}

fn round_input(io: &mut Obj, node: &mut Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    match name {
        "__mark" => {
            let text = param.to_string();
            if let Some((generation_id, mark)) = text.split_once(':')
                && GString::from(generation_id).to_int() == whole(node, "_gen")
                && let Some((_, key)) = MARKS
                    .iter()
                    .find(|(at, _)| *at == GString::from(mark).to_int())
            {
                fire(io, node, key, actor.clone());
            }
        }
        "__end" => {
            if param.to_int() == whole(node, "_gen") {
                end(io, node);
            }
        }
        "pause" => {
            if !flag(node, "paused") {
                let left_value = left(io, node).to_variant();
                node.set("_left", &left_value);
                node.set("paused", &true.to_variant());
                generation(node);
                announce(io, node);
            }
        }
        "resume" => {
            if flag(node, "paused") {
                resume(io, node);
            }
        }
        "settime" => {
            if timed(node) {
                run(io, node, param.to_float().max(0.0));
            }
        }
        "addtime" => add(io, node, param.to_float()),
        "addteamtime" => {
            let text = param.to_string();
            let mut words = text.split_whitespace();
            if let (Some(_), Some(seconds), None) = (words.next(), words.next(), words.next()) {
                add(io, node, GString::from(seconds).to_float());
            }
        }
        "setmaxtime" => node.set("max_length", &param.to_float().max(0.0).to_variant()),
        "setsetuptime" => {
            let length = param.to_float().max(0.0);
            node.set("setup_length", &length.to_variant());
            if whole(node, "phase") == SETUP && length > 0.0 {
                run(io, node, length);
            }
        }
        "restart" => {
            if flag(node, "_begun") {
                first(io, node);
            }
        }
        "autocountdown" | "showinhud" => {}
        _ => return false,
    }
    true
}

pub(crate) fn input(
    io: &mut Obj,
    node: &mut Obj,
    name: &str,
    param: &GString,
    actor: &Variant,
) -> Option<bool> {
    if TIMER.extends(node) && TIMER.own(node) == 0 {
        Some(timer(io, node, name, param, actor))
    } else if ROUND.extends(node) && ROUND.own(node) == 0 {
        Some(round_input(io, node, name, param, actor))
    } else if BEAT.extends(node) && BEAT.own(node) == 0 {
        Some(beats(io, node, name, param, actor))
    } else {
        None
    }
}

pub(crate) fn enabled(io: &mut Obj, node: &mut Obj, on: bool) -> bool {
    if TIMER.extends(node) && TIMER.own(node) == 0 {
        if on {
            arm(io, node);
        } else {
            generation(node);
            node.set("_armed", &false.to_variant());
        }
    } else if ROUND.extends(node) && ROUND.own(node) == 0 {
        if flag(io, "authoritative") && flag(node, "_begun") {
            if !on {
                let left_now = left(io, node).to_variant();
                node.set("_left", &left_now);
                generation(node);
            } else if whole(node, "phase") == 0 {
                node.set("paused", &false.to_variant());
                first(io, node);
            } else {
                resume(io, node);
            }
        }
    } else if BEAT.extends(node) && BEAT.own(node) == 0 {
        if on {
            arm_beat(io, node);
        } else {
            generation(node);
        }
    } else {
        return false;
    }
    true
}

#[godot_api(secondary)]
impl GSSimMapIo {
    #[func]
    fn timer_input(
        &self,
        mut io: Obj,
        mut node: Obj,
        name: GString,
        param: GString,
        actor: Variant,
    ) -> bool {
        crate::calls::hit("GSSimMapIo.timer_input");
        if TIMER.extends(&node) {
            timer(&mut io, &mut node, &name.to_string(), &param, &actor)
        } else if BEAT.extends(&node) {
            beats(&mut io, &mut node, &name.to_string(), &param, &actor)
        } else {
            round_input(&mut io, &mut node, &name.to_string(), &param, &actor)
        }
    }

    #[func]
    fn timer_enabled(&self, mut io: Obj, mut node: Obj, on: bool) {
        crate::calls::hit("GSSimMapIo.timer_enabled");
        enabled(&mut io, &mut node, on);
    }

    #[func]
    fn arm_timer(&self, mut io: Obj, mut node: Obj) {
        crate::calls::hit("GSSimMapIo.arm_timer");
        if BEAT.extends(&node) {
            arm_beat(&mut io, &mut node);
        } else {
            arm(&mut io, &mut node);
        }
    }

    #[func]
    fn round_begin(&self, mut io: Obj, mut node: Obj, setup: f64, clock: bool, all: bool) {
        crate::calls::hit("GSSimMapIo.round_begin");
        node.set("_begun", &true.to_variant());
        node.set("_setup_as", &setup.to_variant());
        node.set("_clock", &clock.to_variant());
        if flag(&node, "enabled") {
            first(&mut io, &mut node);
        } else if all {
            fire(&mut io, &node, "OnSetupFinished", Variant::nil());
            fire(&mut io, &node, "OnRoundStart", Variant::nil());
        }
    }

    #[func]
    fn round_again(&self, mut io: Obj, mut node: Obj) {
        crate::calls::hit("GSSimMapIo.round_again");
        if flag(&node, "_begun") {
            first(&mut io, &mut node);
        }
    }

    #[func]
    fn round_left(&self, io: Obj, node: Obj) -> f64 {
        crate::calls::hit("GSSimMapIo.round_left");
        seconds_left(&io, &node)
    }

    #[func]
    fn round_tell(&self, mut io: Obj, node: Obj) {
        crate::calls::hit("GSSimMapIo.round_tell");
        tell(&mut io, &node);
    }
}

pub(crate) fn stream(io: &mut Obj, node: &Obj) -> Obj {
    if IO.own(io) & 1 != 0 {
        return io.call("stream_for", &[node.to_variant()]).to();
    }
    let mut streams = io.get("_streams").to::<VarDictionary>();
    let index = whole(node, "index");
    if let Some(stream) = streams.get(index) {
        return stream.to();
    }
    let mut script = io.get("_stream_type").to::<Obj>();
    let mut stream = script.call("new", &[]).to::<Obj>();
    let name = format!("io{index}");
    let seed = crate::random::mix(whole(io, "rng_seed") as u64);
    stream.set(
        "_key",
        &(crate::random::child(seed, &name) as i64).to_variant(),
    );
    stream.set("_name", &StringName::from(name.as_str()).to_variant());
    streams.set(index, &stream);
    stream
}
