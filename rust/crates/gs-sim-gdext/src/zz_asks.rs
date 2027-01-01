//! What Zombie Zone's rules ask of the game, its horde and its boxes every tick, read from their fields: the answers of the
//! small script methods of the same names, without a script call each.

use godot::builtin::{AnyArray, AnyDictionary};
#[cfg(feature = "survivors")]
pub(crate) mod body_rules;
pub(crate) mod classes;
pub(crate) mod starts;
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::gs_npc_ai::npc;
use crate::stock::Stock;
use crate::zz::horde::can_be_harmed;
use crate::zz_survivor;
use crate::zz_tick::{Obj, as_obj, flag, int, name};

/// `ZzGame.SURVIVORS`.
const SURVIVORS: i64 = 1;
/// Seconds an answer of `infected_left` is kept.
const LEFT_KEPT: f64 = 1.0;

pub(crate) fn list(of: &Obj, field: &str) -> AnyArray {
    of.get(field)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

pub(crate) fn dict(of: &Obj, field: &str) -> AnyDictionary {
    of.get(field)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_dict())
}

/// The constant `name` of `of`'s script or of a script it extends: a script's own map leaves out what it inherits.
pub(crate) fn constant(of: &Obj, name: &str) -> Option<Variant> {
    let mut script = of.get_script()?;
    loop {
        if let Some(value) = script.get_script_constant_map().get(name) {
            return Some(value);
        }
        script = script.get_base_script()?;
    }
}

pub(crate) fn default_class() -> Option<Obj> {
    let engine = godot::classes::Engine::singleton();
    let host = engine
        .get_main_loop()
        .map_or_else(|| engine.clone().upcast::<Object>(), |main| main.upcast());
    if !host.has_meta("zz_classes_all") {
        return None;
    }
    let classes = host.get_meta("zz_classes_all").to::<VarDictionary>();
    let name = if engine.has_meta("zz_class_default") {
        engine.get_meta("zz_class_default").stringify()
    } else {
        GString::from("survivor")
    };
    classes
        .get(&name)
        .or_else(|| classes.get("survivor"))
        .and_then(|v| as_obj(&v))
}

/// `ZzGame.now`.
pub(crate) fn now(game: &Obj) -> f64 {
    int(game, "_tick") as f64 / int(game, "tick_rate").max(1) as f64
}

/// `ZzGame.survivors`: everybody on the survivors' side, in the players' order.
pub(crate) fn survivors(game: &Obj) -> Vec<Obj> {
    crate::zz_team::on(&dict(game, "players"), &dict(game, "sides"), SURVIVORS)
}

/// Seconds a torn barricade may not be mended (`ZzGame.MEND_LOCKOUT`).
const MEND_LOCKOUT: f64 = 1.5;

/// [`survivors`], as a script takes them.
pub(crate) fn survivors_array(game: &Obj) -> AnyArray {
    let all: VarArray = survivors(game).iter().map(ToGodot::to_variant).collect();
    all.upcast_any_array()
}

static HORDE_NEAR: Stock = Stock::new("zz_horde.gd", &["zombies_near", "entity_id_for"]);

pub(crate) fn npc_id(game: &Obj, horde: &mut Obj, npc: &Obj) -> i64 {
    if !HORDE_NEAR.extends(horde) || HORDE_NEAR.own(horde) & 2 != 0 {
        return horde
            .call("entity_id_for", vslice![*npc])
            .try_to()
            .unwrap_or_default();
    }
    let (Some(mut table), Some(node)) = (obj(game, "entities"), obj(npc, "node")) else {
        return 0;
    };
    node_id(&mut table, &node)
}

pub(crate) fn node_id(table: &mut Obj, node: &Obj) -> i64 {
    crate::gs_entity::id_for_node(table, node)
}

pub(crate) fn zombies_near(horde: &mut Obj, at: Vector3, radius: f64) -> AnyArray {
    #[cfg(all(
        feature = "survivors",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "threat",
        feature = "brain"
    ))]
    if HORDE_NEAR.extends(horde)
        && HORDE_NEAR.own(horde) & 1 == 0
        && let Ok(mut tables) = horde
            .get("tables")
            .try_to::<Gd<crate::zz::horde::GSSimZzHorde>>()
        && let Ok(grid) = horde.get("crowd").try_to()
    {
        return tables
            .bind_mut()
            .zombies_near(grid, at, radius)
            .upcast_any_array();
    }
    horde
        .call("zombies_near", vslice![at, radius])
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

pub(crate) fn player_for_entity(game: &mut Obj, id: i64) -> Option<Obj> {
    static GAME: Stock = Stock::new("zz_game.gd", &["player_for_entity"]);
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return as_obj(&game.call("player_for_entity", vslice![id]));
    }
    if id / 1_000_000_000_000 != 1 {
        return None;
    }
    let mut table = obj(game, "entities")?;
    let key = crate::gs_entity::key_for_id(&mut table, id).to_variant();
    player(game, &key)
}

/// `ZzGame.player_by_id`.
pub(crate) fn player(game: &Obj, id: &Variant) -> Option<Obj> {
    dict(game, "players").get(id).and_then(|p| as_obj(&p))
}

/// `ZzGame.is_survival`; a map that says nothing is an exodus.
pub(crate) fn is_survival(game: &Obj) -> bool {
    dict(game, "map_doc")
        .get(&"mode".to_variant())
        .is_some_and(|mode| mode.stringify() == "survival")
}

/// `ZzGame.delta_for_tick`.
pub(crate) fn tick_seconds(game: &Obj) -> f64 {
    1.0 / int(game, "tick_rate").max(1) as f64
}

/// `ZzGame.world_mask`. The game keeps the answer for the layout it has.
pub(crate) fn layer_mask(layout: &Obj, id: &str) -> i64 {
    let layers = dict(layout, "_by_id");
    layers
        .get(&name(id))
        .and_then(|v| as_obj(&v))
        .and_then(|layer| 1_i64.checked_shl(int(&layer, "bit") as u32))
        .unwrap_or_default()
}
pub(crate) fn world_mask(game: &Obj) -> i64 {
    if game.get("physics") == game.get("_world_mask_of") {
        return int(game, "_world_mask_bits");
    }
    static GAME: Stock = Stock::new("zz_game.gd", &["world_mask"]);
    static LAYOUT: Stock = Stock::new("gs_physics_layout.gd", &["layer_mask"]);
    let mut game = game.clone();
    if !GAME.extends(&game) || GAME.own(&game) != 0 {
        return float(&game.call("world_mask", &[])) as i64;
    }
    let bits = if let Some(layout) = obj(&game, "physics") {
        if !LAYOUT.extends(&layout)
            || LAYOUT.own(&layout) != 0
            || !flag(&layout, "_built")
            || dict(&layout, "_by_id").len() != list(&layout, "layers").len()
        {
            return float(&game.call("world_mask", &[])) as i64;
        }
        layer_mask(&layout, "world")
            | layer_mask(&layout, "prop")
            | layer_mask(&layout, "barricade")
    } else {
        1
    };
    let world_mask_of = game.get("physics");
    game.set("_world_mask_of", &world_mask_of);
    game.set("_world_mask_bits", &bits.to_variant());
    bits
}

pub(crate) fn clear_hook(hook: &Callable, from: Vector3, to: Vector3) -> bool {
    if hook
        .method_name()
        .is_some_and(|method| method == "clear_between")
        && hook.get_bound_arguments_count() == 0
        && let Some(mut game) = hook.object()
    {
        return clear(&mut game, from, to);
    }
    hook.call(vslice![from, to]).booleanize()
}

/// Stock sight queries can be made even before a wall ray has been bound.
pub(crate) fn clear(game: &mut Obj, from: Vector3, to: Vector3) -> bool {
    static WORLD: Stock = Stock::new("zz_game.gd", &["clear_between"]);
    if !WORLD.extends(game) || WORLD.own(game) != 0 {
        return game.call("clear_between", vslice![from, to]).booleanize();
    }
    let Some(mut space) = game
        .clone()
        .try_cast::<godot::classes::Node3D>()
        .ok()
        .and_then(|node| node.get_world_3d())
        .and_then(|world| world.get_direct_space_state())
    else {
        return true;
    };
    let mut ray = godot::classes::PhysicsRayQueryParameters3D::new_gd();
    ray.set_collision_mask(world_mask(game) as u32);
    ray.set_from(from);
    ray.set_to(to);
    space.intersect_ray(&ray).is_empty()
}

/// `ZzGame.current_objective`: the first objective not done, -1 with none.
pub(crate) fn current_objective(game: &Obj) -> i64 {
    list(game, "objective_states")
        .iter_shared()
        .position(|state| state.stringify() != "done")
        .map_or(-1, |at| at as i64)
}

/// `ZzGame.sides_are_playable`.
pub(crate) fn sides_are_playable(game: &Obj) -> bool {
    if flag(game, "authoritative") {
        !dict(game, "players").is_empty()
    } else {
        flag(game, "remote_playable")
    }
}

/// `ZzGame.barricade_torn`: whether barricade `id` was torn at a moment ago.
pub(crate) fn barricade_torn(game: &Obj, id: &Variant) -> bool {
    let Some(entry) = dict(game, "barricades")
        .get(id)
        .and_then(|e| e.try_to::<AnyDictionary>().ok())
        .filter(|e| !e.is_empty())
    else {
        return false;
    };
    let torn = entry
        .get(&"torn_at".to_variant())
        .map_or(f64::NEG_INFINITY, |at| float(&at));
    now(game) - torn < MEND_LOCKOUT
}

/// `ZzGame.defib_body_ok`: dead, and not for too long.
pub(crate) fn defib_body_ok(game: &Obj, body: &Obj) -> bool {
    let died = num(body, "died_at");
    int(body, "life") == zz_survivor::DEAD
        && died >= 0.0
        && obj(game, "config")
            .is_some_and(|config| now(game) - died <= num(&config, "defib_max_body_age"))
}

/// The footing net keeps people below the lowest actual deck, lift or pool.
pub(crate) fn floor_plane(map: &Obj) -> f64 {
    static MECHANICS: Stock = Stock::new(
        "zz_mechanics.gd",
        &["mover_count", "mover", "volume_toggles"],
    );
    static MAP: Stock = Stock::new("zz_map.gd", &["kill_height"]);
    let mut mechanics = obj(map, "mechanics");
    let pools = list(map, "water_boxes");
    let count = mechanics.as_mut().map_or(-1, |mechanics| {
        if MECHANICS.own(mechanics) & 1 != 0 {
            mechanics
                .call("mover_count", &[])
                .try_to()
                .unwrap_or_default()
        } else {
            list(mechanics, "_movers").len() as i64
        }
    });
    let key = varray![pools.len() as i64, count];
    if map.has_meta("zz_floor_plane") && map.get_meta("zz_floor_plane_key") == key.to_variant() {
        return float(&map.get_meta("zz_floor_plane"));
    }
    let doc = map.get("doc").to::<VarDictionary>();
    let mut low = f64::INFINITY;
    if let Some(nav) = doc
        .get("nav")
        .and_then(|nav| nav.try_to::<VarDictionary>().ok())
        && let Some(floors) = nav
            .get("floors")
            .and_then(|rows| rows.try_to::<AnyArray>().ok())
    {
        for floor in floors
            .iter_shared()
            .filter_map(|v| v.try_to::<AnyArray>().ok())
        {
            if let Some(y) = floor.get(4) {
                low = low.min(float(&y));
            }
        }
    }
    if let Some(spawns) = doc
        .get("spawns")
        .and_then(|rows| rows.try_to::<VarDictionary>().ok())
    {
        for (_, entries) in spawns.iter_shared() {
            let Ok(entries) = entries.try_to::<AnyArray>() else {
                continue;
            };
            for entry in entries
                .iter_shared()
                .filter_map(|v| v.try_to::<VarDictionary>().ok())
            {
                if let Some(y) = entry
                    .get("at")
                    .and_then(|v| v.try_to::<AnyArray>().ok())
                    .and_then(|a| a.get(1))
                {
                    low = low.min(float(&y));
                }
            }
        }
    }
    let mut map = map.clone();
    if let Some(mechanics) = mechanics.as_mut() {
        let own = MECHANICS.own(mechanics);
        let movers = list(mechanics, "_movers");
        let mut bottom = f64::INFINITY;
        for i in 0..count {
            let mover = if own & 3 != 0 {
                mechanics.call("mover", vslice![i])
            } else {
                movers.get(i as usize).unwrap_or_default()
            };
            if let Ok(mover) = mover.try_to::<VarDictionary>()
                && let Some(zone) = mover.get("zone").and_then(|v| v.try_to::<Aabb>().ok())
            {
                bottom = bottom.min(f64::from(zone.position.y));
            }
        }
        low = low.min(bottom);
        if low.is_finite() {
            if map.has_meta("zz_mech_low") {
                low = low.min(float(&map.get_meta("zz_mech_low")));
            } else {
                let toggles = if own & 4 != 0 {
                    mechanics.call("volume_toggles", &[]).to::<AnyArray>()
                } else {
                    list(mechanics, "_toggles")
                };
                for toggle in toggles
                    .iter_shared()
                    .filter_map(|row| row.try_to::<VarDictionary>().ok())
                {
                    let bounds = if own & 4 == 0 {
                        toggle.get("bounds")
                    } else {
                        toggle
                            .get("vol")
                            .and_then(as_obj)
                            .map(|mut v| v.call("bounds", &[]))
                    };
                    if let Some(zone) = bounds.and_then(|v| v.try_to::<Aabb>().ok()) {
                        bottom = bottom.min(f64::from(zone.position.y));
                    }
                }
                map.set_meta("zz_mech_low", &bottom.to_variant());
                low = low.min(bottom);
            }
        }
    }
    let plane = if low.is_infinite() {
        f64::NEG_INFINITY
    } else {
        for pool in pools.iter_shared().filter_map(|v| v.try_to::<Aabb>().ok()) {
            low = low.min(f64::from(pool.position.y));
        }
        let kill = if MAP.own(&map) != 0 {
            float(&map.call("kill_height", &[]))
        } else {
            kill_height(&map)
        };
        (low - 4.).max(kill + 1.)
    };
    map.set_meta("zz_floor_plane", &plane.to_variant());
    map.set_meta("zz_floor_plane_key", &key.to_variant());
    plane
}

/// `ZzMap.kill_height`.
pub(crate) fn kill_height(map: &Obj) -> f64 {
    dict(map, "doc")
        .get(&"kill_y".to_variant())
        .map_or(-30.0, |y| float(&y))
}

/// `ZzClientView.is_spectating`: whether the own survivor watches somebody (any `GSSpectatorView.Mode` but NONE).
pub(crate) fn is_spectating(client: &Obj) -> bool {
    let (Some(player), Some(game)) = (obj(client, "player"), obj(client, "game")) else {
        return false;
    };
    let id = player.get("player_id").stringify();
    obj(&game, "spectate")
        .and_then(|spectate| obj(&spectate, "manager"))
        .and_then(|manager| dict(&manager, "_views").get(&id.to_variant()))
        .and_then(|view| as_obj(&view))
        .is_some_and(|view| int(&view, "mode") != 0)
}

/// `ZzPins.holder_of`: the zombie that holds `victim`.
pub(crate) fn holder_of(pins: &Obj, victim: &Variant) -> Option<Obj> {
    let held = dict(pins, "pins").get(victim)?;
    let held: AnyDictionary = held.try_to().ok()?;
    as_obj(&held.get(&"npc".to_variant())?)
}

/// `ZzHorde.usable_posts`.
pub(crate) fn usable_posts(horde: &Obj) -> Variant {
    if horde.get("_usable_posts_for") == horde.get("nav") {
        return horde.get("_usable_posts");
    }
    dict(horde, "_doc")
        .get(&"posts".to_variant())
        .unwrap_or_else(|| VarArray::new().to_variant())
}

/// `ZzHorde._survivor_count`: the living the horde knows of, at least one.
pub(crate) fn known_survivors(horde: &Obj) -> i64 {
    let standing = dict(horde, "_survivors")
        .values_array()
        .iter_shared()
        .filter_map(|facts| facts.try_to::<AnyDictionary>().ok())
        .filter(|facts| {
            facts
                .get(&"alive".to_variant())
                .is_some_and(|v| v.booleanize())
        })
        .count();
    (standing as i64).max(1)
}

/// `ZzConfig.specials_cap` for the survivors the horde knows of.
pub(crate) fn specials_cap(horde: &Obj, config: &Obj) -> i64 {
    let past = (known_survivors(horde) - 1).max(0) as f64;
    let more = (past / num(config, "survivors_per_special").max(1.0)).floor();
    int(config, "specials_base") + more as i64
}

/// How many of `kind` a spawner has (`GSNpcSpawner.count_of`).
pub(crate) fn count_of(spawner: &Obj, kind: &str) -> i64 {
    dict(spawner, "_by_kind")
        .get(&name(kind))
        .map_or(0, |v| v.try_to().unwrap_or_default())
}

/// A trader's switch: the operator's `forced` when set, else `key` of the map's shop block, on when it says nothing.
pub(crate) fn trader(spawners: &Obj, forced: &str, key: &str) -> bool {
    let forced = obj(spawners, "game")
        .and_then(|game| obj(&game, "config"))
        .map_or(-1, |config| int(&config, forced));
    if forced >= 0 {
        return forced == 1;
    }
    let part = |of: AnyDictionary, key: &str| {
        of.get(&key.to_variant())
            .and_then(|v| v.try_to::<AnyDictionary>().ok())
    };
    obj(spawners, "spawner")
        .and_then(|spawner| part(dict(&spawner, "_structure"), "game"))
        .and_then(|game| part(game, "shop"))
        .and_then(|shop| shop.get(&key.to_variant()))
        .is_none_or(|v| v.booleanize())
}

/// How many survivors are alive, playing and harmable; at least one.
pub(crate) fn team(game: &Obj) -> i64 {
    let gate = game
        .get("harm_gate")
        .try_to()
        .unwrap_or_else(|_| Callable::invalid());
    let at = now(game);
    let standing = survivors(game)
        .into_iter()
        .filter(|player| !flag(player, "watching") && zz_survivor::is_alive(player))
        .filter(|player| can_be_harmed(player, &player.get("player_id"), at, &gate))
        .count();
    (standing as i64).max(1)
}

/// `ZzConfig.commons_cap`.
pub(crate) fn commons_cap(config: &Obj, survivors: i64) -> i64 {
    let per = int(config, "commons_per_survivor");
    let first = (survivors - 1).clamp(0, 7);
    let mid = (survivors - 8).clamp(0, 8);
    let past = (survivors - 16).max(0);
    let cap = int(config, "commons_base")
        + per * first
        + (per * mid) / 3
        + (per * past) / int(config, "commons_far_divisor").max(1);
    let most = int(config, "commons_max");
    if most > 0 { cap.min(most) } else { cap }
}

/// The game-wide effect `what` that a box's handler runs, when it is on.
fn effect(game: &Obj, what: &str) -> Option<AnyDictionary> {
    let boxes = obj(game, "boxes")?;
    list(&boxes, "effects")
        .iter_shared()
        .filter_map(|e| e.try_to::<AnyDictionary>().ok())
        .find(|e| {
            let text = |key: &str| e.get(&key.to_variant()).map(|v| v.stringify().to_string());
            text("what").as_deref() == Some(what)
                && text("who").as_deref() == Some("")
                && e.contains_key(&"handler".to_variant())
        })
}

/// `ZzHorde.hard_stacks`.
pub(crate) fn hard_stacks(horde: &Obj) -> i64 {
    obj(horde, "game")
        .and_then(|game| effect(&game, "hard"))
        .and_then(|e| e.get(&"stacks".to_variant()))
        .map_or(0, |v| float(&v) as i64)
}

/// `ZzHorde.runner_fraction`: the share of commons running now.
pub(crate) fn runner_fraction(horde: &Obj) -> f64 {
    let mut share = 0.0;
    if obj(horde, "game").is_some_and(|game| effect(&game, "angry").is_some()) {
        let sprinters = num(horde, "box_sprinters");
        share = if sprinters >= 0.0 {
            sprinters
        } else {
            obj(horde, "config").map_or(0.0, |c| num(&c, "angry_runner_fraction"))
        };
    }
    if num(horde, "_time") < num(horde, "box_rush_until") {
        share = (share + num(horde, "box_rush_share")).min(1.0);
    }
    share
}

/// `ZzHorde.ladders`: the map's ladder boxes; the map builds them at the first question.
pub(crate) fn ladders(horde: &Obj) -> Variant {
    let mechanics = obj(horde, "game")
        .and_then(|game| obj(&game, "map"))
        .and_then(|map| obj(&map, "mechanics"));
    let Some(mut mechanics) = mechanics else {
        return Array::<Aabb>::new().to_variant();
    };
    ladder_boxes(&mut mechanics)
}

pub(crate) fn ladder_boxes(mechanics: &mut Obj) -> Variant {
    static MECHANICS: crate::stock::Stock =
        crate::stock::Stock::new("zz_mechanics.gd", &["ladder_boxes"]);
    if !MECHANICS.extends(mechanics) || MECHANICS.own(mechanics) != 0 {
        return mechanics.call("ladder_boxes", &[]);
    }
    if flag(mechanics, "_ladders_built") || obj(mechanics, "_ents").is_none() {
        mechanics.get("_ladders")
    } else {
        mechanics.set("_ladders_built", &true.to_variant());
        let mut ladders = mechanics.get("_ladders").to::<Array<Aabb>>();
        if let Some(ents) = obj(mechanics, "_ents") {
            for volume in list(&ents, "volumes").iter_shared().filter_map(as_obj) {
                if volume.get("kind").to_string() == "ladder" {
                    #[cfg(all(feature = "movers", feature = "volumes"))]
                    let boxes = crate::map_geometry::boxes(&volume);
                    #[cfg(not(all(feature = "movers", feature = "volumes")))]
                    let boxes = volume.clone().call("brush_boxes", &[]).to::<Array<Aabb>>();
                    ladders.extend_array(&boxes);
                }
            }
        }
        ladders.to_variant()
    }
}

/// `ZzHorde.commons`: the commons the spawner counts.
pub(crate) fn commons(horde: &Obj) -> i64 {
    obj(horde, "spawner").map_or(0, |s| count_of(&s, "common"))
}

/// What still waits to spawn, as `[kind, at, target, flag, owner, maker]` rows.
fn waiting(horde: &Obj) -> Vec<AnyArray> {
    list(horde, "_pending")
        .iter_shared()
        .filter_map(|row| row.try_to().ok())
        .collect()
}

fn says(row: &AnyArray, at: usize, text: &str) -> bool {
    row.get(at).is_some_and(|v| v.stringify() == text)
}

/// `ZzHorde.pending_commons`.
pub(crate) fn pending_commons(horde: &Obj) -> i64 {
    let rows = waiting(horde);
    rows.iter().filter(|row| says(row, 0, "common")).count() as i64
}

/// The living zombies of the wave.
fn of_wave(horde: &Obj) -> Vec<Obj> {
    let Some(spawner) = obj(horde, "spawner") else {
        return Vec::new();
    };
    let Some(ids) = dict(&spawner, "_by_owner").get(&name("wave")) else {
        return Vec::new();
    };
    let npcs = dict(&spawner, "_npcs");
    crate::zz_tick::rows(&ids)
        .iter()
        .filter_map(|id| npcs.get(id).and_then(|v| as_obj(&v)))
        .filter(npc::is_alive)
        .collect()
}

/// `ZzHorde.wave_alive`: the wave's living zombies and those still to come out.
pub(crate) fn wave_alive(horde: &Obj) -> i64 {
    let rows = waiting(horde);
    let due = rows.iter().filter(|row| says(row, 4, "wave")).count();
    (of_wave(horde).len() + due) as i64
}

/// The wave's living brutes.
pub(crate) fn wave_brutes(horde: &Obj) -> i64 {
    of_wave(horde)
        .iter()
        .filter_map(|npc| obj(npc, "def"))
        .filter(|def| def.get("id").stringify() == "brute")
        .count() as i64
}

/// `ZzHorde.infected_left`, counted again after a second.
pub(crate) fn infected_left(horde: &mut Obj) -> i64 {
    let at = num(horde, "_time");
    if at - num(horde, "_left_at") < LEFT_KEPT {
        return int(horde, "_left");
    }
    horde.set("_left_at", &at.to_variant());
    let left = crate::zz::horde::left(horde);
    horde.set("_left", &left.to_variant());
    left
}

pub(crate) fn allowed(gate: &Callable, id: &Variant) -> bool {
    if !gate.is_valid() {
        return true;
    }
    if gate.method_name() == Some(StringName::from("allows"))
        && let Some(native) = gate
            .object()
            .and_then(|o| o.try_cast::<GSSimZzHarmGate>().ok())
        && let Ok(id) = id.try_to::<StringName>()
    {
        return native.bind().allows(id);
    }
    gate.call(std::slice::from_ref(id)).booleanize()
}

/// The server module's rules a mod may have changed.
static MODULE: Stock = Stock::new(
    "gs_game_module.gd",
    &["can_peer_be_harmed", "can_be_harmed", "is_loading"],
);

/// `ZzGame.harm_gate` of a server: a seat behind its client's loading cover is neither hurt, pinned nor hunted. The
/// module's script answers only when a mod changed its rule. The module keeps this object; a callable does not.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzHarmGate {
    module: Option<Obj>,
}

#[godot_api]
impl GSSimZzHarmGate {
    #[func]
    fn bind(&mut self, module: Obj) {
        crate::calls::hit("GSSimZzHarmGate.bind");
        self.module = Some(module);
    }

    /// Whether the player `player_id` ("u" and its session) may be harmed.
    #[func]
    fn allows(&self, player_id: StringName) -> bool {
        crate::calls::hit("GSSimZzHarmGate.allows");
        let Some(module) = self.module.clone().filter(|m| m.is_instance_valid()) else {
            return true;
        };
        let Some(bridge) = obj(&module, "bridge") else {
            return true;
        };
        let id = player_id.to_string();
        let session = GString::from(id.strip_prefix('u').unwrap_or(&id)).to_int();
        let peer: i64 = dict(&bridge, "_peer_of_player")
            .get(&session.to_variant())
            .map_or(0, |v| v.try_to().unwrap_or_default());
        if peer <= 0 {
            return true;
        }
        if MODULE.own(&module) != 0 {
            let mut module = module;
            return module
                .call("can_peer_be_harmed", &[peer.to_variant()])
                .booleanize();
        }
        let Some(roster) = obj(&module, "roster") else {
            return true;
        };
        let seat = dict(&roster, "_peer_seat")
            .get(&peer.to_variant())
            .map_or(-1, |v| v.try_to_relaxed::<i64>().unwrap_or(-1));
        seat < 0 || !dict(&roster, "_loading").contains_key(&seat.to_variant())
    }
}
