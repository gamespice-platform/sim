//! Fatal Contact's kill drops and map packs, one tick: who sweeps, what they take, and which drops have lain too long.
//! The pickup field's own prefilter and sweep are gs-loadout's.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::builtin::AnyArray;
use godot::classes::{INode, Node, Node3D};
use godot::prelude::*;

use super::{as_object, float, int, object};
use crate::deadlines::GSSimDeadlines;
#[cfg(feature = "present")]
use crate::drop_rows::GSSimDropRows;
use crate::pickup_field;
mod scatter;

pub(super) fn on_kill(
    drops: &mut Gd<Object>,
    origin: Vector3,
    critical: bool,
    tick: i64,
    seed: i64,
) {
    static DROPS: Stock = Stock::new("fc_drops.gd", &["on_kill", "_spawn", "_on_floor"]);
    if !DROPS.extends(drops) || DROPS.own(drops) != 0 {
        drops.call("on_kill", vslice![origin, critical, tick, seed]);
        return;
    }
    scatter::stock(drops, origin, critical, tick, seed);
}
use crate::player_state::GSSimPlayerState;
use crate::stock::Stock;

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
    pub(crate) fn tick(
        &self,
        drops: Gd<Object>,
        mut reads: Gd<Object>,
        tick: i64,
        players: Variant,
    ) {
        crate::calls::hit("GSSimFcDrops.tick");
        let Some(mut field) = object(&drops, "field") else {
            return;
        };
        let no_drops = drops.get("_live").call("is_empty", &[]).booleanize();
        if no_drops && drops.get("_packs").call("is_empty", &[]).booleanize() {
            return;
        }
        // Respawns first, so a pack that comes back this tick can be taken this tick.
        pickup_field::respawn(&mut field, tick);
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
        let near = pickup_field::reachers(&mut field, stands.clone(), tick);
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
            let swept = pickup_field::sweep(&mut field, id, stand, tick);
            if swept.is_empty() {
                continue;
            }
            let entry = entry.to::<AnyDictionary>();
            for pickup in &swept {
                if let Some(pickup) = as_object(pickup) {
                    take(&mut drops, &entry, id, pickup);
                }
            }
        }
        if let Some(mut deadlines) = object(&drops, "_deadlines") {
            let due = if let Ok(rows) = deadlines.clone().try_cast::<GSSimDeadlines>() {
                rows.bind().due(tick).to_variant()
            } else {
                deadlines.call("due", &[tick.to_variant()])
            };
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

    /// Drop `id` is drawn by `model`, over where it fell `from`. A map's pack is bigger than a kill's drop: it is
    /// something to walk to across a room. Its burst, settling and flight step from now on, by a child of `drops` made
    /// with the first one.
    #[func]
    fn show(&self, mut drops: Gd<Node>, mut model: Gd<Node3D>, pack: bool, from: Vector3) {
        crate::calls::hit("GSSimFcDrops.show");
        show(&mut drops, &mut model, pack, from);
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

fn show(drops: &mut Gd<Node>, model: &mut Gd<Node3D>, pack: bool, from: Vector3) {
    if pack {
        model.set_scale(Vector3::ONE * 2.2);
    }
    if model.get_parent().is_none() {
        drops.add_child(&*model);
    }
    model.set_global_position(from + Vector3::UP);
    if let Some(mut frame) = drops.get_node_or_null(DROP_FRAME) {
        frame.set_process(true);
        return;
    }
    let mut frame = GSSimFcDropFrame::new_alloc();
    frame.set_name(DROP_FRAME);
    drops.add_child(&frame);
}
/// The name of the node that steps the drawn drops.
const DROP_FRAME: &str = "DropFrame";

/// The frame of the drawn drops: a child of fc_drops.gd that ages and moves its rows, a taken one flying to where its
/// taker is. It is told to process with a drop's drawing, and stops by itself once none is drawn.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcDropFrame {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimFcDropFrame {
    fn process(&mut self, delta: f64) {
        let Some(drops) = self.base().get_parent() else {
            return;
        };
        if !fly(&drops.upcast::<Object>(), delta) {
            self.base_mut().set_process(false);
        }
    }
}

/// One frame of the drawn drops; false when none is drawn.
fn fly(drops: &Gd<Object>, delta: f64) -> bool {
    let drawn = drops.get("_drawn");
    if drawn.call("is_empty", &[]).booleanize() {
        return false;
    }
    #[cfg(feature = "present")]
    let Some(mut rows) = rows(drops) else {
        return true;
    };
    #[cfg(not(feature = "present"))]
    let Some(mut rows) = object(drops, "_rows") else {
        return true;
    };
    #[cfg(feature = "present")]
    let taken = rows.bind_mut().step(delta);
    #[cfg(not(feature = "present"))]
    let taken = rows
        .call("step", &[delta.to_variant()])
        .try_to::<PackedInt64Array>()
        .unwrap_or_default();
    let position_of = drops.get("position_of").try_to::<Callable>().ok();
    for &[id, taker] in taken.as_slice().as_chunks::<2>().0 {
        let target = position_of
            .as_ref()
            .filter(|of| of.is_valid())
            .map_or(Variant::nil(), |of| of.call(&[taker.to_variant()]));
        #[cfg(feature = "present")]
        if let Ok(at) = target.try_to::<Vector3>()
            && rows.bind_mut().fly(id, at)
        {
            continue;
        }
        #[cfg(not(feature = "present"))]
        if !target.is_nil() && rows.call("fly", &[id.to_variant(), target]).booleanize() {
            continue;
        }
        let key = id.to_variant();
        let entry = drawn.call("get", std::slice::from_ref(&key));
        if let Ok(entry) = entry.try_to::<VarDictionary>() {
            give_back(drops, &entry);
        }
        drawn.call("erase", &[key]);
        #[cfg(feature = "present")]
        rows.bind_mut().remove(id);
        #[cfg(not(feature = "present"))]
        rows.call("remove", &[id.to_variant()]);
    }
    true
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
    let Ok(state) = state.try_to::<Gd<GSSimPlayerState>>() else {
        return Variant::nil();
    };
    let Some(mut named) = pickup_field::takers(&mut field, state, int(&tick)) else {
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
        super::game::refill(&mut player, amount);
    } else if let Some(mut health) = object(&player, "health") {
        crate::gs_combat::healths::heal(&mut health, amount, 0);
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
        if let Ok(mut rows) = deadlines.clone().try_cast::<GSSimDeadlines>() {
            rows.bind_mut().clear(id);
        } else {
            deadlines.call("clear", std::slice::from_ref(&key));
        }
    }
    if let Some(mut field) = object(drops, "field") {
        if let Some(mut pickup) = entry.get("pickup").and_then(|p| as_object(&p)) {
            // Out of the field now, not at the end of the frame: a server runs several ticks in one frame, and a pickup
            // still in the field's list after queue_free is swept again as a freed object.
            field.call("remove_child", &[pickup.to_variant()]);
            pickup.call("queue_free", &[]);
        }
        pickup_field::refresh(&mut field);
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
    #[cfg(feature = "present")]
    let rows = rows(drops);
    #[cfg(not(feature = "present"))]
    let rows = object(drops, "_rows");
    if taker == 0 {
        give_back(drops, &entry);
        drawn.call("erase", std::slice::from_ref(&key));
        if let Some(mut rows) = rows {
            #[cfg(feature = "present")]
            rows.bind_mut().remove(id);
            #[cfg(not(feature = "present"))]
            rows.call("remove", &[key]);
        }
        return;
    }
    entry.set("taker", taker);
    entry.set("age", 0.0);
    if let Some(mut rows) = rows {
        #[cfg(feature = "present")]
        rows.bind_mut().take(id, taker);
        #[cfg(not(feature = "present"))]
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
    let pool = crate::stock::script_constant(&script, "FcHitchCvars")
        .and_then(|cvars| as_object(&cvars))
        .is_some_and(|cvars| cvars.get("drop_pool").booleanize());
    let keep = crate::stock::script_constant(&script, "SPARES_KEEP").map_or(0, |keep| int(&keep));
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

#[cfg(feature = "present")]
fn rows(drops: &Gd<Object>) -> Option<Gd<GSSimDropRows>> {
    drops.get("_rows").try_to().ok()
}
static DROPS: Stock = Stock::new(
    "fc_drops.gd",
    &["mirror_drop", "mirror_taken", "_take_model"],
);
pub(crate) fn received(
    drops: &mut Gd<Object>,
    id: i64,
    kind: i64,
    at: Vector3,
    from: Vector3,
    value: i64,
) {
    if !DROPS.extends(drops) || DROPS.own(drops) & 1 != 0 {
        drops.call("mirror_drop", vslice![id, kind, at, from, value]);
    } else {
        mirror(drops, id, kind, at, from, value);
    }
}
pub(crate) fn taken(drops: &mut Gd<Object>, id: i64, taker: i64) {
    if !DROPS.extends(drops) || DROPS.own(drops) & 2 != 0 {
        drops.call("mirror_taken", vslice![id, taker]);
    } else {
        mirror_taken(drops, id, taker);
    }
}
fn model(drops: &mut Gd<Object>, kind: i64) -> Option<Gd<Node3D>> {
    let pooled = crate::stock::constant(drops, "FcHitchCvars")
        .and_then(|v| as_object(&v))
        .is_some_and(|cvars| cvars.get("drop_pool").booleanize());
    if pooled && DROPS.own(drops) & 4 == 0 {
        let key = match kind {
            HEALTH => "_spare_health",
            AMMO => "_spare_ammo",
            _ => "_spare_points",
        };
        let spares = drops.get(key);
        while !spares.call("is_empty", &[]).booleanize() {
            if let Ok(mut node) = spares.call("pop_back", &[]).try_to::<Gd<Node3D>>()
                && node.is_instance_valid()
            {
                node.set_scale(Vector3::ONE);
                node.set_rotation(Vector3::ZERO);
                node.set_visible(true);
                return Some(node);
            }
        }
        return drops.call("_pooled_model", vslice![kind]).try_to().ok();
    }
    drops.call("_take_model", vslice![kind]).try_to().ok()
}
fn mirror(drops: &mut Gd<Object>, id: i64, kind: i64, at: Vector3, from: Vector3, value: i64) {
    drops
        .get("_known")
        .call("set", vslice![id, vdict! {"kind"=>kind,"value"=>value}]);
    let mut drawn = drops.get("_drawn").to::<VarDictionary>();
    if !drops.get("draws").booleanize() || drawn.contains_key(id) {
        return;
    }
    let Some(mut node) = model(drops, kind) else {
        return;
    };
    if let Ok(mut host) = drops.clone().try_cast::<Node>() {
        show(&mut host, &mut node, id >= 1_000_000, from);
    }
    drawn.set(id,&vdict!{"node"=>&node,"kind"=>kind,"value"=>value,"from"=>from,"at"=>at,"age"=>0.0,"taker"=>0});
    #[cfg(feature = "present")]
    if let Some(mut rows) = rows(drops) {
        rows.bind_mut().add(id, node, from, at);
    }
    #[cfg(not(feature = "present"))]
    if let Some(mut rows) = object(drops, "_rows") {
        rows.call("add", vslice![id, node, from, at]);
    }
}
#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimFcDropsNode {
    base: Base<Node3D>,
}
#[godot_api]
impl GSSimFcDropsNode {
    #[func(gd_self)]
    fn on_kill(this: Gd<Self>, at: Vector3, critical: bool, tick: i64, seed: i64) -> i64 {
        scatter::stock(&mut this.upcast::<Object>(), at, critical, tick, seed)
    }

    #[func(gd_self)]
    fn mirror_drop(this: Gd<Self>, id: i64, kind: i64, at: Vector3, from: Vector3, value: i64) {
        mirror(&mut this.upcast(), id, kind, at, from, value);
    }
    #[func(gd_self)]
    fn mirror_taken(this: Gd<Self>, id: i64, taker: i64) {
        mirror_taken(&mut this.upcast(), id, taker);
    }
}
