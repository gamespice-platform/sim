//! Fatal Contact's kill drops and map packs, one tick: who sweeps, what they take, and which drops have lain too long.
//! The pickup field's own prefilter and sweep are gs-loadout's.

use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::prelude::*;

use super::{as_object, float, int, object};

/// `FcDrops.Kind.POINT`.
const POINT: i64 = 0;
const HEALTH: i64 = 1;
const AMMO: i64 = 2;

/// Fatal Contact's drop tick. `drops` is fc_drops.gd.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcDrops {
    _base: Base<RefCounted>,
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
            let ours = self.to_gd().callable("wants").bindv(&varray![&drops]);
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
            let (Some(&id), Some(&stand)) = (ids.as_slice().get(i), stands.as_slice().get(i))
            else {
                continue;
            };
            let id = i64::from(id);
            let key = id.to_variant();
            let mut entry = players.call("get", std::slice::from_ref(&key));
            if entry.get_type() != VariantType::DICTIONARY {
                let wrapped = vdict! { "position" => stand, "player" => &entry };
                entry = wrapped.to_variant();
                players.clone().call("set", &[key.clone(), entry.clone()]);
            }
            let swept = field.call(
                "sweep",
                &[key.clone(), stand.to_variant(), tick.to_variant()],
            );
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

    /// A drop the server says is gone: flown to its taker and counted, or simply gone.
    #[func]
    fn mirror_taken(&self, mut drops: Gd<Object>, id: i64, taker: i64) {
        crate::calls::hit("GSSimFcDrops.mirror_taken");
        mirror_taken(&mut drops, id, taker);
    }

    /// The frame of the drawn drops: the rows age and move them, a taken one flies to where its taker is.
    #[func]
    fn frame(&self, mut drops: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcDrops.frame");
        let drawn = drops.get("_drawn");
        if drawn.call("is_empty", &[]).booleanize() {
            drops.call("set_process", &[false.to_variant()]);
            return;
        }
        let Some(mut rows) = object(&drops, "_rows") else {
            return;
        };
        let taken = rows.call("step", &[delta.to_variant()]);
        let taken = taken.try_to::<PackedInt64Array>().unwrap_or_default();
        let position_of = drops.get("position_of").try_to::<Callable>().ok();
        for &[id, taker] in taken.as_slice().as_chunks::<2>().0 {
            let target = position_of
                .as_ref()
                .filter(|of| of.is_valid())
                .map_or(Variant::nil(), |of| of.call(&[taker.to_variant()]));
            if !target.is_nil() && rows.call("fly", &[id.to_variant(), target]).booleanize() {
                continue;
            }
            let key = id.to_variant();
            let entry = drawn.call("get", std::slice::from_ref(&key));
            if let Ok(entry) = entry.try_to::<VarDictionary>() {
                give_back(&drops, &entry);
            }
            drawn.call("erase", &[key]);
            rows.call("remove", &[id.to_variant()]);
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

/// Whether the drops' tick has anything to do: with no live drop and no pack it returns before reading its players.
pub(super) fn has_work(drops: &Gd<Object>) -> bool {
    let some = |name: &str| !drops.get(name).call("is_empty", &[]).booleanize();
    drops.get("is_authority").booleanize()
        && object(drops, "field").is_some()
        && (some("_live") || some("_packs"))
}

/// The living players of `state` (GSSimPlayerState) that may have a pickup in reach, lowest id first; nil when the
/// field cannot say, and the game hands over everybody.
pub(super) fn takers_in(drops: &Gd<Object>, state: Variant, tick: Variant) -> Variant {
    let Some(mut field) = object(drops, "field") else {
        return Variant::nil();
    };
    if !field.has_method("names_takers") || !field.call("names_takers", &[]).booleanize() {
        return Variant::nil();
    }
    let named = field.call("takers_in", &[state, tick]);
    let Ok(mut named) = named.try_to::<PackedInt64Array>() else {
        return Variant::nil();
    };
    named.as_mut_slice().sort_unstable();
    named.to_variant()
}

/// Whether the player is hurt (`health`), or short of ammo.
fn lacks(player: &Variant, health: bool) -> bool {
    let Some(player) = as_object(player) else {
        return false;
    };
    if !health {
        return super::asks::needs_ammo(&player);
    }
    object(&player, "health").is_some_and(|h| float(&h.get("health")) < float(&h.get("max_health")))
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
        mirror_taken(drops, pack_id, id);
        return;
    }
    let drop_id = if pickup.has_meta("drop_id") {
        int(&pickup.get_meta("drop_id"))
    } else {
        0
    };
    if item == "point" {
        let points = drops.get("points");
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
    let live = drops.get("_live");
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
    mirror_taken(drops, id, taker);
}

fn mirror_taken(drops: &mut Gd<Object>, id: i64, taker: i64) {
    let key = id.to_variant();
    let known = drops.get("_known");
    let had = known.call("get", std::slice::from_ref(&key));
    known.call("erase", std::slice::from_ref(&key));
    // The authority counted it when it was taken; a client counts what TAKEN tells it.
    if taker != 0
        && !drops.get("is_authority").booleanize()
        && let Ok(had) = had.try_to::<VarDictionary>()
        && had.get("kind").is_some_and(|kind| int(&kind) == POINT)
    {
        let points = drops.get("points");
        let taker = taker.to_variant();
        let before = int(&points.call("get", &[taker.clone(), 0.to_variant()]));
        let value = had.get("value").map_or(0, |v| int(&v));
        points.call("set", &[taker, (before + value).to_variant()]);
    }
    let drawn = drops.get("_drawn");
    let entry = drawn.call("get", std::slice::from_ref(&key));
    let Ok(mut entry) = entry.try_to::<VarDictionary>() else {
        return;
    };
    if entry.is_empty() {
        return;
    }
    let rows = object(drops, "_rows");
    if taker == 0 {
        give_back(drops, &entry);
        drawn.call("erase", std::slice::from_ref(&key));
        if let Some(mut rows) = rows {
            rows.call("remove", &[key]);
        }
        return;
    }
    entry.set("taker", taker);
    entry.set("age", 0.0);
    if let Some(mut rows) = rows {
        rows.call("take", &[key, taker.to_variant()]);
    }
}

/// Parks a drawn drop's model for the next one of its kind, or frees it.
fn give_back(drops: &Gd<Object>, entry: &VarDictionary) {
    let Some(Ok(mut node)) = entry.get("node").map(|node| node.try_to::<Gd<Node3D>>()) else {
        return;
    };
    let kind = entry.get("kind").map_or(POINT, |kind| int(&kind));
    let spares = drops.get(match kind {
        HEALTH => "_spare_health",
        AMMO => "_spare_ammo",
        _ => "_spare_points",
    });
    // Constants of the field's script: `Object::get` does not see them.
    let Some(script) = drops.get_script() else {
        return;
    };
    let constants = script.get_script_constant_map();
    let pool = constants
        .get("FcHitchCvars")
        .and_then(|cvars| as_object(&cvars))
        .is_some_and(|cvars| cvars.get("drop_pool").booleanize());
    let keep = constants.get("SPARES_KEEP").map_or(0, |keep| int(&keep));
    let ours = node
        .get_parent()
        .is_some_and(|parent| parent.instance_id() == drops.instance_id());
    if !pool || !ours || int(&spares.call("size", &[])) >= keep {
        node.queue_free();
    } else {
        node.set_visible(false);
        spares.call("append", &[node.to_variant()]);
    }
}
