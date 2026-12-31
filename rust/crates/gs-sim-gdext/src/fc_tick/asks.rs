//! What the tick asks of the match, the net, an arsenal and a player's row: one place for every walk that needs it.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::{as_object, float, global, int, object};
use crate::net_tables::ticks_per_snapshot;
use crate::stock::Stock;

/// `GSMatch.State`.
const COUNTDOWN: i64 = 2;
const INTERMISSION: i64 = 4;
const MATCH_END: i64 = 5;

/// Whether combat is held: the round waits to go live with everyone held still, or it is over. The match-end and
/// intermission states always hold every living body, or bots go on fighting under the vote panel.
pub(super) fn frozen(game: &Gd<Object>) -> bool {
    let Some(round) = object(game, "match_node") else {
        return false;
    };
    match int(&round.get("state")) {
        MATCH_END | INTERMISSION => true,
        COUNTDOWN => object(&round, "rules")
            .is_some_and(|rules| rules.get("freeze_during_countdown").booleanize()),
        _ => false,
    }
}

/// Whether the tick being simulated ends in a snapshot. True without a net, or under one that cannot say.
pub(crate) fn snapshot_due(bridge: &Variant) -> bool {
    let Some(net) = as_object(bridge).and_then(|bridge| object(&bridge, "net")) else {
        return true;
    };
    let Some(config) = object(&net, "config") else {
        return true;
    };
    let period = ticks_per_snapshot(&config);
    (config.get("stagger_snapshots").booleanize() && period > 1)
        || int(&net.get("_ticks_since_snapshot")) + 1 >= period
}

/// Whether nobody reads the pull of `net` (a player's net behaviour) on a tick that is not `due`: a bot has no client to
/// send owner-only state to.
fn unread(net: &Gd<Object>) -> bool {
    net.get("skip_idle_pull").booleanize()
        && object(net, "identity").is_some_and(|identity| {
            identity.get("is_authoritative").booleanize()
                && int(&identity.get("owner_peer_id")) == 0
        })
}

/// Whether the pull of all players should take `net` on `tick`: the server's copy, not yet pulled, read by somebody.
pub(super) fn wants_pull(net: &Gd<Object>, tick: i64, due: bool) -> bool {
    object(net, "player").is_some()
        && int(&net.get("_batched_tick")) != tick
        && object(net, "identity")
            .is_some_and(|identity| identity.get("is_authoritative").booleanize())
        && (due || !unread(net))
}

/// Whether `net` pulling alone is read by anybody this tick.
pub(crate) fn pulls_now(net: &Gd<Object>) -> bool {
    let bridge = net.get("bridge");
    as_object(&bridge).is_none() || !unread(net) || snapshot_due(&bridge)
}

/// Whether any carried weapon's reserve is below its cap: an ammo pack is left for someone who needs it.
pub(super) fn needs_ammo(player: &Gd<Object>) -> bool {
    let Some(mut arsenal) = object(player, "arsenal") else {
        return false;
    };
    static ARSENAL: Stock = Stock::new("gs_weapon_arsenal_state.gd", &["ammo", "slots", "slot_at"]);
    static AMMO: Stock = Stock::new("gs_weapon_ammo.gd", &["count"]);
    if ARSENAL.extends(&arsenal)
        && ARSENAL.own(&arsenal) == 0
        && let Some(ammo) = object(&arsenal, "_ammo")
        && AMMO.own(&ammo) == 0
        && let Ok(slots) = arsenal.get("_slots").try_to::<AnyDictionary>()
        && let Ok(pools) = ammo.get("_pools").try_to::<AnyDictionary>()
    {
        return slots.iter_shared().any(|(_, value)| {
            let Some(def) = as_object(&value).and_then(|held| object(&held, "def")) else {
                return false;
            };
            let kind = def.get("ammo_type");
            let most = float(&def.get("reserve_max"));
            let cap = if most > 0.0 {
                most
            } else {
                float(&def.get("reserve"))
            };
            int(&def.get("cost_per_use")) > 0
                && !kind.stringify().is_empty()
                && !def.get("infinite_reserve").booleanize()
                && pools.get(&kind).map_or(0.0, |v| float(&v)) < cap
        });
    }
    let Some(mut ammo) = as_object(&arsenal.call("ammo", &[])) else {
        return false;
    };
    let slots = arsenal.call("slots", &[]);
    let Ok(slots) = slots.try_to::<AnyArray>() else {
        return false;
    };
    slots.iter_shared().any(|slot| {
        let held = as_object(&arsenal.call("slot_at", &[slot]));
        let Some(def) = held.and_then(|held| object(&held, "def")) else {
            return false;
        };
        let kind = def.get("ammo_type");
        // `GSWeaponDef.uses_ammo` and `reserve_cap`: no cap of its own is the reserve it starts with.
        let most = float(&def.get("reserve_max"));
        let cap = if most > 0.0 {
            most
        } else {
            float(&def.get("reserve"))
        };
        int(&def.get("cost_per_use")) > 0
            && !kind.stringify().is_empty()
            && !def.get("infinite_reserve").booleanize()
            && float(&ammo.call("count", &[kind])) < cap
    })
}

/// `GSHealth.tick` for a tick at or past `regen_at`: the row steps and the node takes its health.
pub(crate) fn step_regen(row: &mut Gd<Object>, tick: i64, delta: f64) {
    let (Some(mut table), Some(mut health)) = (object(row, "_table"), object(row, "_health"))
    else {
        return;
    };
    if let Some(mut vitals) = object(row, "FcNativeVitals") {
        super::bot_commands::count(&mut vitals, "steps", 1);
    }
    let slot = row.get("slot");
    #[cfg(all(feature = "players", feature = "events"))]
    let mut native = table
        .clone()
        .try_cast::<crate::player_state::GSSimPlayerState>()
        .ok();
    let args = [slot.clone(), tick.to_variant(), delta.to_variant()];
    #[cfg(all(feature = "players", feature = "events"))]
    let level = if let Some(native) = native.as_mut() {
        native
            .bind_mut()
            .step_regen(int(&slot), tick, delta)
            .to_variant()
    } else {
        table.call("step_regen", &args)
    };
    #[cfg(not(all(feature = "players", feature = "events")))]
    let level = table.call("step_regen", &args);
    let before = float(&health.get("health"));
    if float(&level) > before {
        // `GSHealth.regen_to`; its healed signal pushes the vitals, which asks for the next due tick.
        if health.get("alive").booleanize() {
            let healed = (float(&level) - before).to_variant();
            health.set("health", &level);
            health.emit_signal("healed", &[healed, 0.to_variant()]);
        }
    } else {
        #[cfg(all(feature = "players", feature = "events"))]
        let next = if let Some(native) = native {
            native.bind().regen_at(int(&slot)).to_variant()
        } else {
            table.call("regen_at", &[slot])
        };
        #[cfg(not(all(feature = "players", feature = "events")))]
        let next = table.call("regen_at", &[slot]);
        row.set("regen_at", &next);
    }
}

/// The avatar's cvars (`game/fc_player_tunables.gd`, statics).
pub(crate) fn tunables() -> Option<Gd<Object>> {
    global("res://game/fc_player_tunables.gd")
}
