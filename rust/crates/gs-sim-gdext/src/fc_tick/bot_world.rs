//! What a bot asks of its world and of FcBots every tick (fc_bots_world_nav.gd, fc_bots.gd, fc_bot_contacts.gd), and the
//! profiling probe, which is called only while something reads it.

use godot::prelude::*;

use super::{int, object};
use crate::names::{held, names, read, write};
use crate::stock::Stock;

static WORLD: Stock = Stock::new("gs_bot_world.gd", &["table"]);

names!(Names {
    add,
    contact_table,
    contacts_version,
    enabled,
    interval,
    surf_for_map,
    table,
    timeline = "FcLoadTimeline",
    tracing,
    version,
    every = "_every",
    sim = "_sim",
    slow_tick_usec,
    surf_now = "_surf_now",
    surf_tick = "_surf_tick",
    tabled = "_table",
    tabled_tick = "_tabled_tick",
    tier_on = "_tier_on",
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// Whether any bot may coast at all: think rates above 1, or the think tiers on.
pub(super) fn coasting_on(bots: &Gd<Object>) -> bool {
    NAMES.with(|k| int(&bots.get(&k.every)) > 1 || bots.get(&k.tier_on).booleanize())
}

/// The map's surf pilot as it was at the first ask of `tick`. The world's `surf_for_map` hook is asked once a tick.
pub(crate) fn surf_at(world: &Gd<Object>, tick: i64) -> Option<Gd<Object>> {
    NAMES.with(|k| {
        let mut world = world.clone();
        if tick < 0 || int(&world.get(&k.surf_tick)) != tick {
            write(&mut world, &k.surf_tick, tick);
            let now = world.call(&k.surf_for_map, &[]);
            world.set(&k.surf_now, &now);
        }
        held(&world, &k.surf_now)
    })
}

/// GSBotWorld.table: the contact table of this contacts version, if one was handed. A world with a `table` of its own is
/// asked.
pub(super) fn table(world: &Gd<Object>) -> Option<Gd<Object>> {
    NAMES.with(|k| {
        if WORLD.own(world) != 0 {
            return super::as_object(&world.clone().call(&k.table, &[]));
        }
        held::<Object>(world, &k.contact_table)
            .filter(|table| table.get(&k.version) == world.get(&k.contacts_version))
    })
}

/// The world's table when it is the one gs-sim filled for this tick in `contacts` (FcBotContacts).
pub(super) fn filled_table(contacts: &Gd<Object>, world: &Gd<Object>) -> Option<Gd<Object>> {
    NAMES.with(|k| {
        held::<Object>(contacts, &k.sim)?;
        let filled = held::<Object>(contacts, &k.tabled)?;
        (contacts.get(&k.tabled_tick) == filled.get(&k.version)
            && table(world).is_some_and(|now| now == filled))
        .then_some(filled)
    })
}

/// FcFrameProbe.add, called only while a recording, the slow-tick report, the frame cost or the load timeline reads it.
pub(super) fn probe_add(probe: &Gd<Object>, cost: &Gd<Object>, section: &str, since: i64) {
    NAMES.with(|k| {
        let on = read::<f64>(probe, &k.interval) > 0.0
            || read::<i64>(probe, &k.slow_tick_usec) > 0
            || read::<bool>(cost, &k.enabled)
            || held::<Object>(probe, &k.timeline).is_some_and(|line| read(&line, &k.tracing));
        if on {
            probe.clone().call(
                &k.add,
                &[StringName::from(section).to_variant(), since.to_variant()],
            );
        }
    });
}

/// The native loops a roster script made (`_native`), or its `ready`'s answer while there are none yet.
pub(super) fn made(roster: &mut Gd<Object>) -> Option<Gd<Object>> {
    object(roster, "_native").or_else(|| super::as_object(&roster.call("ready", &[])))
}
