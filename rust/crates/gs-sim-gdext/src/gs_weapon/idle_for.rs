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
        let mut behaviour = alive::<Object>(&slot, &k.behaviour)?;
        let posture = gate
            && arsenal
                .get(&k.idle_posture)
                .try_to::<Callable>()
                .is_ok_and(|c| c.is_valid());
        if !posture {
            return Some(!behaviour.call(&k.needs_context, &[]).booleanize());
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
            _ => Some(!behaviour.call(&k.needs_context_posed, &[]).booleanize()),
        }
    })
}
