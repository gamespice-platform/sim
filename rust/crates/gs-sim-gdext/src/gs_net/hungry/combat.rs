//! What a thrown item does to somebody, through gs-combat's rules. `HungryCombat` keeps the damage types and the setup.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, actions, flag, num, obj};
use crate::stock::Stock;
use godot::{builtin::AnyDictionary, prelude::*};
use std::cell::RefCell;

static COMBAT: Stock = Stock::new("hungry_combat.gd", &["gate", "resolve_throw", "pieces_for"]);
static RESOLVER: Stock = Stock::new("gs_damage_resolver.gd", &["resolve"]);
const CHANNEL: &str = "hungry.combat";
/// `HungryContent.PEPPER_PIECES`: what a point-blank pepper scatters a monster into.
const MOST_PIECES: f64 = 5.;

thread_local! {
    static LOG: RefCell<Option<Obj>> = const { RefCell::new(None) };
}

fn snapped(value: f64, step: f64) -> f64 {
    (value / step + 0.5).floor() * step
}

fn log(text: &str, more: &VarDictionary) {
    let script = LOG.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.is_none() {
            *kept = crate::zz_tick::global("GSLog");
        }
        kept.clone()
    });
    if let Some(mut script) = script {
        script.call("debug", vslice![CHANNEL, text, *more]);
    }
}

fn judged(combat: &Obj, mut damage: Obj) -> Option<Obj> {
    let mut resolver = obj(combat, "resolver")?;
    if RESOLVER.own(&resolver) == 0
        && obj(&resolver, "rules").is_some()
        && let Some(mut native) = obj(&resolver, "_sim")
    {
        native.call("judge", vslice![resolver, damage]);
        return Some(damage);
    }
    damage = resolver.call("resolve", vslice![damage]).try_to().ok()?;
    Some(damage)
}

fn resolve(
    combat: &Obj,
    thrower: i64,
    victim: i64,
    item: &StringName,
    distance: f64,
) -> Option<Obj> {
    let kind = combat
        .get("_types")
        .to::<AnyDictionary>()
        .get(item)
        .filter(|kind| !kind.is_nil())?;
    let amount = actions::settings(combat).map_or(0., |settings| num(&settings, "pepper_damage"));
    let mut damage = crate::gs_combat::direct::make(thrower, victim, amount, kind)?;
    damage.set("distance", &distance.to_variant());
    let mut context = damage.get("context").to::<VarDictionary>();
    context.set("item", &GString::from(item));
    judged(combat, damage)
}

/// Linear between the refusal floor and the maximum, and at least two: "burst into one piece" is not a burst.
fn pieces(combat: &Obj, damage: Option<&Obj>) -> i64 {
    let Some(damage) = damage.filter(|damage| !flag(damage, "refused")) else {
        return 0;
    };
    let Some(rules) = obj(combat, "rules") else {
        return 0;
    };
    let least = num(&rules, "minimum");
    let span = (num(&rules, "maximum") - least).max(0.001);
    let share = ((num(damage, "amount") - least) / span).clamp(0., 1.);
    ((2. + share * (MOST_PIECES - 2.)).round() as i64).max(2)
}

/// Whether `combat.gate` is this file's: a class that overrides it is called instead.
pub(super) fn stock(combat: &Obj) -> bool {
    COMBAT.extends(combat) && COMBAT.own(combat) & 1 == 0
}

/// Whether a throw does anything, and how many pieces it scatters the victim into.
pub(super) fn decide(
    combat: &mut Obj,
    thrower: i64,
    victim: i64,
    item: &StringName,
    distance: f64,
) -> (bool, i64) {
    let own = COMBAT.own(combat);
    let damage: Option<Obj> = if own & 2 != 0 {
        combat
            .call("resolve_throw", vslice![thrower, victim, *item, distance])
            .try_to()
            .ok()
    } else {
        resolve(combat, thrower, victim, item, distance)
    };
    // An item with no damage type, the lure, is not combat and passes through untouched.
    let Some(damage) = damage else {
        return (true, 0);
    };
    let made = if own & 4 != 0 {
        combat.call("pieces_for", vslice![damage]).to()
    } else {
        pieces(combat, Some(&damage))
    };
    let refused = flag(&damage, "refused");
    log(
        if refused {
            "a throw was refused"
        } else {
            "a throw landed"
        },
        &vdict! {
            "thrower" => thrower,
            "victim" => victim,
            "item" => &GString::from(item),
            "distance" => snapped(distance, 0.1),
            "amount" => snapped(num(&damage, "amount"), 0.01),
            "pieces" => made,
        },
    );
    combat.emit_signal("landed", vslice![damage, made]);
    (!refused, made)
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimHungryCombat {
    base: Base<Node>,
}

#[godot_api]
impl GSSimHungryCombat {
    /// What a throwable does to somebody, as a `GSDamage`; null for an item with no damage type.
    #[func(gd_self)]
    fn resolve_throw(
        this: Gd<Self>,
        thrower_id: i64,
        victim_id: i64,
        item: StringName,
        distance: f64,
    ) -> Option<Obj> {
        resolve(&this.upcast(), thrower_id, victim_id, &item, distance)
    }

    /// How many pieces a resolved amount scatters somebody into.
    #[func(gd_self)]
    fn pieces_for(this: Gd<Self>, damage: Option<Obj>) -> i64 {
        pieces(&this.upcast(), damage.as_ref())
    }

    /// `{"allowed": bool, "pieces": int}`: what the world asks before a throwable does anything.
    #[func(gd_self)]
    fn gate(
        this: Gd<Self>,
        thrower_id: i64,
        victim_id: i64,
        item: StringName,
        distance: f64,
    ) -> VarDictionary {
        let (allowed, pieces) = decide(&mut this.upcast(), thrower_id, victim_id, &item, distance);
        vdict! {"allowed" => allowed, "pieces" => pieces}
    }
}
