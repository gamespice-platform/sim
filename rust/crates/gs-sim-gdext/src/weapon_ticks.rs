//! `GSSimWeaponTicks`: gs-weapon's drop layer and item spawner, a server tick each. The state stays the scripts' fields,
//! and a script method runs only for a drop or slot that has something due.

use godot::builtin::{AnyArray, VarDictionary};
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::names::{names, read, read_array, read_dict};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// Seconds between two looks at what the resting drops lie on.
const SUPPORT_EVERY: f64 = 0.5;
/// Seconds before a slot whose group is full asks again; a removed item asks at once.
const FULL_RETRY: f64 = 0.5;

static RULES: Stock = Stock::new("gs_weapon_drop_rules.gd", &["problems"]);

names!(Slot {
    due = "_due",
    order = "_order",
    sites = "_sites",
    slots = "_slots",
});

thread_local! {
    static SLOT: Slot = Slot::default();
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimWeaponTicks {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimWeaponTicks {
    /// One physics frame of [param drops], a `GSWeaponDrops`: ages, settles and expires what lies there.
    #[func(gd_self)]
    pub(crate) fn drops(_this: Gd<Self>, mut drops: Obj, delta: f64) {
        crate::calls::hit("GSSimWeaponTicks.drops");
        let clock = num(&drops, "_clock") + delta;
        drops.set("_clock", &clock.to_variant());
        let Some(rules) = obj(&drops, "rules") else {
            return;
        };
        let settle_max = num(&rules, "settle_max_sec");
        let refused = settle_max.is_nan() || settle_max < 0.0 || num(&rules, "refall_max") < 0.0;
        // Fail loudly, never clamp: a negative limit is a caller bug, and the drops stay as they were.
        if (refused || RULES.own(&rules) != 0) && drops.call("_refused", &[]).booleanize() {
            return;
        }
        let authority = drops.get("is_authority").booleanize();
        if let Some(mut rows) = obj(&drops, "_rows") {
            let acts = rows.call(
                "tick",
                &[
                    delta.to_variant(),
                    clock.to_variant(),
                    num(&rules, "sleep_time").to_variant(),
                    settle_max.to_variant(),
                    rules.get("rescue"),
                    authority.to_variant(),
                    drops.get("collision_mask"),
                ],
            );
            if acts
                .try_to::<PackedInt64Array>()
                .is_ok_and(|a| !a.is_empty())
            {
                drops.call("_act_on", &[acts]);
            }
            // A moving drop's pose changes in the physics step after this tick.
            if float(&rows.call("active", &[])) > 0.0 {
                let next = num(&drops, "_revision") as i64 + 1;
                drops.set("_revision", &next.to_variant());
            }
        }
        if !authority {
            return;
        }
        let left = num(&drops, "_support_left") - delta;
        if left <= 0.0 {
            drops.set("_support_left", &SUPPORT_EVERY.to_variant());
            drops.call("check_support", &[]);
        } else {
            drops.set("_support_left", &left.to_variant());
        }
        let every = num(&rules, "scan_interval");
        let left = num(&drops, "_scan_left").min(every) - delta;
        if left <= 0.0 {
            drops.set("_scan_left", &every.to_variant());
            drops.call("scan", &[]);
        } else {
            drops.set("_scan_left", &left.to_variant());
        }
    }

    /// One server tick of [param spawner], a `GSWeaponSpawner`, at the game clock's [param now]: spawns what is due and
    /// expires what has lain too long. Nothing is walked before the next slot's time.
    #[func(gd_self)]
    fn spawner(_this: Gd<Self>, mut spawner: Obj, now: f64) {
        crate::calls::hit("GSSimWeaponTicks.spawner");
        spawner.set("_now", &now.to_variant());
        SLOT.with(|k| {
            if now < read::<f64>(&spawner, &k.due) {
                return;
            }
            spawner.set(&k.due, &f64::INFINITY.to_variant());
            let sites = read_dict(&spawner, &k.sites);
            let slots = read_dict(&spawner, &k.slots);
            let mut next = f64::INFINITY;
            for id in read_array(&spawner, &k.order).iter_shared() {
                let Some(list) = slots.get(&id).and_then(|v| v.try_to::<AnyArray>().ok()) else {
                    continue;
                };
                let site = sites.get(&id).unwrap_or_default();
                for row in list.iter_shared() {
                    if let Ok(slot) = row.try_to::<VarDictionary>() {
                        next = next.min(Self::slot(&mut spawner, &site, &slot, now));
                    }
                }
            }
            // A respawn scheduled on the way has lowered it already.
            let due = read::<f64>(&spawner, &k.due).min(next);
            spawner.set(&k.due, &due.to_variant());
        });
    }
}

impl GSSimWeaponTicks {
    /// Does what [param slot] has due; when it next wants something, infinity for one at rest.
    fn slot(spawner: &mut Obj, site: &Variant, slot: &VarDictionary, now: f64) -> f64 {
        let at = |key: &str| slot.get(key).map_or(0.0, |v| float(&v));
        let lies = at("inst") != 0.0;
        if lies && at("until") > 0.0 && now >= at("until") {
            let nobody = StringName::default().to_variant();
            spawner.call("_remove", &[slot.get("inst").unwrap_or_default(), nobody]);
            spawner.call("_schedule", &[site.clone(), slot.to_variant()]);
        } else if !lies && at("ready") >= 0.0 && now >= at("ready") {
            let tried = spawner.call("_try_spawn", &[site.clone(), slot.to_variant()]);
            if !tried.booleanize() {
                return now + FULL_RETRY;
            }
        }
        let lies = at("inst") != 0.0;
        let next = at(if lies { "until" } else { "ready" });
        if next > 0.0 || (next == 0.0 && !lies) {
            next
        } else {
            f64::INFINITY
        }
    }
}
