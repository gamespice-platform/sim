//! `GSPropTaunts` and `GSPropDisguise`: the clock of a hider who stands still, and how a disguise stands and turns.

use godot::builtin::EulerOrder;
use godot::prelude::*;

use super::bodies::{Obj, flag};
use crate::game_frame::{float, num};
use crate::stock::Stock;

const METER: u32 = 1;
const STILL: u32 = 1 << 1;
const QUIET: u32 = 1 << 2;
const READY: u32 = 1 << 3;

static TAUNTS: Stock = Stock::new(
    "gs_prop_taunts.gd",
    &["meter", "still_for", "_quiet", "ready_in"],
);

const TURN: u32 = 1;
const LEAN: u32 = 1 << 1;
const STANDING: u32 = 1 << 2;
const MIDDLE: u32 = 1 << 3;

static DISGUISE: Stock = Stock::new(
    "gs_prop_disguise.gd",
    &["hit_basis", "lean_basis", "standing_size", "middle_height"],
);

/// The clock of `key`: a shared dictionary, so what is written to it is kept.
fn clock(taunts: &Obj, key: &StringName) -> Option<VarDictionary> {
    let all = taunts.get("_state").try_to::<VarDictionary>().ok()?;
    let clock = all.get(key)?.try_to::<VarDictionary>().ok()?;
    (!clock.is_empty()).then_some(clock)
}

fn number(of: &VarDictionary, key: &str, or: f64) -> f64 {
    of.get(key).map_or(or, |v| float(&v))
}

fn still(taunts: &mut Obj, key: &StringName, now: f64) -> f64 {
    if TAUNTS.own(taunts) & STILL != 0 {
        return float(&taunts.call("still_for", vslice![*key, now]));
    }
    stock_still(taunts, key, now)
}

fn stock_still(taunts: &Obj, key: &StringName, now: f64) -> f64 {
    clock(taunts, key).map_or(0.0, |c| (now - number(&c, "since", now)).max(0.0))
}

fn meter(taunts: &mut Obj, key: &StringName, now: f64) -> f64 {
    if TAUNTS.own(taunts) & METER != 0 {
        return float(&taunts.call("meter", vslice![*key, now]));
    }
    stock_meter(taunts, key, now)
}

fn stock_meter(taunts: &mut Obj, key: &StringName, now: f64) -> f64 {
    let after = num(taunts, "auto_after");
    if after <= 0.0 {
        return 0.0;
    }
    (still(taunts, key, now) / after).clamp(0.0, 1.0)
}

fn quiet(taunts: &mut Obj, key: &StringName, now: f64) -> bool {
    let own = TAUNTS.own(taunts);
    if own & QUIET != 0 {
        return taunts.call("_quiet", vslice![*key, now]).booleanize();
    }
    let left = if own & READY != 0 {
        float(&taunts.call("ready_in", vslice![*key, now]))
    } else {
        stock_ready(taunts, key, now)
    };
    left <= 0.0
}

/// Not while the last one still plays, and `cooldown` more.
fn stock_ready(taunts: &Obj, key: &StringName, now: f64) -> f64 {
    clock(taunts, key).map_or(0.0, |c| {
        let last = number(&c, "last", f64::NEG_INFINITY);
        (last + number(&c, "length", 0.0) + num(taunts, "cooldown") - now).max(0.0)
    })
}

/// `GSSimPropTaunts`: the clocks of `GSPropTaunts`. The script's methods of the same names are one call here each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropTaunts {}

#[godot_api]
impl GSSimPropTaunts {
    #[func]
    fn observe(&self, taunts: Obj, key: StringName, position: Vector3, now: f64) {
        crate::calls::hit("GSSimPropTaunts.observe");
        let Some(mut clock) = clock(&taunts, &key) else {
            if let Ok(mut all) = taunts.get("_state").try_to::<VarDictionary>() {
                let fresh = vdict! {
                    "anchor" => position,
                    "since" => now,
                    "last" => f64::NEG_INFINITY,
                    "length" => 0.0_f64,
                };
                all.set(&key, &fresh);
            }
            return;
        };
        let anchor = clock
            .get("anchor")
            .and_then(|v| v.try_to::<Vector3>().ok())
            .unwrap_or(position);
        if f64::from(anchor.distance_to(position)) > num(&taunts, "auto_radius") {
            clock.set("anchor", position);
            clock.set("since", now);
        }
    }

    #[func]
    fn still_for(&self, taunts: Obj, key: StringName, now: f64) -> f64 {
        crate::calls::hit("GSSimPropTaunts.still_for");
        stock_still(&taunts, &key, now)
    }

    #[func]
    fn meter(&self, mut taunts: Obj, key: StringName, now: f64) -> f64 {
        crate::calls::hit("GSSimPropTaunts.meter");
        stock_meter(&mut taunts, &key, now)
    }

    #[func]
    fn due(&self, mut taunts: Obj, key: StringName, now: f64) -> bool {
        crate::calls::hit("GSSimPropTaunts.due");
        num(&taunts, "auto_after") > 0.0
            && meter(&mut taunts, &key, now) >= 1.0
            && quiet(&mut taunts, &key, now)
    }

    #[func]
    fn ready_in(&self, taunts: Obj, key: StringName, now: f64) -> f64 {
        crate::calls::hit("GSSimPropTaunts.ready_in");
        stock_ready(&taunts, &key, now)
    }
}

/// Yaw about up, then pitch and roll about the prop's own axes.
#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn turned(disguise: &Obj, facing: f64) -> Basis {
    Basis::from_euler(
        EulerOrder::YXZ,
        Vector3::new(
            num(disguise, "pitch").to_radians() as f32,
            facing.to_radians() as f32,
            num(disguise, "roll").to_radians() as f32,
        ),
    )
}

fn stock_turn(disguise: &Obj, view_yaw: f64) -> Basis {
    let facing = if flag(disguise, "locked") {
        num(disguise, "yaw")
    } else {
        view_yaw
    };
    turned(disguise, facing)
}

fn turn(disguise: &mut Obj, view_yaw: f64) -> Basis {
    if DISGUISE.own(disguise) & TURN != 0 {
        return disguise.call("hit_basis", vslice![view_yaw]).to();
    }
    stock_turn(disguise, view_yaw)
}

fn size(disguise: &Obj) -> Vector3 {
    disguise.get("size").try_to().unwrap_or(Vector3::ZERO)
}

/// The leant box as the world sees it; the facing turns about the vertical and changes neither height nor width.
fn stock_standing(disguise: &mut Obj) -> Vector3 {
    let lean = if DISGUISE.own(disguise) & LEAN != 0 {
        disguise.call("lean_basis", &[]).to()
    } else {
        turned(disguise, 0.0)
    };
    let size = size(disguise);
    lean.col_a().abs() * size.x + lean.col_b().abs() * size.y + lean.col_c().abs() * size.z
}

fn standing(disguise: &mut Obj) -> Vector3 {
    if DISGUISE.own(disguise) & STANDING != 0 {
        return disguise.call("standing_size", &[]).to();
    }
    stock_standing(disguise)
}

/// How far above the feet the middle of the leant box is.
#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn middle(disguise: &mut Obj) -> Vector3 {
    let up = if DISGUISE.own(disguise) & MIDDLE != 0 {
        float(&disguise.call("middle_height", &[])) as f32
    } else {
        standing(disguise).y * 0.5
    };
    Vector3::new(0.0, up, 0.0)
}

/// Where a disguise's model stands for a player whose feet are at `feet`: turned about the prop's middle, its lowest
/// corner on the floor.
pub(crate) fn model_at(disguise: &mut Obj, feet: Vector3, view_yaw: f64) -> Transform3D {
    let turn = turn(disguise, view_yaw);
    let foot = turn * Vector3::new(0.0, size(disguise).y * 0.5, 0.0);
    Transform3D::new(turn, feet + middle(disguise) - foot)
}

/// `GSSimPropDisguise`: how a `GSPropDisguise` stands. The script's methods of the same names are one call here each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropDisguise {}

#[godot_api]
impl GSSimPropDisguise {
    #[func]
    fn hit_basis(&self, disguise: Obj, view_yaw: f64) -> Basis {
        crate::calls::hit("GSSimPropDisguise.hit_basis");
        stock_turn(&disguise, view_yaw)
    }

    #[func]
    fn lean_basis(&self, disguise: Obj) -> Basis {
        crate::calls::hit("GSSimPropDisguise.lean_basis");
        turned(&disguise, 0.0)
    }

    #[func]
    fn standing_size(&self, mut disguise: Obj) -> Vector3 {
        crate::calls::hit("GSSimPropDisguise.standing_size");
        stock_standing(&mut disguise)
    }

    #[func]
    fn model_transform(&self, mut disguise: Obj, feet: Vector3, view_yaw: f64) -> Transform3D {
        crate::calls::hit("GSSimPropDisguise.model_transform");
        model_at(&mut disguise, feet, view_yaw)
    }

    #[func]
    fn box_transform(&self, mut disguise: Obj, view_yaw: f64) -> Transform3D {
        crate::calls::hit("GSSimPropDisguise.box_transform");
        Transform3D::new(turn(&mut disguise, view_yaw), middle(&mut disguise))
    }

    /// `Vector2(radius, height)`: never shorter than it is wide.
    #[func]
    #[allow(clippy::cast_possible_truncation)] // a Vector2's width
    fn hull(&self, size: Vector3, rules: Obj) -> Vector2 {
        crate::calls::hit("GSSimPropDisguise.hull");
        let radius = (f64::from(size.x.min(size.z)) * 0.5)
            .max(num(&rules, "hull_min_radius"))
            .min(num(&rules, "hull_max_radius"));
        let height = f64::from(size.y)
            .max(num(&rules, "hull_min_height"))
            .min(num(&rules, "hull_max_height"));
        Vector2::new(radius as f32, height.max(radius * 2.0) as f32)
    }
}
