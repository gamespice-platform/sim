//! What a shot or a blast does to what is not a player in Playlot (`playlot_world.gd`, `playlot_addons.gd`): props with
//! health, a pack's monsters, the map's toys, and who is told a hit landed. Shots, grenades and barrels all come here, so
//! they cannot disagree about what breaks. Everything called can come back here (a barrel sets off the next), so no
//! borrow is held over a call.

use godot::builtin::{AnyDictionary, VarArray};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use super::game::GSSimPlaylotGame;
use super::{child, flag, number, object, rows, state_of, vector};
#[cfg(all(feature = "senses", feature = "npc_ai_think"))]
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `GSEntity.STRIDE` and its kinds.
const STRIDE: i64 = 1_000_000_000_000;
const KIND_NPC: i64 = 2;
const KIND_PROP: i64 = 4;
/// A grenade's or a barrel's blast at its centre, m/s to a toy of up to 3 kg.
const TOY_BLAST_SPEED: f64 = 12.0;
/// Metres a second of shove a monster limb is given per point of damage (only a severed limb uses it).
const MONSTER_IMPULSE: f64 = 0.05;
/// How close two players may stand at a spawn, and how far one may be stepped aside.
const SPAWN_SPACING: f32 = 1.5;
const SPAWN_RINGS: i32 = 2;
/// How loud a player is to a pack's monsters.
const PREY_LOUDNESS: f64 = 12.0;

/// A key for `serial` of `kind` in one space, so the damage numbers on an NPC, a crate and a pane never add up together.
/// Not an entity id: a pane and an NPC have none, and an NPC's serial here is its object id.
pub(super) fn victim_id(kind: i64, serial: i64) -> i64 {
    kind * STRIDE + serial.rem_euclid(STRIDE)
}

fn table(of: &Obj, name: &str) -> AnyDictionary {
    of.get(name)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_dict())
}

fn int(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to().unwrap_or_default()
}

/// Tells the shooter their hit landed. Only for a player, only on the authority, only for something taken: a hit that took
/// nothing (a dead body, a protected prop) did not land.
pub(super) fn confirm_hit(
    game: &Obj,
    by: &StringName,
    victim: i64,
    amount: f64,
    point: Vector3,
    killed: bool,
    headshot: bool,
) {
    if !flag(game, "authoritative")
        || amount <= 0.0
        || by.is_empty()
        || !table(game, "players").contains_key(by)
    {
        return;
    }
    game.clone().emit_signal(
        "hit_landed",
        vslice![by, victim, amount, point, killed, headshot],
    );
}

/// `GSPropInstance.is_alive` with the node it stands as.
fn standing(prop: &Obj) -> Option<Obj> {
    flag(prop, "alive").then(|| child(prop, "node")).flatten()
}

/// `GSPropInstance.position`.
fn place(node: &Obj) -> Vector3 {
    node.clone()
        .try_cast::<Node3D>()
        .map_or(Vector3::ZERO, |node| node.get_global_position())
}

/// A shot or a blast reached `node`: a prop with health takes `amount` from `by` while `destruction` is on. True when it did.
pub(super) fn hurt_prop(game: &Obj, node: &Gd<Node>, amount: f64, by: &StringName) -> bool {
    if !flag(game, "authoritative")
        || !child(game, "config").is_some_and(|config| flag(&config, "destruction"))
    {
        return false;
    }
    let (Some(mut health), Some(props)) = (child(game, "prop_damage"), child(game, "props")) else {
        return false;
    };
    let Some(prop) = super::shots::prop_for(&props, node) else {
        return false;
    };
    let id = int(&prop, "instance_id");
    if table(game, "_breaking").contains_key(id) {
        return false;
    }
    let Some(before) = table(&health, "_health").get(id) else {
        return false;
    };
    let before = number(&before).unwrap_or_default();
    let at = standing(&prop).map_or(Vector3::ZERO, |node| place(&node));
    let Some(taken) = object(&health.call("hurt", vslice![id, amount, by])) else {
        return false;
    };
    if !flag(&taken, "ok") {
        return false;
    }
    let left = number(&taken.get("value")).unwrap_or_default();
    confirm_hit(
        game,
        by,
        victim_id(KIND_PROP, id),
        amount.min(before.max(0.0)),
        at,
        left <= 0.0,
        false,
    );
    true
}

/// Every living NPC of a pack's self-ticking runtime (a child of the world with the `zhm_runtime` meta, as
/// zz-historical-monsters makes), with the spawner that holds it.
#[cfg(all(feature = "senses", feature = "npc_ai_think"))]
fn monsters(game: &Obj) -> Vec<(Obj, Obj)> {
    let Some(world) = child(game, "world").and_then(|world| world.try_cast::<Node>().ok()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for runtime in world.get_children().iter_shared() {
        if !runtime.has_meta("zhm_runtime") {
            continue;
        }
        let Some(spawner) = child(&runtime.upcast(), "spawner") else {
            continue;
        };
        for npc in crate::gs_npc_ai::npc::living(&spawner) {
            out.push((spawner.clone(), npc));
        }
    }
    out
}

/// `GSNpcSpawner.damage`: what the NPC lost.
#[cfg(all(feature = "senses", feature = "npc_ai_think"))]
fn wound(spawner: &mut Obj, id: i64, amount: f64, by: &StringName) -> f64 {
    static SPAWNER: Stock = Stock::new("gs_npc_spawner.gd", &["damage"]);
    if !SPAWNER.extends(spawner) || SPAWNER.own(spawner) != 0 {
        return number(&spawner.call("damage", vslice![id, amount, by])).unwrap_or_default();
    }
    crate::gs_npc::events::damage(spawner, id, amount, by.clone())
}

/// Damage to a pack monster. Its body has no `take_damage` (its health is the pack spawner's), so a shot or blast that asks
/// for that must not treat it as a wall. `collider` is the body or a node under it. True when it was a monster, dead or
/// alive: the caller has nothing more to do with it.
pub(super) fn hurt_monster(
    game: &Obj,
    collider: &Gd<Node>,
    damage: f64,
    by: &StringName,
    point: Vector3,
    direction: Vector3,
) -> bool {
    let mut walk = Some(collider.clone());
    let body = loop {
        let Some(at) = walk else {
            return false;
        };
        if at.has_method("zhm_limb_hit") {
            break at;
        }
        walk = at.get_parent();
    };
    if body.clone().try_cast::<Node3D>().is_err() {
        return false;
    }
    #[cfg(all(feature = "senses", feature = "npc_ai_think"))]
    {
        let mut body: Obj = body.upcast();
        let held = monsters(game)
            .into_iter()
            .find(|(_, npc)| child(npc, "node").is_some_and(|node| node == body));
        if let Some((mut spawner, npc)) = held {
            let id = int(&npc, "instance_id");
            #[allow(clippy::cast_possible_truncation)] // a Vector3 holds f32
            let push = direction * (damage * MONSTER_IMPULSE) as f32;
            let limb = body.call("zhm_limb_hit", vslice![point, damage, push]);
            let lost = wound(&mut spawner, id, damage, by);
            let killed = !npc.is_instance_valid() || !crate::gs_npc_ai::npc::is_alive(&npc);
            let head = limb.stringify() == GString::from("head");
            confirm_hit(
                game,
                by,
                victim_id(KIND_NPC, id),
                lost,
                point,
                killed,
                head,
            );
        }
    }
    #[cfg(not(all(feature = "senses", feature = "npc_ai_think")))]
    let _ = (game, damage, by, point, direction);
    true
}

/// A blast that is not a grenade's: every living pack monster within `radius` is hurt, less the further out it stands.
#[cfg(all(feature = "senses", feature = "npc_ai_think"))]
fn blast_monsters(game: &Obj, at: Vector3, radius: f64, damage: f64, by: &StringName) {
    for (_, npc) in monsters(game) {
        // One an earlier hit of this blast took with it.
        if !npc.is_instance_valid() || !crate::gs_npc_ai::npc::is_alive(&npc) {
            continue;
        }
        let Some(node) = child(&npc, "node").and_then(|node| node.try_cast::<Node3D>().ok()) else {
            continue;
        };
        let centre = node.get_global_position() + Vector3::UP;
        let distance = f64::from(centre.distance_to(at));
        if distance <= radius {
            let dealt = damage * (1.0 - distance / radius);
            let push = (centre - at).normalized_or_zero();
            hurt_monster(game, &node.upcast(), dealt, by, centre, push);
        }
    }
}

/// A blast at `at`: every moving toy within `radius` thrown away from it. Server side. How many it moved.
pub(super) fn blast_toys(game: &Obj, at: Vector3, radius: f64) -> i64 {
    if !flag(game, "authoritative") {
        return 0;
    }
    let Some(mut toys) = child(game, "toys") else {
        return 0;
    };
    toys.call("blast", vslice![at, radius, TOY_BLAST_SPEED])
        .try_to()
        .unwrap_or_default()
}

/// A barrel went up: players beside it are hurt through the arena (so only with it on), a pack's monsters and armed NPCs
/// through their own health, and other breakables take the blast too.
fn exploded(game: &mut Obj, at: Vector3, radius: f64, damage: f64, by: &StringName) {
    if !flag(game, "authoritative") || radius <= 0.0 {
        return;
    }
    let left = |distance: f64| damage * (1.0 - distance / radius);
    let arena = game
        .get("arena_hurt")
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    if arena.is_valid() {
        for (id, player) in rows(&table(game, "players")) {
            let Some(player) = object(&player).and_then(|p| p.try_cast::<Node3D>().ok()) else {
                continue;
            };
            let distance = f64::from(player.get_global_position().distance_to(at));
            if distance <= radius {
                arena.call(vslice![by, id, left(distance), distance]);
            }
        }
    }

    game.set("_blast_depth", &(int(game, "_blast_depth") + 1).to_variant());
    blast_toys(game, at, radius);
    #[cfg(all(feature = "senses", feature = "npc_ai_think"))]
    if child(game, "addons").is_some() {
        blast_monsters(game, at, radius, damage, by);
    }
    if let Some(props) = child(game, "props") {
        for (_, prop) in rows(&table(&props, "_props")) {
            let Some(prop) = object(&prop) else {
                continue;
            };
            let Some(mut node) = standing(&prop) else {
                continue;
            };
            if table(game, "_breaking").contains_key(int(&prop, "instance_id")) {
                continue;
            }
            let distance = f64::from(place(&node).distance_to(at));
            if distance > radius {
                continue;
            }
            if node.has_method("take_damage") {
                node.call("take_damage", vslice![left(distance), by]);
            } else if let Ok(node) = node.try_cast::<Node>() {
                hurt_prop(game, &node, left(distance), by);
            }
        }
    }
    let depth = int(game, "_blast_depth") - 1;
    game.set("_blast_depth", &depth.to_variant());
    if depth == 0 {
        table(game, "_breaking").clear();
    }
}

/// `at`, or the nearest point on a ring round it that nobody else is standing on: every start is a single point, and two
/// joiners put on it stood inside each other. Two rings of eight at 1.5 m fit the smallest pad (6 m); a crowd past
/// seventeen shares the centre.
#[allow(clippy::cast_precision_loss)] // at most eight steps
fn clear_of_players(game: &Obj, at: Vector3, id: &StringName) -> Vector3 {
    let me = id.to_variant();
    let others: Vec<Vector3> = rows(&table(game, "players"))
        .into_iter()
        .filter(|(other, _)| *other != me)
        .filter_map(|(_, player)| state_of(&object(&player)?))
        .map(|state| vector(&state, "position"))
        .collect();
    for ring in 0..=SPAWN_RINGS {
        let steps = if ring == 0 { 1 } else { 8 };
        for step in 0..steps {
            let angle = std::f32::consts::TAU * step as f32 / steps as f32;
            let out = Vector3::new(angle.cos(), 0.0, angle.sin()) * SPAWN_SPACING * ring as f32;
            let spot = at + out;
            let taken = others.iter().any(|there| {
                let away = Vector2::new(there.x - spot.x, there.z - spot.z);
                away.length() < SPAWN_SPACING * 0.9 && (there.y - spot.y).abs() < 2.0
            });
            if !taken {
                return spot;
            }
        }
    }
    at
}

/// The players as a pack's monsters see them: `{id, position, faction, loudness}` rows.
fn prey(game: &Obj) -> VarArray {
    let mut out = VarArray::new();
    for (id, player) in rows(&table(game, "players")) {
        let Some(player) = object(&player).and_then(|p| p.try_cast::<Node3D>().ok()) else {
            continue;
        };
        let mut row = VarDictionary::new();
        row.set("id", &id);
        row.set("position", player.get_global_position());
        row.set("faction", &StringName::from("player"));
        row.set("loudness", PREY_LOUDNESS);
        out.push(&row.to_variant());
    }
    out
}

#[godot_api(secondary)]
impl GSSimPlaylotGame {
    #[func]
    fn hit_victim_id(kind: i64, serial: i64) -> i64 {
        victim_id(kind, serial)
    }

    #[func(gd_self)]
    fn confirm_hit(
        this: Gd<Self>,
        by: StringName,
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        #[opt(default = false)] headshot: bool,
    ) {
        confirm_hit(
            &this.upcast(),
            &by,
            victim,
            amount,
            point,
            killed,
            headshot,
        );
    }

    #[func(gd_self)]
    fn hurt_prop(this: Gd<Self>, node: Option<Gd<Node>>, amount: f64, by: StringName) -> bool {
        node.is_some_and(|node| hurt_prop(&this.upcast(), &node, amount, &by))
    }

    #[func(gd_self)]
    fn blast_toys(this: Gd<Self>, at: Vector3, radius: f64) -> i64 {
        blast_toys(&this.upcast(), at, radius)
    }

    #[func(gd_self)]
    fn _on_prop_exploded(
        this: Gd<Self>,
        at: Vector3,
        radius: f64,
        damage: f64,
        _force: f64,
        by: StringName,
    ) {
        exploded(&mut this.upcast(), at, radius, damage, &by);
    }

    #[func(gd_self)]
    fn _clear_of_players(this: Gd<Self>, at: Vector3, id: StringName) -> Vector3 {
        clear_of_players(&this.upcast(), at, &id)
    }

    #[func(gd_self)]
    fn player_prey(this: Gd<Self>) -> VarArray {
        prey(&this.upcast())
    }
}
