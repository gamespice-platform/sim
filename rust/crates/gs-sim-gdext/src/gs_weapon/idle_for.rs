//! `GSWeaponArsenal.is_idle_for` of a command with no tick, so a rig's idle test needs no call into script.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::names::{alive, names, read};
use crate::stock::Stock;

names!(Keys {
    burst_left = "_burst_left",
    behaviour,
    buffer_until = "_buffer_until",
    buttons,
    charge_started = "_charge_started",
    current = "_current",
    disabled,
    idle_posture,
    lane_refresh,
    lane_row,
    ready = "_ready_for_use",
    reloading = "_reloading",
    revision_box = "_revision_box",
    slot,
    slots = "_slots",
    switch_done = "_switch_done_tick",
    needs_context = "tick_needs_context",
    needs_context_posed = "tick_needs_context_posed",
    needs_kept = "_needs_context",
    state,
    motion,
    spread_rules,
    enabled,
    crosshair_cone,
    next_use = "_next_use_tick",
    tick,
    sprinting,
    sprint_blocks_fire,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSWeaponArsenal.LANE_SLOT_REV`, `LANE_HAS_SLOT` and `LANE_NEEDS_POSED`.
const SLOT_REV: usize = 10;
const HAS_SLOT: usize = 11;
const NEEDS_POSED: usize = 13;

static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &["is_idle_for", "_idle_rest", "current"],
);

static HITSCAN: Stock = Stock::new(
    "gs_weapon_hitscan.gd",
    &["tick_needs_context", "_posture_provided", "_rules_object"],
);
static BEHAVIOUR: Stock = Stock::new("gs_weapon_behaviour.gd", &["tick_needs_context"]);

/// `behaviour.tick_needs_context()`. The class is asked until it has kept its answer, and always when it has its own.
fn needs_context(arsenal: &Gd<Object>, behaviour: &Gd<Object>, k: &Keys) -> bool {
    let hitscan = HITSCAN.extends(behaviour) && HITSCAN.own(behaviour) == 0;
    let plain = !hitscan && BEHAVIOUR.extends(behaviour) && BEHAVIOUR.own(behaviour) == 0;
    let kept: i64 = read(behaviour, &k.needs_kept);
    if kept < 0 || !(hitscan || plain) {
        return behaviour.clone().call(&k.needs_context, &[]).booleanize();
    }
    if plain || kept == 1 {
        return kept == 1;
    }
    let posed = arsenal
        .get(&k.idle_posture)
        .try_to::<Callable>()
        .is_ok_and(|c| c.is_valid());
    if posed {
        return false;
    }
    let moving = read::<VarDictionary>(behaviour, &k.state)
        .get(&k.motion.to_variant())
        .is_some_and(|v| {
            v.try_to::<f64>()
                .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
                .is_ok_and(|v| v > 0.0)
        });
    moving
        || alive::<Object>(arsenal, &k.spread_rules).is_some_and(|rules| {
            read::<bool>(&rules, &k.enabled) || arsenal.get(&k.crosshair_cone).booleanize()
        })
}

/// `GSWeaponCommand.BUTTON_ATTACK` and `BUTTON_FIRE_MODE`; `GSWeaponDef.Fire.BURST` and `CHARGE`.
const ATTACK: i64 = 1;
const FIRE_MODE: i64 = 1 << 12;
const BURST: i64 = 2;
const CHARGE: i64 = 3;

static COOLING: Stock = Stock::new("gs_weapon_arsenal.gd", &["is_cooling_for", "current"]);

/// `arsenal.is_cooling_for(command, ctx)`: a held trigger that only counts the cadence down. `None`: ask the class.
pub(super) fn cooling(
    arsenal: &Gd<Object>,
    command: &Gd<Object>,
    ctx: &Gd<Object>,
) -> Option<bool> {
    if !COOLING.extends(arsenal) || COOLING.own(arsenal) != 0 {
        return None;
    }
    KEYS.with(|k| {
        if !read::<bool>(arsenal, &k.ready)
            || read::<bool>(arsenal, &k.disabled)
            || read::<i64>(arsenal, &k.switch_done) >= 0
            || read::<i64>(ctx, &k.tick) >= read::<i64>(arsenal, &k.next_use)
            || read::<i64>(command, &k.buttons) & (ATTACK | FIRE_MODE) != ATTACK
            || (read::<bool>(ctx, &k.sprinting) && read::<bool>(ctx, &k.sprint_blocks_fire))
        {
            return Some(false);
        }
        super::turn::with(arsenal.clone(), |t| {
            Some(t.hand().is_some_and(|hand| {
                !matches!(t.mode(&hand), BURST | CHARGE)
                    && !needs_context(arsenal, &hand.behaviour, k)
            }))
        })
    })
}

/// Whether `arsenal` would only tick the weapon in hand. `None`: its class answers for itself, so ask it.
/// `gate` is `GSWeaponBehaviour.idle_gate` not being 0.
pub(super) fn answer(
    arsenal: &Gd<Object>,
    command: &Gd<Object>,
    previous: &Variant,
    gate: bool,
) -> Option<bool> {
    if ARSENAL.own(arsenal) != 0 {
        return None;
    }
    KEYS.with(|k| {
        if !read::<bool>(arsenal, &k.ready)
            || read::<bool>(arsenal, &k.disabled)
            || read::<i64>(command, &k.buttons) != 0
        {
            return Some(false);
        }
        let current: i64 = read(arsenal, &k.current);
        let wanted: i64 = read(command, &k.slot);
        if wanted > 0 && wanted != current {
            return Some(false);
        }
        let held_before = previous
            .try_to::<Gd<Object>>()
            .is_ok_and(|p| read::<i64>(&p, &k.buttons) != 0);
        if held_before
            || read::<i64>(arsenal, &k.switch_done) >= 0
            || read::<bool>(arsenal, &k.reloading)
            || read::<i64>(arsenal, &k.burst_left) > 0
            || read::<i64>(arsenal, &k.charge_started) >= 0
            || read::<i64>(arsenal, &k.buffer_until) >= 0
        {
            return Some(false);
        }
        let slots: AnyDictionary = arsenal.get(&k.slots).try_to().ok()?;
        let Some(slot) = slots
            .get(&current.to_variant())
            .and_then(|s| s.try_to::<Gd<Object>>().ok())
        else {
            return Some(false);
        };
        let behaviour = alive::<Object>(&slot, &k.behaviour)?;
        let posture = gate
            && arsenal
                .get(&k.idle_posture)
                .try_to::<Callable>()
                .is_ok_and(|c| c.is_valid());
        if !posture {
            return Some(!needs_context(arsenal, &behaviour, k));
        }
        let revision = arsenal
            .get(&k.revision_box)
            .try_to::<VarArray>()
            .ok()
            .and_then(|kept| kept.get(0))
            .and_then(|at| at.try_to::<i64>().ok())?;
        let mut row: PackedInt64Array = read(arsenal, &k.lane_row);
        if row.get(SLOT_REV) != Some(revision) {
            arsenal.clone().call(&k.lane_refresh, &[]);
            row = read(arsenal, &k.lane_row);
        }
        // What the lane row keeps per behaviour class; unknown asks the behaviour, as the script does.
        match (row.get(HAS_SLOT), row.get(NEEDS_POSED)) {
            (Some(1), Some(0)) => Some(true),
            (Some(1), Some(1)) => Some(false),
            _ => {
                let mut asked = behaviour;
                Some(!asked.call(&k.needs_context_posed, &[]).booleanize())
            }
        }
    })
}
