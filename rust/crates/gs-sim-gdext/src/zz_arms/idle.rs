//! Whether a weapon's tick would only be its idle one (`ZeeWeaponRig.would_idle`), from the arsenal's lane row.

use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_weapon::lanes::{self, Ask};

use super::{KEYS, Keys};
use crate::names::{alive, read};
use crate::stock::Stock;
use crate::weapon_lanes::GSSimWeaponLanes;

/// `GSWeaponArsenal.LANE_SLOT_REV` and `LANE_IDLE`.
const SLOT_REV: usize = 10;
const IDLE: i64 = 1;

static RIG: Stock = Stock::new("zee_weapon_rig.gd", &["would_idle"]);
static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &["is_idle_for", "lane_for", "current"],
);
static HITSCAN: Stock = Stock::new(
    "gs_weapon_hitscan.gd",
    &["tick_needs_context", "_rules_object"],
);
static BEHAVIOUR: Stock = Stock::new("gs_weapon_behaviour.gd", &["tick_needs_context"]);

/// The weapon in hand of `arsenal`.
pub(super) fn slot_of(arsenal: &Gd<Object>, k: &Keys) -> Option<Gd<Object>> {
    let slots: AnyDictionary = arsenal.get(&k.slots).try_to().ok()?;
    slots.get(&arsenal.get(&k.current))?.try_to().ok()
}

/// `rig.would_idle(command)`. `gate` is `GSWeaponBehaviour.idle_gate` not being 0. A rig, arsenal or behaviour that
/// declares its part of the answer again is asked itself.
pub(super) fn would_idle(
    rig: &mut Gd<Object>,
    command: &Gd<Object>,
    lanes: &Gd<GSSimWeaponLanes>,
    gate: bool,
) -> bool {
    KEYS.with(|k| {
        if !RIG.extends(rig) || RIG.own(rig) != 0 {
            return rig
                .call(&k.would_idle, &[command.to_variant()])
                .booleanize();
        }
        if !read::<bool>(rig, &k.ready_for_use) {
            return false;
        }
        let Some(mut arsenal) = alive::<Object>(rig, &k.arsenal) else {
            return false;
        };
        let previous = alive::<Object>(rig, &k.previous_command);
        if ARSENAL.own(&arsenal) != 0 {
            return arsenal
                .call(
                    &k.is_idle_for,
                    &[command.to_variant(), previous.to_variant()],
                )
                .booleanize();
        }
        if !gate {
            return false;
        }
        let revision = arsenal
            .get(&k.revision_box)
            .try_to::<VarArray>()
            .ok()
            .and_then(|kept| kept.get(0))
            .and_then(|at| at.try_to::<i64>().ok())
            .unwrap_or_default();
        let mut row: PackedInt64Array = read(&arsenal, &k.lane_row);
        if row.get(SLOT_REV) != Some(revision) {
            arsenal.call(&k.lane_refresh, &[]);
            row = read(&arsenal, &k.lane_row);
        }
        let ask = Ask {
            revision,
            buttons: read(command, &k.buttons),
            slot: read(command, &k.slot),
            prev_buttons: previous.map_or(-1, |p| read(&p, &k.buttons)),
            tick: -1,
            sprinting: false,
            blocks_fire: false,
            cool_ok: false,
        };
        if lanes::lane(lanes.bind().rules(), row.as_slice(), &ask) != IDLE {
            return false;
        }
        read_posture(&arsenal, k).is_valid() || !needs_context(&arsenal, k)
    })
}

/// `arsenal.idle_posture`.
pub(super) fn read_posture(arsenal: &Gd<Object>, k: &Keys) -> Callable {
    arsenal
        .get(&k.idle_posture)
        .try_to()
        .unwrap_or_else(|_| Callable::invalid())
}

/// `tick_needs_context` of the weapon in hand, whose arsenal has nobody to answer its posture.
fn needs_context(arsenal: &Gd<Object>, k: &Keys) -> bool {
    let Some(mut behaviour) =
        slot_of(arsenal, k).and_then(|slot| alive::<Object>(&slot, &k.behaviour))
    else {
        return true;
    };
    let hitscan = HITSCAN.extends(&behaviour);
    let own = if hitscan {
        HITSCAN.own(&behaviour)
    } else {
        BEHAVIOUR.own(&behaviour)
    };
    // Not looked at yet: the script reads its own chain once and keeps the answer.
    let known: i64 = read(&behaviour, &k.needs_context);
    if own != 0 || known < 0 {
        return behaviour.call(&k.tick_needs_context, &[]).booleanize();
    }
    if known == 1 {
        return true;
    }
    if !hitscan {
        return false;
    }
    let moving = behaviour
        .get(&k.state)
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|state| state.get(&"motion".to_variant()))
        .is_some_and(|motion| number(&motion) > 0.0);
    moving
        || alive::<Object>(arsenal, &k.spread_rules)
            .is_some_and(|rules| read(&rules, &k.enabled) || read(arsenal, &k.crosshair_cone))
}

fn number(of: &Variant) -> f64 {
    of.try_to::<f64>()
        .or_else(|_| of.try_to::<i64>().map(|whole| whole as f64))
        .unwrap_or_default()
}
