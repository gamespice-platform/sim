//! Dispatch the stock behaviour directly. A game behaviour that owns a hook still receives it.
mod medieval;
use super::{outcome, spread, uses::GSSimWeaponUse};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
const HOOKS: &[&str] = &[
    "use",
    "_use",
    "_ballistics",
    "release",
    "_release",
    "tick",
    "_tick",
    "tick_framed",
    "deploy",
    "_deploy",
    "holster",
    "_holster",
    "reloaded",
    "_reloaded",
    "idle_row",
    "idle_row_framed",
    "rest_ready",
    "rest_take",
    "rest_tick",
    "idle_native",
    "idle_native_took",
    "lend",
    "_recall",
];
const USE: u32 = 7;
const RELEASE: u32 = 3 << 3;
const TICK: u32 = 7 << 5;
pub(super) const DEPLOY: u32 = 3 << 8;
pub(super) const HOLSTER: u32 = 3 << 10;
pub(super) const RELOADED: u32 = 3 << 12;
pub(super) const IDLE_ROW: u32 = 3 << 14;
pub(super) const REST: u32 = 7 << 16;
pub(super) const NATIVE: u32 = 3 << 19;
pub(super) const LEND: u32 = 1 << 21;
pub(super) const RECALL: u32 = 1 << 22;
static BASE: Stock = Stock::new("gs_weapon_behaviour.gd", HOOKS);
static HITSCAN: Stock = Stock::new("gs_weapon_hitscan.gd", HOOKS);
static PROJECTILE: Stock = Stock::new("gs_weapon_projectile.gd", HOOKS);
static THROWN: Stock = Stock::new("gs_weapon_thrown.gd", HOOKS);
static MELEE: Stock = Stock::new("gs_weapon_melee.gd", HOOKS);
static BEAM: Stock = Stock::new("gs_weapon_beam.gd", HOOKS);
static BALLISTICS: Stock = Stock::new("gs_weapon_ballistics.gd", &[]);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Hitscan,
    Projectile,
    Thrown,
    Melee,
    Beam,
    Other,
}

fn identify(b: &Obj) -> (Kind, u32) {
    for (stock, kind) in [
        (&HITSCAN, Kind::Hitscan),
        (&PROJECTILE, Kind::Projectile),
        (&THROWN, Kind::Thrown),
        (&MELEE, Kind::Melee),
        (&BEAM, Kind::Beam),
    ] {
        if stock.extends(b) {
            return (kind, stock.own(b));
        }
    }
    (Kind::Other, BASE.own(b))
}

pub(super) fn own(b: &Obj, hook: u32) -> bool {
    identify(b).1 & hook != 0
}

pub(super) fn hitscan(b: &Obj, hook: u32) -> bool {
    HITSCAN.extends(b) && HITSCAN.own(b) & hook == 0
}

pub(super) fn ballistics(b: &Obj) -> Option<Obj> {
    let def = b.get("def").try_to::<Obj>().ok()?;
    def.get("tuning")
        .try_to::<Obj>()
        .ok()
        .filter(|t| BALLISTICS.extends(t))
}

fn shot(b: &Obj, ctx: &Obj, kind: Kind) -> Option<Obj> {
    let label = match kind {
        Kind::Hitscan => "shot",
        Kind::Beam => "beam",
        Kind::Melee => "swing",
        Kind::Projectile => "spawn",
        Kind::Thrown => "throw",
        Kind::Other => return None,
    };
    let class = b.get("_outcome_type").try_to::<Obj>().ok()?;
    let mut out = outcome::nothing(&class, "")?;
    out.set("kind", &StringName::from(label).to_variant());
    out.set("used", &true.to_variant());
    let mut factory = b.get("_payload_type").try_to::<Obj>().ok()?;
    let payload = factory.call("new", &[]).try_to::<Obj>().ok()?;
    let native = GSSimWeaponUse {};
    let tuning = ballistics(b);
    let (behaviour, ctx, result) = (b.clone(), ctx.clone(), out.clone());
    match kind {
        Kind::Hitscan => native.hitscan_use(behaviour, ctx, result, payload, tuning),
        Kind::Beam => native.beam(behaviour, ctx, result, payload, tuning),
        Kind::Melee => native.melee(behaviour, ctx, result, payload, tuning),
        Kind::Projectile => native.projectile(behaviour, ctx, result, payload, tuning),
        Kind::Thrown => native.thrown(behaviour, ctx, result, payload, tuning),
        Kind::Other => return None,
    }
    Some(out)
}

pub(super) fn use_weapon(b: &mut Obj, ctx: &Obj) -> Option<Obj> {
    let (kind, hooks) = identify(b);
    if hooks & USE == 2
        && let Some(weapon) = medieval::stock(b)
    {
        return medieval::use_weapon(b, ctx, weapon);
    }
    if kind == Kind::Other || hooks & USE != 0 {
        return b.call("use", &[ctx.to_variant()]).try_to().ok();
    }
    shot(b, ctx, kind)
}

pub(super) fn release(arsenal: &Obj, b: &mut Obj, ctx: &Obj) -> Option<Obj> {
    let (kind, hooks) = identify(b);
    if hooks & RELEASE != 0 {
        return b.call("release", &[ctx.to_variant()]).try_to().ok();
    }
    let mut out = outcome::refused(arsenal, "")?;
    if kind == Kind::Beam {
        out.set("kind", &StringName::from("beam").to_variant());
        out.set("used", &false.to_variant());
        let def = b.get("def").try_to::<Obj>().ok()?;
        let mut event = VarDictionary::new();
        event.set("event", "beam_stopped");
        event.set("weapon", &def.get("id").stringify());
        out.get("events").call("append", &[event.to_variant()]);
    }
    Some(out)
}

pub(super) fn tick(b: &mut Obj, ctx: Option<Obj>, framed: Option<(Option<Obj>, bool, i64)>) {
    let (kind, hooks) = identify(b);
    if hooks & TICK != 0 || kind == Kind::Hitscan && hooks & 4 != 0 {
        if let Some((rules, cone, rate)) = framed {
            b.call("tick_framed", &vslice![ctx, rules, cone, rate]);
        } else {
            b.call("tick", &[ctx.to_variant()]);
        }
        return;
    }
    if kind != Kind::Hitscan {
        return;
    }
    let Some(tuning) = ballistics(b) else {
        return;
    };
    if !b.get("_loan").is_nil() {
        super::loan::recall(b);
    }
    if ctx.is_none() && b.get("_shown_stale").booleanize() {
        spread::spread_now(b);
    }
    spread::advance_hitscan(b.clone(), tuning, ctx);
}

#[godot_api(secondary)]
impl GSSimWeaponUse {
    #[func]
    fn stock_idle(mut behaviour: Obj, row: PackedFloat64Array, rest: bool) -> i64 {
        spread::idle_row(&mut behaviour, row.as_slice(), rest)
    }
    #[func]
    fn stock_rest_ready(mut behaviour: Obj) -> i64 {
        spread::ready_rest(&mut behaviour)
    }
    #[func]
    fn stock_rest_take(mut behaviour: Obj) {
        spread::take_rest(&mut behaviour);
    }
    #[func]
    fn stock_use(behaviour: Obj, ctx: Obj) -> Option<Obj> {
        shot(&behaviour, &ctx, identify(&behaviour).0)
    }

    #[func]
    fn stock_tick(mut behaviour: Obj, ctx: Option<Obj>) {
        if let Some(tuning) = ballistics(&behaviour) {
            if !behaviour.get("_loan").is_nil() {
                super::loan::recall(&mut behaviour);
            }
            if ctx.is_none() && behaviour.get("_shown_stale").booleanize() {
                spread::spread_now(&behaviour);
            }
            spread::advance_hitscan(behaviour, tuning, ctx);
        }
    }
}
