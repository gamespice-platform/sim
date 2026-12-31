//! Course time, including a replayed tick's map movers. A draw between
//! ticks invalidates the last simulated pose, even at the same timestamp.

use super::after::GSSimWipeoutAfter;
use godot::prelude::*;

use super::map::{child, flag, num};
use crate::course::GSSimCourseDeck;
use crate::hazards::GSSimHazards;
use crate::stock::Stock;

type Obj = Gd<Object>;
static POSE: Stock = Stock::new(
    "wo_course_pose.gd",
    &["pose_at", "pose_at_time", "native_deck"],
);
static BASE: Stock = Stock::new("wo_course_base.gd", &["ladder_boxes"]);
static HAZARDS: Stock = Stock::new("wo_course_asks.gd", &["hazards_native"]);
static CLOCK: Stock = Stock::new("wo_course_deck.gd", &["set_rate", "pose"]);
static COURSE: Stock = Stock::new(
    "wo_course.gd",
    &[
        "confine_to_start",
        "is_course",
        "carry",
        "bounce",
        "wind",
        "strike",
        "knock",
    ],
);
static WORLD: Stock = Stock::new("gs_map_world.gd", &["ladder_boxes"]);
static VOLUMES: Stock = Stock::new("gs_map_volumes.gd", &["ladder_boxes", "_boxes"]);

pub(super) fn rules(stage: &Obj) -> i64 {
    let bits = COURSE.own(stage);
    i64::from((bits >> 1) | u32::from(bits & 1 != 0))
}

pub(super) fn deck(stage: &Obj) -> Option<Gd<GSSimCourseDeck>> {
    let mut deck = if POSE.own(stage) & 4 != 0 {
        stage
            .clone()
            .call("native_deck", &[])
            .try_to::<Obj>()
            .ok()?
    } else {
        child(stage, "_deck")?
    };
    let mut native = deck.get("table").try_to::<Gd<GSSimCourseDeck>>().ok()?;
    let rate = num(stage, "tick_rate");
    if num(&deck, "_rate") != rate {
        if CLOCK.own(&deck) & 1 != 0 {
            deck.call("set_rate", &[rate.to_variant()]);
        } else {
            deck.set("_rate", &rate.to_variant());
            native.bind_mut().set_tick_rate(rate);
        }
    }
    Some(native)
}

pub(super) fn hazards(stage: &mut Obj) -> Option<Gd<GSSimHazards>> {
    if HAZARDS.own(stage) != 0 {
        return stage.call("hazards_native", &[]).try_to().ok();
    }
    let mut native = stage
        .get("_native_hazards")
        .try_to::<Gd<GSSimHazards>>()
        .ok()?;
    let rate = num(stage, "tick_rate");
    if num(stage, "_native_rate") != rate {
        stage.set("_native_rate", &rate.to_variant());
        native.bind_mut().set_tick_rate(rate);
    }
    let cull = flag(stage, "cull_hazards");
    if flag(stage, "_native_cull") != cull {
        stage.set("_native_cull", &cull.to_variant());
        native.bind_mut().set_cull(cull);
    }
    Some(native)
}

fn ladders(world: &Obj) -> Array<Aabb> {
    if WORLD.own(world) != 0 || !WORLD.extends(world) {
        return world
            .clone()
            .call("ladder_boxes", &[])
            .try_to()
            .unwrap_or_default();
    }
    let Some(volumes) = child(world, "volumes") else {
        return Array::new();
    };
    #[cfg(all(feature = "movers", feature = "volumes"))]
    if VOLUMES.own(&volumes) == 0
        && VOLUMES.extends(&volumes)
        && let Ok(mut native) = volumes
            .get("_native")
            .try_to::<Gd<crate::map_volumes::GSSimMapVolumes>>()
    {
        return native.bind_mut().boxes(&volumes, "ladder");
    }
    volumes
        .clone()
        .call("ladder_boxes", &[])
        .try_to()
        .unwrap_or_default()
}

pub(super) fn boxes(stage: &Obj) -> Array<Aabb> {
    if BASE.own(stage) != 0 {
        return stage
            .clone()
            .call("ladder_boxes", &[])
            .try_to()
            .unwrap_or_default();
    }
    let own = stage.get("_ladders").to::<Array<Aabb>>();
    let Some(world) = child(stage, "io").and_then(|io| child(&io, "world")) else {
        return own;
    };
    let extra = ladders(&world);
    if own.is_empty() {
        return extra;
    }
    let mut all = stage.get("_all_ladders").to::<Array<Aabb>>();
    all.clear();
    for room in own.iter_shared().chain(extra.iter_shared()) {
        all.push(room);
    }
    all
}

pub(super) fn time(stage: &mut Obj, seconds: f64) {
    stage.set("_posed_time", &seconds.to_variant());
    stage.set("_posed_tick", &(-2147483648i64).to_variant());
    if let Some(mut wrapper) = child(stage, "_deck")
        && CLOCK.own(&wrapper) & 2 != 0
    {
        wrapper.call("pose", &[seconds.to_variant()]);
    } else if let Some(mut native) = deck(stage) {
        native.bind_mut().pose(seconds);
    }
}

fn stock_pose(stage: &mut Obj, tick: i64) {
    if let Some(mut io) = child(stage, "io") {
        super::map::pose(&mut io, tick);
    }
    if num(stage, "_posed_tick") == tick {
        return;
    }
    let seconds = tick as f64 / num(stage, "tick_rate").max(1) as f64;
    if POSE.own(stage) & 2 != 0 {
        stage.call("pose_at_time", &[seconds.to_variant()]);
    } else {
        time(stage, seconds);
    }
    stage.set("_posed_tick", &tick.to_variant());
}

pub(crate) fn pose(stage: &mut Obj, tick: i64) {
    if POSE.own(stage) & 1 != 0 || !POSE.extends(stage) {
        stage.call("pose_at", &[tick.to_variant()]);
    } else {
        stock_pose(stage, tick);
    }
}

#[godot_api(secondary)]
impl GSSimWipeoutAfter {
    #[func]
    fn pose_stage(mut stage: Obj, tick: i64) {
        stock_pose(&mut stage, tick);
    }
    #[func]
    fn pose_time(mut stage: Obj, seconds: f64) {
        time(&mut stage, seconds);
    }
}
