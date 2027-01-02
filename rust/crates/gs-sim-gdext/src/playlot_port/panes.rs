//! Playlot's breakable map boxes (`playlot_panes.gd`): what a shot, a blast or an impact takes off one, the box that goes and
//! the shards it leaves. A pane is a row `{node, health, material}` of the game's `panes`, keyed by the box's index. A listener
//! of `pane_broken` or `hit_landed` can come back here, so no borrow is held over a call.

use godot::builtin::VarDictionary;
use godot::classes::{
    BoxShape3D, CollisionShape3D, Node, Node3D, RandomNumberGenerator, RigidBody3D,
};
use godot::prelude::*;

use super::game::GSSimPlaylotGame;
use super::harm::{confirm_hit, victim_id};
use super::{child, flag, number, object, rows};

type Obj = Gd<Object>;

/// `GSEntity.KIND_OTHER`.
const KIND_OTHER: i64 = 8;
/// `GSPropPanes.SHARDS_PER_M2` and its bounds.
const SHARDS_PER_M2: f32 = 0.6;
const SHARDS_MIN: i64 = 3;
const SHARDS_MAX: i64 = 10;

/// The game's own table, shared: what is written here is seen there.
fn table(game: &Obj, name: &str) -> VarDictionary {
    game.get(name).try_to().unwrap_or_default()
}

fn pane_at(panes: &VarDictionary, index: i64) -> Option<VarDictionary> {
    panes.get(index)?.try_to().ok()
}

fn node_of(pane: &VarDictionary) -> Option<Gd<Node3D>> {
    object(&pane.get("node")?)?.try_cast().ok()
}

/// `GSPropPanes.bounds_of`: the world box of a map box, from its own collision shape.
fn bounds_of(node: &Gd<Node3D>) -> Aabb {
    for each in node.get_children().iter_shared() {
        let Ok(shape) = each.try_cast::<CollisionShape3D>() else {
            continue;
        };
        if let Some(cube) = shape
            .get_shape()
            .and_then(|shape| shape.try_cast::<BoxShape3D>().ok())
        {
            let size = cube.get_size();
            return node.get_global_transform() * Aabb::new(size * -0.5, size);
        }
    }
    Aabb::new(node.get_global_position(), Vector3::ZERO)
}

/// Damage to `node` if it is a breakable map box; true when it was one.
pub(super) fn hurt_pane(game: &Obj, node: &Gd<Node>, amount: f64, by: &StringName) -> bool {
    if !flag(game, "authoritative") || !flag(game, "panes_break") || !node.has_meta("pg_box") {
        return false;
    }
    let Some(index) = number(&node.get_meta("pg_box")).map(|index| index as i64) else {
        return false;
    };
    let Some(mut pane) = pane_at(&table(game, "panes"), index) else {
        return false;
    };
    let before = pane.get("health").and_then(|v| number(&v)).unwrap_or(0.0);
    pane.set("health", before - amount);
    let broke = before - amount <= 0.0;
    let at = node
        .clone()
        .try_cast::<Node3D>()
        .map_or(Vector3::ZERO, |node| bounds_of(&node).center());
    if broke {
        break_pane(game, index);
    }
    confirm_hit(
        game,
        by,
        victim_id(KIND_OTHER, index + 1),
        amount.min(before.max(0.0)),
        at,
        broke,
        false,
    );
    true
}

/// A blast hurts every pane within `radius` of `at`, less with distance.
pub(super) fn hurt_panes_in(game: &Obj, at: Vector3, radius: f64, amount: f64, by: &StringName) {
    if radius <= 0.0 || !flag(game, "authoritative") || !flag(game, "panes_break") {
        return;
    }
    // Measured before any is hurt: a listener may move or free the others.
    let mut reached = Vec::new();
    for (_, pane) in rows(&table(game, "panes")) {
        let Some(node) = pane
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|pane| node_of(&pane))
        else {
            continue;
        };
        let bounds = bounds_of(&node);
        let distance =
            f64::from(bounds.center().distance_to(at) - bounds.size.length() * 0.5).max(0.0);
        if distance < radius {
            reached.push((node, amount * (1.0 - distance / radius).clamp(0.0, 1.0)));
        }
    }
    for (node, damage) in reached {
        if node.is_instance_valid() {
            hurt_pane(game, &node.upcast(), damage, by);
        }
    }
}

/// Breaks pane `index` on this end: the box goes, and on the authority shards fly. A client comes here from the server's event.
pub(crate) fn break_pane(game: &Obj, index: i64) {
    let mut panes = table(game, "panes");
    let Some(pane) = pane_at(&panes, index) else {
        return;
    };
    let _ = panes.remove(index);
    if let Ok(mut broken) = game.get("broken_panes").try_to::<Array<i64>>() {
        broken.push(index);
    }
    let node = node_of(&pane);
    let bounds = node.as_ref().map_or_else(Aabb::default, bounds_of);
    let material = pane
        .get("material")
        .map(|material| StringName::from(&material.stringify()))
        .unwrap_or_default();
    if let Some(mut node) = node {
        node.queue_free();
    }
    if flag(game, "authoritative") {
        throw_shards(game, bounds, &material);
    }
    game.clone()
        .emit_signal("pane_broken", vslice![index, bounds.center(), material]);
}

/// Debris in the pane's colour, flung outward, gone in `debris_seconds` like a broken prop's.
fn throw_shards(game: &Obj, bounds: Aabb, material: &StringName) {
    let (Some(mut props), Some(config)) = (child(game, "props"), child(game, "config")) else {
        return;
    };
    let mut colour = table(game, "_material_looks")
        .get(&GString::from(material))
        .and_then(|look| look.try_to::<Color>().ok())
        .unwrap_or(Color::WHITE);
    colour.a = 1.0;
    let rate = number(&game.get("tick_rate")).unwrap_or(1.0).max(1.0);
    let now = number(&game.get("_tick")).unwrap_or(0.0) / rate;
    let gone = now + number(&config.get("debris_seconds")).unwrap_or(0.0);
    let mut expiry = table(game, "_debris_expiry");

    // The spawner's rate limit is for players, not for one pane's shards.
    let mut limits = child(&props, "limits");
    let interval = limits.as_ref().map(|limits| limits.get("spawn_interval"));
    if let Some(limits) = &mut limits {
        limits.set("spawn_interval", &0.0_f64.to_variant());
    }
    for (at, velocity) in shard_plan(bounds) {
        let debris = StringName::from("debris");
        let Some(piece) = object(&props.call("spawn", vslice![debris, StringName::default(), at]))
        else {
            break;
        };
        if let Some(mut node) = child(&piece, "node") {
            if node.has_method("set_tint") {
                node.call("set_tint", vslice![colour]);
            }
            if let Ok(mut body) = node.try_cast::<RigidBody3D>() {
                body.set_linear_velocity(velocity);
            }
        }
        let _ = expiry.insert(&piece.get("instance_id"), gone);
    }
    if let (Some(mut limits), Some(interval)) = (limits, interval) {
        limits.set("spawn_interval", &interval);
    }
}

/// `GSPropPanes.shard_plan`: where shards start and how fast they fly, seeded by the pane so every machine agrees.
fn shard_plan(bounds: Aabb) -> Vec<(Vector3, Vector3)> {
    let (size, centre) = (bounds.size, bounds.center());
    let largest = (size.x * size.y).max(size.x * size.z).max(size.y * size.z);
    #[allow(clippy::cast_possible_truncation)] // clamped
    let count = ((largest * SHARDS_PER_M2).ceil() as i64).clamp(SHARDS_MIN, SHARDS_MAX);
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed(u64::from(centre.to_variant().hash_u32()));
    (0..count)
        .map(|_| {
            let part = Vector3::new(rng.randf(), rng.randf(), rng.randf());
            let at = bounds.position + part * size;
            let mut out = at - centre;
            out.y = out.y.abs();
            let out = out.try_normalized().unwrap_or(Vector3::ZERO);
            (at, out * rng.randf_range(2.0, 5.0) + Vector3::UP * 1.5)
        })
        .collect()
}

#[godot_api(secondary)]
impl GSSimPlaylotGame {
    /// Damage to `node` if it is a breakable map box; true when it was one. The one door shots, blasts and impacts all come
    /// through, as `hurt_prop` is for props.
    #[func(gd_self)]
    fn hurt_pane(this: Gd<Self>, node: Option<Gd<Node>>, amount: f64, by: StringName) -> bool {
        node.is_some_and(|node| hurt_pane(&this.upcast(), &node, amount, &by))
    }

    #[func(gd_self)]
    fn hurt_panes_in(this: Gd<Self>, at: Vector3, radius: f64, amount: f64, by: StringName) {
        hurt_panes_in(&this.upcast(), at, radius, amount, &by);
    }

    #[func(gd_self)]
    fn break_pane(this: Gd<Self>, index: i64) {
        break_pane(&this.upcast(), index);
    }
}
