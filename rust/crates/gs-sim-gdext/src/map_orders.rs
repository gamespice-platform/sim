//! Mover orders and their dated arrivals. The clock uses the same travel rules for
//! a changing target as the sweep and the model, including reversals between ticks.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

use crate::map_movers::{flag, motion, number, whole};
use crate::map_queue::{fire, resolve, schedule};
use crate::stock::Stock;

type Obj = Gd<Object>;

static MOVER: Stock = Stock::new(
    "gs_map_mover_node.gd",
    &[
        "accept",
        "_input",
        "_press",
        "_open",
        "_close",
        "_move_to",
        "_arrived",
        "_spin_input",
        "_path_input",
        "_drive",
        "_passed",
        "_set_speed",
        "_set_locked",
        "_start_move",
        "_spin",
        "_schedule_pass",
        "fraction_at",
        "angle_at",
        "path_at",
        "spin_velocity_at",
        "_position_of",
        "fire",
    ],
);
static TRACK: Stock = Stock::new("gs_map_path_track.gd", &[]);

pub(crate) fn report(io: &mut Obj, node: &Obj, key: &str, value: Variant) {
    static IO: Stock = Stock::new("gs_map_io.gd", &["report_state"]);
    static VIEW: Stock = Stock::new(
        "gs_map_mover_node.gd",
        &["_view_changed", "tick_view", "_view"],
    );
    if IO.own(io) != 0 || VIEW.own(node) != 0 || !IO.extends(io) || !VIEW.extends(node) {
        io.call(
            "report_state",
            &[node.to_variant(), key.to_variant(), value],
        );
        return;
    }
    if flag(node, "animated") && !io.get("_mover_views").is_nil() {
        crate::map_movers::show(io, node);
    }
    let now = whole(io, "now");
    io.emit_signal(
        "state_changed",
        &[
            node.to_variant(),
            key.to_variant(),
            value.clone(),
            now.to_variant(),
        ],
    );
    if flag(io, "record_history") {
        let mut entry = VarDictionary::new();
        entry.set("tick", whole(io, "now"));
        entry.set("entity", node.get("index"));
        entry.set("name", node.get("targetname"));
        entry.set("key", key);
        entry.set("value", value);
        io.get("history").call("append", &[entry.to_variant()]);
    }
}

fn output(io: &mut Obj, node: &mut Obj, name: &str, actor: Variant) {
    if MOVER.own(node) & (1 << 21) != 0 {
        node.call("fire", &[io.to_variant(), name.to_variant(), actor]);
    } else {
        fire(io, node.clone(), name.into(), actor, GString::new());
    }
}

fn change(io: &mut Obj, node: &mut Obj, target: f64) {
    if MOVER.own(node) & (1 << 5) != 0 {
        node.call("_move_to", &[io.to_variant(), target.to_variant()]);
    } else {
        crate::map_movers::move_to(node, io, target);
    }
}

fn position(actor: &Variant) -> Option<Vector3> {
    if let Ok(node) = actor.try_to::<Gd<Node3D>>() {
        return Some(node.get_global_position());
    }
    if let Ok(info) = actor.try_to::<AnyDictionary>() {
        return info.get("position")?.try_to().ok();
    }
    actor.try_to().ok()
}

fn open(io: &mut Obj, node: &mut Obj, record: &Obj, actor: Variant) {
    if flag(node, "locked") || number(node, "_to") >= 1.0 {
        return;
    }
    if whole(record, "open_dir") == 0
        && motion(node, "slide").travel(whole(io, "now"), whole(io, "rate")) <= 0.0
        && let Some(at) = position(&actor).filter(|at| at.is_finite())
    {
        let origin = record.get("origin").try_to::<Vector3>().unwrap_or_default();
        let yaw = number(record, "yaw").to_radians() as f32;
        let front = Basis::from_axis_angle(Vector3::UP, yaw) * Vector3::RIGHT;
        let side = if (at - origin).dot(front) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        if number(node, "_side") != side {
            node.set("_side", &side.to_variant());
            report(io, node, "side", side.to_variant());
        }
    }
    output(io, node, "OnOpen", actor);
    change(io, node, 1.0);
}

pub(crate) fn press(io: &mut Obj, node: &mut Obj, record: &Obj, actor: Variant) {
    if flag(node, "locked") {
        output(io, node, "OnUseLocked", actor);
        return;
    }
    let pressed = flag(node, "_in");
    if pressed && !flag(record, "toggle") {
        return;
    }
    node.set("_in", &(!pressed).to_variant());
    report(io, node, "in", (!pressed).to_variant());
    if !pressed {
        output(io, node, "OnPressed", actor);
    }
    change(io, node, if pressed { 0.0 } else { 1.0 });
}

fn arrived(io: &mut Obj, node: &mut Obj, record: &Obj, button: bool, actor: Variant) {
    if number(node, "_to") >= 1.0 {
        output(io, node, if button { "OnIn" } else { "OnFullyOpen" }, actor);
        let wait = number(record, "wait");
        if !flag(record, "toggle") && (wait > 0.0 || button && wait == 0.0) {
            let generation = whole(node, "_gen").to_string();
            schedule(
                io,
                node.clone(),
                "__autoclose".into(),
                GString::from(&generation),
                wait,
            );
        }
    } else {
        output(
            io,
            node,
            if button { "OnOut" } else { "OnFullyClosed" },
            actor,
        );
        if flag(node, "_in") {
            node.set("_in", &false.to_variant());
            report(io, node, "in", false.to_variant());
        }
    }
}

fn spin(io: &mut Obj, node: &mut Obj, record: &Obj, name: &str, value: f64) -> bool {
    let mover = motion(node, "spin");
    let mut direction = number(node, "_last_dir");
    let top = record
        .get("record")
        .call("get", &["degrees_per_second".to_variant()])
        .try_to_relaxed::<f64>()
        .unwrap_or_default()
        .to_radians()
        .abs();
    let speed = match name {
        "start" => top * direction,
        "stop" => 0.0,
        "toggle" if mover.speed == 0.0 => top * direction,
        "toggle" => 0.0,
        "reverse" => {
            direction = -direction;
            node.set("_last_dir", &direction.to_variant());
            -mover.speed
        }
        "setspeed" => value.clamp(0.0, 1.0) * top * direction,
        _ => return false,
    };
    let now = whole(io, "now");
    let rate = whole(io, "rate");
    let angle = mover.travel(now, rate);
    let velocity = crate::map_movers::spin_velocity(&mover, now, rate);
    node.set("_a0", &angle.to_variant());
    node.set("_vf", &velocity.to_variant());
    node.set("_t0", &now.to_variant());
    node.set("_v", &speed.to_variant());
    report(
        io,
        node,
        "spin",
        varray![angle, speed, now, direction, velocity, mover.accel].to_variant(),
    );
    true
}

fn corners(record: &Obj) -> AnyArray {
    record
        .get("record")
        .call("get", &["path".to_variant()])
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

fn corner(path: &AnyArray, index: usize) -> Option<AnyDictionary> {
    path.get(index)?.try_to().ok()
}

fn name(row: &AnyDictionary) -> GString {
    row.get("name")
        .map_or_else(GString::new, |value| value.stringify())
}

fn shut(io: &mut Obj, path: &AnyArray, index: usize, direction: f64) -> bool {
    let n = path.len();
    let n =
        n - usize::from(n > 0 && corner(path, n - 1).is_some_and(|row| row.contains_key("loop")));
    if n < 2 || direction == 0.0 {
        return false;
    }
    let next = (index as i64 + direction.signum() as i64).rem_euclid(n as i64) as usize;
    let Some(row) = corner(path, next) else {
        return false;
    };
    resolve(io, name(&row), Variant::nil(), Variant::nil())
        .get(0)
        .and_then(|v| v.try_to::<Obj>().ok())
        .is_some_and(|track| TRACK.extends(&track) && !flag(&track, "enabled"))
}

fn schedule_pass(io: &mut Obj, node: &Obj, cum: &[f64]) {
    let speed = number(node, "_v");
    if speed == 0.0 || cum.len() < 2 {
        return;
    }
    let at = number(node, "_a0");
    let mut nearest = None;
    let mut distance = f64::INFINITY;
    let extra = flag(node, "_ring").then(|| number(node, "_length"));
    for (index, point) in cum.iter().copied().chain(extra).enumerate() {
        let away = (point - at) * speed.signum();
        if away > 1e-6 && away < distance {
            nearest = Some(index);
            distance = away;
        }
    }
    if let Some(index) = nearest {
        let rate = whole(io, "rate") as f64;
        let ticks = (distance / speed.abs() * rate - 1e-6).ceil().max(1.0);
        let param = format!("{}:{index}", whole(node, "_gen"));
        schedule(
            io,
            node.clone(),
            "__pass".into(),
            GString::from(&param),
            ticks / rate,
        );
    }
}

pub(crate) fn drive(io: &mut Obj, node: &mut Obj, direction: f64, speed: f64) {
    let Ok(record) = node.get("mover").try_to::<Obj>() else {
        return;
    };
    let at = motion(node, "path").travel(whole(io, "now"), whole(io, "rate"));
    start_train(io, node, &corners(&record), at, direction, speed);
}

fn start_train(io: &mut Obj, node: &mut Obj, path: &AnyArray, at: f64, direction: f64, speed: f64) {
    let cum = node
        .get("_cum")
        .try_to::<PackedFloat64Array>()
        .unwrap_or_default();
    let cum = cum.as_slice();
    let index = cum.partition_point(|&point| point < at - 1e-4);
    let closed = cum
        .get(index)
        .is_some_and(|&point| (point - at).abs() <= 1e-4)
        && shut(io, path, index, direction);
    let last = if speed > 0.0 {
        direction
    } else {
        number(node, "_last_dir")
    };
    let speed = if closed { 0.0 } else { direction * speed };
    set_train(io, node, cum, at, last, speed, false);
}

fn set_train(
    io: &mut Obj,
    node: &mut Obj,
    cum: &[f64],
    at: f64,
    dir: f64,
    speed: f64,
    stopped: bool,
) {
    let now = whole(io, "now");
    node.set("_a0", &at.to_variant());
    node.set("_t0", &now.to_variant());
    node.set("_v", &speed.to_variant());
    node.set("_last_dir", &dir.to_variant());
    if !stopped {
        let generation = whole(node, "_gen") + 1;
        node.set("_gen", &generation.to_variant());
        schedule_pass(io, node, cum);
    }
    report(io, node, "spin", varray![at, speed, now, dir].to_variant());
}

fn train(io: &mut Obj, node: &mut Obj, record: &Obj, order: &str, param: &GString) -> bool {
    let path = corners(record);
    let cum = node
        .get("_cum")
        .try_to::<PackedFloat64Array>()
        .unwrap_or_default();
    let cum = cum.as_slice();
    let now = whole(io, "now");
    let mover = motion(node, "path");
    let mut at = mover.travel(now, whole(io, "rate"));
    let dir = number(node, "_last_dir");
    let mut speed = mover.speed;
    let top = number(record, "speed");
    let top = if top > 0.0 {
        top
    } else {
        record
            .get("record")
            .call("get", &["start_speed".to_variant()])
            .try_to_relaxed::<f64>()
            .unwrap_or_default()
    };
    let value = param.to_float();
    let mut stopped_at_corner = false;
    if order == "__pass" {
        let text = param.to_string();
        let (generation, index) = text.split_once(':').unwrap_or((&text, ""));
        if GString::from(generation).to_int() != whole(node, "_gen") || cum.is_empty() {
            return true;
        }
        let index = GString::from(index).to_int() as usize;
        let Some(row) = corner(&path, index % cum.len()) else {
            return true;
        };
        node.set("_a0", &at.to_variant());
        node.set("_t0", &now.to_variant());
        let found = resolve(io, name(&row), Variant::nil(), Variant::nil());
        if let Some(mut target) = found.get(0).and_then(|v| v.try_to::<Obj>().ok()) {
            static ENTITY: Stock = Stock::new("gs_map_entity.gd", &["fire"]);
            if ENTITY.own(&target) != 0 || !ENTITY.extends(&target) {
                target.call(
                    "fire",
                    &[io.to_variant(), "OnPass".to_variant(), node.to_variant()],
                );
            } else {
                fire(
                    io,
                    target,
                    "OnPass".into(),
                    node.to_variant(),
                    GString::new(),
                );
            }
        }
        let end =
            !mover.ring && (speed > 0.0 && index == cum.len() - 1 || speed < 0.0 && index == 0);
        if end || shut(io, &path, index, speed) {
            at = cum.get(index).copied().unwrap_or(mover.length);
            speed = 0.0;
            stopped_at_corner = true;
        } else if let Some(next) = row
            .get("speed")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .filter(|v| *v > 0.0)
        {
            speed = speed.signum() * next;
        }
    } else {
        let (requested, amount) = match order {
            "startforward" | "resume" => (1.0, top),
            "startbackward" => (-1.0, top),
            "stop" => (dir, 0.0),
            "toggle" => (dir, if speed != 0.0 { 0.0 } else { top }),
            "setspeed" => (dir, top * value.clamp(0.0, 1.0)),
            "setspeeddir" | "setspeeddiraccel" => (
                if value == 0.0 { dir } else { value.signum() },
                top * value.abs().min(1.0),
            ),
            "setspeedreal" => (dir, (value * 0.0254).max(0.0)),
            "teleporttopathtrack" => {
                let wanted = param.to_string().trim().to_lowercase();
                let Some(index) = (0..cum.len()).find(|&i| {
                    corner(&path, i)
                        .is_some_and(|row| name(&row).to_string().to_lowercase() == wanted)
                }) else {
                    return true;
                };
                at = mover.wrap(cum[index]);
                (dir, speed.abs())
            }
            _ => return false,
        };
        start_train(io, node, &path, at, requested, amount);
        return true;
    }
    set_train(io, node, cum, at, dir, speed, stopped_at_corner);
    true
}

pub(crate) fn input(
    io: &mut Obj,
    node: &mut Obj,
    name: &str,
    param: &GString,
    actor: Variant,
) -> bool {
    let Ok(record) = node.get("mover").try_to::<Obj>() else {
        return false;
    };
    let kind = record.get("kind").to_string();
    let button = kind.ends_with("button");
    let value = param.to_float();
    match kind.as_str() {
        "spin" => return spin(io, node, &record, name, value),
        "path" => return train(io, node, &record, name, param),
        _ => {}
    }
    match name {
        "press" if button => press(io, node, &record, actor),
        "open" | "toggle" if name == "open" || number(node, "_to") < 1.0 => {
            open(io, node, &record, actor)
        }
        "close" | "toggle" => {
            if !flag(node, "locked") && number(node, "_to") > 0.0 {
                output(io, node, "OnClose", actor);
                change(io, node, 0.0);
            }
        }
        "lock" | "unlock" => {
            let on = name == "lock";
            if flag(node, "locked") != on {
                node.set("locked", &on.to_variant());
                report(io, node, "locked", on.to_variant());
            }
        }
        "setposition" => change(io, node, value.clamp(0.0, 1.0)),
        "setspeed" => {
            let degrees = number(&record, "degrees").abs();
            let full = if matches!(kind.as_str(), "rotate" | "rotate_button") {
                degrees
            } else {
                number(&record, "distance")
            };
            if value > 0.0 && full > 0.0 {
                let speed = if full == degrees {
                    value
                } else {
                    value * 0.0254
                };
                let start = motion(node, "slide").travel(whole(io, "now"), whole(io, "rate"));
                let target = number(node, "_to");
                node.set("_tt", &(full / speed).to_variant());
                crate::map_movers::start_move(node, io, start, target);
            }
        }
        "__arrive" => {
            if param.to_int() == whole(node, "_gen") {
                arrived(io, node, &record, button, actor);
            }
        }
        "__autoclose" => {
            if param.to_int() == whole(node, "_gen") && number(node, "_to") > 0.0 {
                if !button {
                    output(io, node, "OnClose", Variant::nil());
                }
                change(io, node, 0.0);
            }
        }
        _ => return false,
    }
    true
}

/// Only the stock mover's own inputs are intercepted. Other entities and inherited
/// generic inputs such as Kill and AddOutput go through the entity's contract.
pub(crate) fn accepts(
    io: &mut Obj,
    node: &mut Obj,
    command: &Variant,
    param: &Variant,
    actor: &Variant,
) -> bool {
    if !MOVER.extends(node) || MOVER.own(node) != 0 || !flag(node, "alive") {
        return false;
    }
    input(
        io,
        node,
        &command.to_string().to_lowercase(),
        &param.stringify(),
        actor.clone(),
    )
}

/// Touch doors run between the previous tick's settle and the next clock advance.
pub(crate) fn touch(io: &mut Obj, index: i64, actor: Variant) {
    static IO: Stock = Stock::new("gs_map_io.gd", &["touch", "_settle"]);
    static TOUCH: Stock = Stock::new("gs_map_mover_node.gd", &["touched"]);
    let target = io.get("_by_index").call("get", &[index.to_variant()]);
    let Ok(mut node) = target.try_to::<Obj>() else {
        return;
    };
    if IO.own(io) != 0
        || !IO.extends(io)
        || TOUCH.own(&node) != 0
        || !TOUCH.extends(&node)
        || MOVER.own(&node) != 0
    {
        io.call("touch", &[index.to_variant(), actor]);
        return;
    }
    let Ok(record) = node.get("mover").try_to::<Obj>() else {
        return;
    };
    if !flag(&node, "alive") || !flag(&record, "touch") {
        return;
    }
    let button = record.get("kind").to_string().ends_with("button");
    if flag(&node, "locked") {
        output(
            io,
            &mut node,
            if button { "OnUseLocked" } else { "OnLockedUse" },
            actor,
        );
    } else if button {
        press(io, &mut node, &record, actor);
    } else if number(&node, "_to") < 1.0 {
        open(io, &mut node, &record, actor);
    }
    crate::map_io::settle(io);
}
