//! Fatal Contact's kill drops and map packs, one tick: who sweeps, what they take, and which drops have lain too long.
//! The pickup field's own prefilter and sweep are gs-loadout's.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{as_object, float, int, object};

/// `FcDrops.Kind.POINT`.
const POINT: i64 = 0;

/// Fatal Contact's drop tick. `drops` is fc_drops.gd.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcDrops {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcDrops {
    /// Respawns, the takers in reach sweeping, the old drops going. `reads` is the script's native roster reads.
    #[func]
    fn tick(&self, drops: Gd<Object>, mut reads: Gd<Object>, tick: i64, players: Variant) {
        crate::calls::hit("GSSimFcDrops.tick");
        let Some(mut field) = object(&drops, "field") else {
            return;
        };
        let no_drops = drops.get("_live").call("is_empty", &[]).booleanize();
        if no_drops && drops.get("_packs").call("is_empty", &[]).booleanize() {
            return;
        }
        // Respawns first, so a pack that comes back this tick can be taken this tick.
        field.call("tick", &[tick.to_variant()]);
        let mut drops = drops;
        drops.set("_tick_players", &players);
        let wants = field.get("wants_fn").try_to::<Callable>();
        if wants.map_or(true, |f| !f.is_valid()) {
            let ours = self.to_gd().callable("wants").bindv(&varray![drops]);
            field.set("wants_fn", &ours.to_variant());
        }
        let ids = reads.call("standing", std::slice::from_ref(&players));
        let at = reads.call("standing_at", &[]);
        let (Ok(ids), Ok(stands)) = (
            ids.try_to::<PackedInt32Array>(),
            at.try_to::<PackedVector3Array>(),
        ) else {
            return;
        };
        let near = field.call("reachers", &[at, tick.to_variant()]);
        let near = near.try_to::<PackedInt32Array>().unwrap_or_default();
        for &i in near.as_slice() {
            let i = i as usize;
            let (Some(&id), Some(&stand)) = (ids.as_slice().get(i), stands.as_slice().get(i)) else {
                continue;
            };
            let id = i64::from(id);
            let key = id.to_variant();
            let mut entry = players.call("get", std::slice::from_ref(&key));
            if entry.get_type() != VariantType::DICTIONARY {
                let wrapped = vdict! { "position": stand, "player": entry };
                entry = wrapped.to_variant();
                players
                    .clone()
                    .call("set", &[key.clone(), entry.clone()]);
            }
            let swept = field.call("sweep", &[key.clone(), stand.to_variant(), tick.to_variant()]);
            let Ok(swept) = swept.try_to::<AnyArray>() else {
                continue;
            };
            if swept.is_empty() {
                continue;
            }
            let entry = entry.to::<AnyDictionary>();
            for pickup in swept.iter_shared() {
                if let Some(pickup) = as_object(&pickup) {
                    take(&mut drops, &entry, id, pickup);
                }
            }
        }
        if let Some(mut deadlines) = object(&drops, "_deadlines") {
            let due = deadlines.call("due", &[tick.to_variant()]);
            if let Ok(due) = due.try_to::<AnyArray>() {
                for drop_id in due.iter_shared() {
                    forget(&mut drops, int(&drop_id), 0);
                }
            } else if let Ok(due) = due.try_to::<PackedInt64Array>() {
                for &drop_id in due.as_slice() {
                    forget(&mut drops, drop_id, 0);
                }
            } else if let Ok(due) = due.try_to::<PackedInt32Array>() {
                for &drop_id in due.as_slice() {
                    forget(&mut drops, i64::from(drop_id), 0);
                }
            }
        }
    }

    /// The field's wants_fn: whether `taker` wants `pickup`.
    #[func]
    fn wants(&self, taker: i64, pickup: Gd<Object>, drops: Gd<Object>) -> bool {
        let item = pickup.get("item_id").to_string();
        if item != "health" && item != "ammo_pack" {
            return true;
        }
        let entry = drops
            .get("_tick_players")
            .call("get", &[taker.to_variant()]);
        if entry.is_nil() {
            return false;
        }
        let health = item == "health";
        // A sweeper given whole (a suite's) says it itself; a player is asked.
        if let Ok(entry) = entry.try_to::<AnyDictionary>() {
            let key = if health { "hurt" } else { "needs_ammo" };
            if let Some(said) = entry.get(key) {
                return said.booleanize();
            }
            return entry.get("player").is_some_and(|p| lacks(&p, health));
        }
        lacks(&entry, health)
    }
}

/// Whether the player is hurt (`health`), or short of ammo.
fn lacks(player: &Variant, health: bool) -> bool {
    let Some(mut player) = as_object(player) else {
        return false;
    };
    if !health {
        return player.call("needs_ammo", &[]).booleanize();
    }
    object(&player, "health")
        .is_some_and(|h| float(&h.get("health")) < float(&h.get("max_health")))
}

/// Gives by the sweeper's own Callable under `key`, else to its player.
fn give(entry: &AnyDictionary, key: &str, amount: f64) -> bool {
    if let Some(given) = entry.get(key) {
        if let Ok(given) = given.try_to::<Callable>() {
            given.call(&[amount.to_variant()]);
        }
        return true;
    }
    let Some(mut player) = entry.get("player").and_then(|p| as_object(&p)) else {
        return false;
    };
    if key == "ammo" {
        player.call("refill_ammo", &[amount.to_variant()]);
    } else if let Some(mut health) = object(&player, "health") {
        health.call("heal", &[amount.to_variant()]);
    }
    true
}

fn take(drops: &mut Gd<Object>, entry: &AnyDictionary, id: i64, pickup: Gd<Object>) {
    let item = pickup.get("item_id").to_string();
    let count = int(&pickup.get("count"));
    if pickup.has_meta("pack") {
        let index = pickup.get_meta("pack");
        let pack = drops.get("_packs").call("get", &[index]);
        let pack_id = int(&pack.call("get", &["id".to_variant()]));
        if item == "ammo_pack" {
            let share = float(&drops.get("pack_ammo_share"));
            give(entry, "ammo", share);
        } else {
            give(entry, "heal", count as f64);
        }
        drops.emit_signal("taken", &[pack_id.to_variant(), id.to_variant()]);
        drops.call("mirror_taken", &[pack_id.to_variant(), id.to_variant()]);
        return;
    }
    let drop_id = if pickup.has_meta("drop_id") {
        int(&pickup.get_meta("drop_id"))
    } else {
        0
    };
    if item == "point" {
        let mut points = drops.get("points");
        let key = id.to_variant();
        let had = int(&points.call("get", &[key.clone(), 0.to_variant()]));
        points.call("set", &[key.clone(), (had + count).to_variant()]);
        drops.emit_signal("points_collected", &[key, count.to_variant()]);
    } else {
        give(entry, "heal", count as f64);
    }
    forget(drops, drop_id, id);
}

fn forget(drops: &mut Gd<Object>, id: i64, taker: i64) {
    let key = id.to_variant();
    let mut live = drops.get("_live");
    let entry = live.call("get", std::slice::from_ref(&key));
    let Ok(entry) = entry.try_to::<AnyDictionary>() else {
        return;
    };
    if entry.is_empty() {
        return;
    }
    live.call("erase", std::slice::from_ref(&key));
    if let Some(mut deadlines) = object(drops, "_deadlines") {
        deadlines.call("clear", std::slice::from_ref(&key));
    }
    if let Some(mut field) = object(drops, "field") {
        if let Some(mut pickup) = entry.get("pickup").and_then(|p| as_object(&p)) {
            // Out of the field now, not at the end of the frame: a server runs several ticks in one frame, and a pickup
            // still in the field's list after queue_free is swept again as a freed object.
            field.call("remove_child", &[pickup.to_variant()]);
            pickup.call("queue_free", &[]);
        }
        field.call("refresh", &[]);
    }
    drops.emit_signal("taken", &[key.clone(), taker.to_variant()]);
    drops.call("mirror_taken", &[key, taker.to_variant()]);
}
