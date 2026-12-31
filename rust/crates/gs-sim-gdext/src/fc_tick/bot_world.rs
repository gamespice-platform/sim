//! What a bot asks of its world and of FcBots every tick (fc_bots_world_nav.gd, fc_bots.gd, fc_bot_contacts.gd).

use godot::prelude::*;

use super::{int, object};
use crate::names::{held, names, write};
use crate::stock::Stock;

static WORLD: Stock = Stock::new("gs_bot_world.gd", &["table"]);
static FC: Stock = Stock::new("fc_bots_world_nav.gd", &["surf_for_map"]);

names!(Names {
    contact_table,
    contacts_version,
    table,
    version,
    every = "_every",
    sim = "_sim",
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
            let now = pilot(&mut world);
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

/// The native loops a roster script made (`_native`), or its `ready`'s answer while there are none yet.
pub(super) fn made(roster: &mut Gd<Object>) -> Option<Gd<Object>> {
    static READS: crate::stock::Stock = crate::stock::Stock::new("fc_roster_reads.gd", &["ready"]);
    static WALK: crate::stock::Stock = crate::stock::Stock::new("fc_roster_walk.gd", &["ready"]);
    if let Some(known) = object(roster, "_native") {
        return Some(known);
    }
    if READS.extends(roster) && READS.own(roster) == 0 {
        let mut port = roster
            .get("_port_reads")
            .try_to::<Gd<super::late::GSSimFcLate>>()
            .ok()?;
        return super::as_object(&port.bind_mut().roster_ready(roster.clone()));
    }
    if WALK.extends(roster) && WALK.own(roster) == 0 {
        if roster.get("_missing").booleanize() {
            return None;
        }
        let mut native = crate::roster_walk::GSSimRosterWalk::new_gd();
        let mut rows = native.bind_mut();
        rows.setup(Callable::invalid());
        rows.rules(2, 1 << 8);
        drop(rows);
        roster.set("_native", &native.to_variant());
        return Some(native.upcast());
    }
    super::as_object(&roster.call("ready", &[]))
}

pub(super) fn pilot(world: &mut Gd<Object>) -> Variant {
    if FC.own(world) != 0
        && !world
            .get_script()
            .is_some_and(|s| s.get_path().to_string().ends_with("/fc_bots_world.gd"))
    {
        return world.call("surf_for_map", &[]);
    }
    let Some(ways) =
        object(world, "_ways").and_then(|o| o.try_cast::<super::bot_nav::GSSimFcBotNav>().ok())
    else {
        return world.call("surf_for_map", &[]);
    };
    let surf = ways.bind().surf(world.clone());
    surf.to_variant()
}
