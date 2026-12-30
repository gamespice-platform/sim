//! A pack monster's `speed_scale` and `attack_scale` (zz-historical-monsters' `zhm_body.gd`, game-zombie-zone's
//! `zz_pack_body.gd`), read off the lost limbs
//! without calling the adapter, the body or the limbs, unless one of them is a class that overrides the method.

use godot::prelude::*;

use crate::names::{held, names};
use crate::stock::Stock;

static BRAIN: Stock = Stock::new("zhm_brain.gd", &["_scale"]);
static ADAPTER: Stock = Stock::new("zz_pack_body.gd", &["speed_scale", "attack_scale"]);
static BODY: Stock = Stock::new(
    "zz_zombie_body.gd",
    &["limb_speed_scale", "limb_attack_scale"],
);
static OWN_BODY: Stock = Stock::new("zhm_body.gd", &["speed_scale", "attack_scale"]);
static LIMBS: Stock = Stock::new("gs_npc_limbs.gd", &["speed_scale", "attack_scale"]);

names!(Methods {
    speed_scale,
    attack_scale
});

thread_local! {
    static METHODS: Methods = Methods::default();
}

/// The slowest `GSNpcLimbs.speed_scale` leaves a body.
const SLOWEST: f64 = 0.2;

/// Whether `brain` answers `_scale` as `zhm_brain.gd` does, so the factor may be read here.
pub(crate) fn stock_brain(brain: &Gd<impl Inherits<Object>>) -> bool {
    BRAIN.extends(brain) && BRAIN.own(brain) == 0
}

/// `speed_scale` or `attack_scale` of `adapter`, a `ZhmBody` or a `ZzPackBody`; `None` when `adapter` is to be asked.
pub(crate) fn of_adapter(adapter: &Gd<impl Inherits<Object>>, method: &StringName) -> Option<f64> {
    let (speed, attack) = METHODS.with(|m| (*method == m.speed_scale, *method == m.attack_scale));
    if !speed && !attack {
        return None;
    }
    let bit = if speed { 1 } else { 2 };
    if OWN_BODY.extends(adapter) {
        return if OWN_BODY.own(adapter) & bit == 0 {
            of_limbs(adapter, speed)
        } else {
            None
        };
    }
    if !ADAPTER.extends(adapter) || ADAPTER.own(adapter) & bit != 0 {
        return None;
    }
    let Some(body) = held::<Object>(adapter, &StringName::from("body")) else {
        return Some(1.0);
    };
    if BODY.own(&body) & bit != 0 {
        return None;
    }
    of_limbs(&body, speed)
}

/// The factor of the limbs `body` lost, 1 without any; `None` when its limbs are to be asked.
fn of_limbs(body: &Gd<impl Inherits<Object>>, speed: bool) -> Option<f64> {
    let bit = if speed { 1 } else { 2 };
    let Some(limbs) = held::<Object>(body, &StringName::from("limbs")) else {
        return Some(1.0);
    };
    if LIMBS.own(&limbs) & bit != 0 {
        return None;
    }
    let gone = limbs.get("_gone").try_to::<VarDictionary>().ok()?;
    if gone.is_empty() {
        return Some(1.0);
    }
    let defs = limbs.get("defs").try_to::<VarDictionary>().ok()?;
    let key = if speed { "slow" } else { "attack" };
    let factor = gone.keys_array().iter_shared().fold(1.0, |factor, limb| {
        let def = defs
            .get(&limb)
            .and_then(|d| d.try_to::<VarDictionary>().ok());
        factor
            * def
                .and_then(|d| d.get(key))
                .and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or(1.0)
    });
    Some(if speed { factor.max(SLOWEST) } else { factor })
}
