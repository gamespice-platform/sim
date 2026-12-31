//! Transfer a weapon's spread clocks between its behaviour and the resident player table.
use super::{arsenal::GSSimArsenalTurn, behaviour, uses::GSSimWeaponUse};
use crate::stock::Stock;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
use crate::{player_state::GSSimPlayerState, weapon::GSSimWeaponSpread};
use godot::prelude::*;

type Obj = Gd<Object>;
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal.gd", &["idle_recall"]);

/// A read takes a lent spread back first. The documented GDScript state
/// property and the native clock both address this one dictionary.
pub(crate) fn state(b: &Obj) -> Variant {
    static BEHAVIOUR: Stock = Stock::new("gs_weapon_behaviour.gd", &[]);
    if !BEHAVIOUR.extends(b) {
        return b.get("state");
    }
    if !b.get("_loan").is_nil() {
        recall(&mut b.clone());
    }
    let state = b.get("_state_store");
    if state.get_type() == VariantType::DICTIONARY {
        state
    } else {
        b.get("state")
    }
}

pub(super) fn apply(b: &mut Obj, shown: f64) {
    if !behaviour::hitscan(b, behaviour::NATIVE) {
        b.call("idle_native_took", &[shown.to_variant()]);
        return;
    }
    b.set("_shown_stale", &(shown == -2.0).to_variant());
    if shown != -2.0 {
        b.set("_shown", &shown.to_variant());
    }
}

fn take(b: &mut Obj) {
    let table = b.get("_loan");
    b.set("_loan", &Variant::nil());
    let Ok(mut table) = table.try_to::<Obj>() else {
        godot_warn!("The native table went away holding a weapon's spread state.");
        return;
    };
    let slot = b.get("_loan_slot").to::<i64>();
    let serial = b.get("_loan_serial").to::<i64>();
    let twin = b.get("_loan_twin");
    let state = state(b);
    #[cfg(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon"
    ))]
    let took = if let Ok(mut native) = table.clone().try_cast::<GSSimPlayerState>() {
        native
            .bind_mut()
            .take_spread(slot, serial, twin.to::<Gd<GSSimWeaponSpread>>(), state.to())
    } else {
        table
            .call("take_spread", &vslice![slot, serial, twin, state])
            .to::<PackedFloat64Array>()
    };
    #[cfg(not(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon"
    )))]
    let took = table
        .call("take_spread", &vslice![slot, serial, twin, state])
        .to::<PackedFloat64Array>();
    if took.is_empty() {
        godot_warn!("The native table no longer holds a lent spread state.");
        return;
    }
    if let Some(ran) = took.get(2) {
        b.set("_loan_ran", &(ran as i64).to_variant());
    }
    if took[0] != -1.0 {
        apply(b, took[0]);
    }
    if took.get(1) == Some(1.0) {
        apply(b, -2.0);
    }
}

pub(super) fn recall(b: &mut Obj) {
    if behaviour::own(b, behaviour::RECALL) {
        b.call("_recall", &[]);
    } else {
        take(b);
    }
}

fn take_back(arsenal: &mut Obj) {
    let lent = arsenal.get("_lent");
    let counted = arsenal.get("_lent_clock").booleanize();
    arsenal.set("_lent", &Variant::nil());
    arsenal.set("_lent_clock", &false.to_variant());
    let Ok(mut b) = lent.try_to::<Obj>() else {
        return;
    };
    if !b.get("_loan").is_nil() {
        recall(&mut b);
    }
    if counted {
        let held = arsenal.get("_held_ticks").to::<i64>() + b.get("_loan_ran").to::<i64>();
        arsenal.set("_held_ticks", &held.to_variant());
        b.set("_loan_ran", &0i64.to_variant());
    }
}

pub(crate) fn back(arsenal: &mut Obj) {
    if ARSENAL.own(arsenal) != 0 {
        arsenal.call("idle_recall", &[]);
    } else {
        take_back(arsenal);
    }
}

fn lend_stock(
    b: &mut Obj,
    table: &Variant,
    slot: i64,
    twin: &Variant,
    rest: bool,
    rate: i64,
) -> bool {
    let Ok(mut owner) = table.try_to::<Obj>() else {
        return false;
    };
    let state = state(b);
    #[cfg(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon"
    ))]
    let serial = if let Ok(mut native) = owner.clone().try_cast::<GSSimPlayerState>() {
        native.bind_mut().lend_spread(
            slot,
            twin.to::<Gd<GSSimWeaponSpread>>(),
            state.to(),
            rest,
            rate,
        )
    } else {
        owner
            .call("lend_spread", &vslice![slot, twin, state, rest, rate])
            .to::<i64>()
    };
    #[cfg(not(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon"
    )))]
    let serial = owner
        .call("lend_spread", &vslice![slot, twin, state, rest, rate])
        .to::<i64>();
    if serial == 0 {
        return false;
    }
    b.set("_loan_slot", &slot.to_variant());
    b.set("_loan_serial", &serial.to_variant());
    b.set("_loan_twin", twin);
    b.set("_loan_ran", &0i64.to_variant());
    b.set("_loan", table);
    true
}

pub(super) fn lend(
    b: &mut Obj,
    table: &Variant,
    slot: i64,
    twin: &Variant,
    rest: bool,
    rate: i64,
) -> bool {
    if behaviour::own(b, behaviour::LEND) {
        return b
            .call("lend", &vslice![table, slot, twin, rest, rate])
            .booleanize();
    }
    lend_stock(b, table, slot, twin, rest, rate)
}

#[godot_api(secondary)]
impl GSSimWeaponUse {
    #[func]
    fn recall(mut behaviour: Obj) {
        take(&mut behaviour);
    }

    #[func]
    fn lend(mut behaviour: Obj, table: Obj, slot: i64, twin: Obj, rest: bool, rate: i64) -> bool {
        lend_stock(
            &mut behaviour,
            &table.to_variant(),
            slot,
            &twin.to_variant(),
            rest,
            rate,
        )
    }
}

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn idle_recall(mut arsenal: Obj) {
        take_back(&mut arsenal);
    }
}
