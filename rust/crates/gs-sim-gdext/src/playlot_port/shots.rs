//! `GSSimPlaylotShots`: what a shot does in Playlot once a rig has fired it (`playlot.gd`, `PlaylotZee.shove_props`). The
//! rays, who was hit and the shove are here; the script is called for a hit on something that can be hurt.

use godot::classes::{
    CollisionObject3D, Node, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
    RigidBody3D, StaticBody3D,
};
use godot::prelude::*;

use super::object;
use crate::names::{alive, names, read, read_array, read_dict, write};
use crate::stock::Stock;

/// `GSNpcAiSounds.Kind.COMBAT`, `Playlot.GUNFIRE_RADIUS` and how long gunfire is heard.
const COMBAT: i64 = 2;
const GUNFIRE_RADIUS: f64 = 30.0;
const GUNFIRE_SEC: f64 = 0.5;
/// `Playlot.SHOT_IMPULSE` and `PlaylotZee.IMPULSE_PER_DAMAGE`.
const SHOT_IMPULSE: f64 = 0.6;
const IMPULSE_PER_DAMAGE: f64 = 0.9;
/// What a prop tool with no reach and no limits reaches.
const TOOL_REACH: f64 = 40.0;

static TOOL: Stock = Stock::new("gs_prop_tool.gd", &["target", "effective_reach"]);
static PLAYER: Stock = Stock::new("playlot_player.gd", &[]);

names!(Keys {
    _entity,
    _entries,
    _hands,
    _health,
    _now,
    _props,
    accept,
    addons,
    alive,
    arena,
    authoritative,
    authority,
    damage,
    damages,
    direction,
    drops,
    emit,
    frozen,
    game,
    grab_range,
    grav_gun,
    gs_prop_toy,
    health_lost,
    held_by,
    is_authority,
    limits,
    max_range,
    may_act_on,
    node,
    npc_sounds,
    npc_world,
    ok,
    origin,
    pellet_count,
    pellets,
    pg_box,
    pg_npc_id,
    picked,
    pickup_radius_for,
    player_id,
    players,
    players_in_reach,
    projectiles,
    reach,
    rules,
    shots,
    spawner,
    spawns,
    state,
    take_for,
    target,
    toys,
    used,
    zee_rig,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Shots of players and armed NPCs, as the server decides them.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotShots {}

#[godot_api]
impl GSSimPlaylotShots {
    /// A weapon of [param player_id] fired: grenades fly, NPCs in earshot hear it, what it hits is hurt.
    #[func]
    fn player(&self, game: Gd<Object>, player_id: StringName, outcome: Option<Gd<Object>>) {
        crate::calls::hit("GSSimPlaylotShots.player");
        if let Some(outcome) = outcome {
            player_fired(&game, &player_id, &outcome);
        }
    }

    /// Shoves the loose prop each shot of [param outcome] hits, by the gravity gun's ray and its ownership test.
    /// Returns how many moved.
    #[func]
    fn shove(
        &self,
        player: Option<Gd<Object>>,
        outcome: Option<Gd<Object>>,
        may_touch_others: bool,
    ) -> i64 {
        crate::calls::hit("GSSimPlaylotShots.shove");
        match (player, outcome) {
            (Some(player), Some(outcome)) => shove(&player, &outcome, may_touch_others),
            _ => 0,
        }
    }

    /// Hands each living player with no weapon the gun they stand at on [param layer]'s floor
    /// (`playlot_weapon_layer.gd`, [param lift] over their feet) and emits its `picked`. Nothing off the server.
    #[func]
    pub(crate) fn pick_up(&self, layer: Gd<Object>, lift: f64) {
        crate::calls::hit("GSSimPlaylotShots.pick_up");
        KEYS.with(|k| {
            let takers = takers(k, &layer, lift);
            if takers.is_empty() {
                return;
            }
            let (Some(game), Some(mut drops), Some(mut hands)) = (
                alive::<Object>(&layer, &k.game),
                alive::<Object>(&layer, &k.drops),
                alive::<Object>(&layer, &k._hands),
            ) else {
                return;
            };
            let players = read_dict(&game, &k.players);
            for id in takers {
                let player = players.get(&id).and_then(|player| object(&player));
                let Some(state) = player.and_then(|player| super::state_of(&player)) else {
                    continue;
                };
                let at = crate::fps_state::value::<Vector3>(&state, "position")
                    + Vector3::UP * lift as f32;
                let entity = entity_of(k, &layer, &game, &id);
                #[cfg(feature = "weapon")]
                let took = crate::weapon_ticks::pickup::take_for(
                    &mut drops,
                    Some(hands.clone()),
                    at,
                    entity,
                    &Variant::nil(),
                ) != 0;
                #[cfg(not(feature = "weapon"))]
                let took = drops
                    .call(&k.take_for, vslice![hands, at, entity])
                    .booleanize();
                if took {
                    let gun: VarDictionary = read(&hands, &k.state);
                    write(&mut hands, &k.state, VarDictionary::new());
                    layer
                        .clone()
                        .emit_signal(&k.picked, &[id, gun.to_variant()]);
                }
            }
        });
    }

    /// Shoves every loose prop of [param spawner] within [param radius] of [param origin] away, or in for a negative
    /// [param sign_of]. Returns how many moved. Frozen props stay: a builder froze them. The push falls off to nothing
    /// at the edge, so a prop crossing it does not jump.
    #[func]
    fn shockwave(
        &self,
        spawner: Gd<Object>,
        origin: Vector3,
        radius: f64,
        force: f64,
        sign_of: f64,
    ) -> i64 {
        crate::calls::hit("GSSimPlaylotShots.shockwave");
        KEYS.with(|k| {
            let mut moved = 0;
            for (_, prop) in read_dict(&spawner, &k._props).iter_shared() {
                let Some(prop) = object(&prop) else {
                    continue;
                };
                if read::<bool>(&prop, &k.frozen) || !prop.get(&k.held_by).stringify().is_empty() {
                    continue;
                }
                let Some(mut body) = alive::<RigidBody3D>(&prop, &k.node) else {
                    continue;
                };
                let away = body.get_global_position() - origin;
                let distance = f64::from(away.length());
                if distance < 0.05 || distance > radius {
                    continue;
                }
                let falloff = 1.0 - distance / radius;
                let push = (away / distance as f32 + Vector3::UP * 0.3)
                    * force as f32
                    * falloff as f32
                    * sign_of as f32;
                body.apply_central_impulse(push);
                moved += 1;
            }
            moved
        })
    }
}

/// The ids of the living, unarmed players in reach of a gun on [param layer]'s floor.
/// The layer's `_entity`: a player's id in the game's entity table.
fn entity_of(k: &Keys, layer: &Gd<Object>, game: &Gd<Object>, id: &Variant) -> i64 {
    static LAYER: Stock = Stock::new("playlot_weapon_layer.gd", &["_entity"]);
    if LAYER.own(layer) != 0 {
        return layer
            .clone()
            .call(&k._entity, std::slice::from_ref(id))
            .try_to_relaxed()
            .unwrap_or(0);
    }
    super::child(game, "entity_table").map_or(0, |mut table| {
        crate::gs_entity::id_for_key(&mut table, &StringName::from(&id.stringify()))
    })
}

fn takers(k: &Keys, layer: &Gd<Object>, lift: f64) -> Vec<Variant> {
    let Some(mut drops) = alive::<Object>(layer, &k.drops) else {
        return Vec::new();
    };
    if !read::<bool>(&drops, &k.is_authority) || read_dict(&drops, &k._entries).is_empty() {
        return Vec::new();
    }
    let game = alive::<Object>(layer, &k.game);
    let rules = alive::<Object>(&drops, &k.rules);
    let (Some(game), Some(mut rules)) = (game, rules) else {
        return Vec::new();
    };
    let players = read_dict(&game, &k.players);
    #[cfg(feature = "weapon")]
    let near = crate::drop_reach::players_in_reach(&mut drops, &rules, players.clone(), lift);
    #[cfg(not(feature = "weapon"))]
    let near = {
        let radius = rules.call(&k.pickup_radius_for, &[Variant::nil()]);
        let with = [players.to_variant(), lift.to_variant(), radius];
        let Ok(near) = drops.call(&k.players_in_reach, &with).try_to::<AnyArray>() else {
            return Vec::new();
        };
        near
    };
    let arena = alive::<Object>(layer, &k.arena).map(|arena| read_dict(&arena, &k._health));
    let unarmed = |id: &Variant| {
        if let Some(health) = &arena {
            let health = health.get(id).and_then(|health| object(&health));
            if !health.is_some_and(|health| read::<bool>(&health, &k.alive)) {
                return false;
            }
        }
        let player = players.get(id).and_then(|player| object(&player));
        player.is_some_and(|player| alive::<Object>(&player, &k.zee_rig).is_none())
    };
    near.iter_shared().filter(unarmed).collect()
}

/// Everything a player's rig did this tick (`_on_rig_used` before `shot_fn`).
pub(super) fn player_fired(game: &Gd<Object>, player_id: &StringName, outcome: &Gd<Object>) {
    KEYS.with(|k| {
        let shooter = read_dict(game, &k.players)
            .get(player_id)
            .and_then(|player| object(&player))
            .and_then(|player| player.try_cast::<CollisionObject3D>().ok())
            .filter(|body| body.is_inside_tree());
        let Some(shooter) = shooter else {
            return;
        };
        // Before the `used` test: whether a grenade's release counts as a use is the weapon's business.
        launch(k, game, outcome, player_id, &shooter.clone().upcast());
        if !read::<bool>(outcome, &k.used) {
            return;
        }
        noise(k, game, shooter.get_global_position(), player_id);
        for hit in trace(k, &shooter, outcome) {
            let Some(collider) = hit.first(k, game) else {
                continue;
            };
            if hit.hurts(k, game, &collider, player_id) {
                continue;
            }
            if !hit.pane(k, game, &collider, player_id) {
                super::harm::hurt_prop(game, &collider, hit.damage, player_id);
            }
        }
    });
}

/// An armed NPC's weapon fired. A player is hurt only while the arena is on; a loose prop is shoved.
pub(super) fn npc_fired(game: &Gd<Object>, entity: &Gd<Object>, outcome: &Gd<Object>) {
    KEYS.with(|k| {
        let shooter = entity.clone().try_cast::<CollisionObject3D>().ok();
        let Some(shooter) = shooter.filter(|body| body.is_inside_tree()) else {
            return;
        };
        let id = npc_id(k, entity);
        launch(k, game, outcome, &id, &shooter.clone().upcast());
        noise(k, game, shooter.get_global_position(), &id);
        for hit in trace(k, &shooter, outcome) {
            let Some(collider) = hit.first(k, game) else {
                continue;
            };
            if hit.hurts(k, game, &collider, &id) {
                continue;
            }
            let body = collider.clone().upcast::<Object>();
            if PLAYER.extends(&body) {
                let hurt = super::arena::Hit {
                    attacker: &id,
                    victim: &StringName::from(&body.get(&k.player_id).stringify()),
                    amount: hit.damage,
                    distance: hit.distance,
                };
                super::arena::hurt(game, &hurt);
            } else if collider.clone().try_cast::<StaticBody3D>().is_ok() {
                hit.pane(k, game, &collider, &id);
            } else if let Ok(rigid) = collider.clone().try_cast::<RigidBody3D>() {
                // Hurt first: a shot that breaks a crate leaves nothing to shove.
                super::harm::hurt_prop(game, &collider, hit.damage, &id);
                hit.shove(rigid);
            }
        }
    });
}

/// `PlaylotZee.shove_props`.
pub(super) fn shove(player: &Gd<Object>, outcome: &Gd<Object>, may_touch_others: bool) -> i64 {
    KEYS.with(|k| {
        let Some(mut gun) = alive::<Object>(player, &k.grav_gun) else {
            return 0;
        };
        let body = player.clone().try_cast::<Node3D>().ok();
        let Some(mut space) = body.and_then(|body| space_of(&body)) else {
            return 0;
        };
        let mut moved = 0;
        for shot in objects(&read_array(outcome, &k.shots)) {
            let aim = read::<Vector3>(&shot, &k.direction).normalized_or_zero();
            let origin: Vector3 = read(&shot, &k.origin);
            let range: f64 = read(&shot, &k.max_range);
            let Some(prop) = target(k, &mut gun, &mut space, origin, aim, range) else {
                continue;
            };
            let with = [prop.to_variant(), may_touch_others.to_variant()];
            let answer = object(&gun.call(&k.may_act_on, &with));
            let may = answer.is_some_and(|result| read(&result, &k.ok));
            if !may || read::<bool>(&prop, &k.frozen) {
                continue;
            }
            let Some(mut body) = alive::<RigidBody3D>(&prop, &k.node) else {
                continue;
            };
            let pellets = read::<i64>(&shot, &k.pellet_count).max(1);
            // What `float(int)` does.
            #[allow(clippy::cast_precision_loss)]
            let whole = read::<f64>(&shot, &k.damage) * pellets as f64;
            let dealt: f64 = objects(&read_array(&shot, &k.damages))
                .iter()
                .map(|damage| read::<f64>(damage, &k.health_lost))
                .sum();
            let push = aim * dealt.max(whole) as f32 * IMPULSE_PER_DAMAGE as f32;
            body.apply_central_impulse(push);
            moved += 1;
        }
        moved
    })
}

/// `GSPropTool.target` with the shot's range for its reach.
fn target(
    k: &Keys,
    gun: &mut Gd<Object>,
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    origin: Vector3,
    aim: Vector3,
    range: f64,
) -> Option<Gd<Object>> {
    if TOOL.own(gun) != 0 {
        let reach = gun.get(&k.reach);
        write(gun, &k.reach, range);
        let with = [space.to_variant(), origin.to_variant(), aim.to_variant()];
        let found = gun.call(&k.target, &with);
        gun.set(&k.reach, &reach);
        return object(&found);
    }
    let spawner = alive::<Object>(gun, &k.spawner)?;
    let reach = if range > 0.0 {
        range
    } else {
        let limits = alive::<Object>(&spawner, &k.limits);
        limits.map_or(TOOL_REACH, |limits| read(&limits, &k.grab_range))
    };
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_from(origin);
    query.set_to(origin + aim * reach as f32);
    query.set_collide_with_areas(false);
    let hit = space.intersect_ray(&query);
    let collider = object(&hit.get("collider")?)?.try_cast::<Node>().ok()?;
    prop_of(k, &spawner, &collider)
}

/// `GSPropSpawner.prop_for_node`: a collider may be a child of the prop's own root.
fn prop_of(k: &Keys, spawner: &Gd<Object>, node: &Gd<Node>) -> Option<Gd<Object>> {
    let props = read_dict(spawner, &k._props);
    let mut walk = Some(node.clone());
    while let Some(at) = walk {
        let found = props.get(at.instance_id().to_i64());
        if let Some(prop) = found.and_then(|prop| object(&prop)) {
            return Some(prop);
        }
        walk = at.get_parent();
    }
    None
}

/// `prop_of` for the rest of the port.
pub(super) fn prop_for(spawner: &Gd<Object>, node: &Gd<Node>) -> Option<Gd<Object>> {
    KEYS.with(|k| prop_of(k, spawner, node))
}

/// `Playlot.npc_id_of`: the candidate id an armed NPC is known by.
fn npc_id(k: &Keys, entity: &Gd<Object>) -> StringName {
    if entity.has_meta(&k.pg_npc_id) {
        return entity
            .get_meta(&k.pg_npc_id)
            .try_to_relaxed()
            .unwrap_or_default();
    }
    let id = StringName::from(&format!("n{}", entity.instance_id().to_i64()));
    entity.clone().set_meta(&k.pg_npc_id, &id.to_variant());
    id
}

/// The outcome's grenades and rockets, in the air on the server.
fn launch(k: &Keys, game: &Gd<Object>, outcome: &Gd<Object>, by: &StringName, body: &Gd<Object>) {
    if read_array(outcome, &k.spawns).is_empty() {
        return;
    }
    if let Some(mut flying) = alive::<Object>(game, &k.projectiles)
        && read::<bool>(&flying, &k.authority)
    {
        let with = [outcome.to_variant(), by.to_variant(), body.to_variant()];
        flying.call(&k.accept, &with);
    }
}

/// Everything in earshot hears the shot.
fn noise(k: &Keys, game: &Gd<Object>, at: Vector3, owner: &StringName) {
    let Some(mut sounds) = alive::<Object>(game, &k.npc_sounds) else {
        return;
    };
    let world = alive::<Object>(game, &k.npc_world);
    let now: f64 = world.map_or(0.0, |world| read(&world, &k._now));
    let with = [
        COMBAT.to_variant(),
        at.to_variant(),
        GUNFIRE_RADIUS.to_variant(),
        now.to_variant(),
        GUNFIRE_SEC.to_variant(),
        owner.to_variant(),
    ];
    sounds.call(&k.emit, &with);
}

struct Hit {
    collider: Variant,
    point: Vector3,
    direction: Vector3,
    damage: f64,
    distance: f64,
}

/// What each pellet of each shot met, all found before anything is hurt. A shot's spread is already rolled into its
/// pellets, so the shot's own direction is traced only when it has none.
fn trace(k: &Keys, shooter: &Gd<CollisionObject3D>, outcome: &Gd<Object>) -> Vec<Hit> {
    let mut hits = Vec::new();
    let Some(mut space) = space_of(&shooter.clone().upcast()) else {
        return hits;
    };
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_exclude(&array![shooter.get_rid()]);
    for shot in objects(&read_array(outcome, &k.shots)) {
        let origin: Vector3 = read(&shot, &k.origin);
        let damage: f64 = read(&shot, &k.damage);
        let reach = read::<f64>(&shot, &k.max_range).max(1.0) as f32;
        let mut ways: Vec<Vector3> = read_array(&shot, &k.pellets)
            .iter_shared()
            .filter_map(|way| way.try_to().ok())
            .collect();
        if ways.is_empty() {
            ways.push(read(&shot, &k.direction));
        }
        query.set_from(origin);
        for way in ways {
            let direction = way.normalized_or_zero();
            query.set_to(origin + direction * reach);
            let found = space.intersect_ray(&query);
            let at = found.get("position").unwrap_or_default();
            let Ok(point) = at.try_to::<Vector3>() else {
                continue;
            };
            hits.push(Hit {
                collider: found.get("collider").unwrap_or_default(),
                point,
                direction,
                damage,
                distance: f64::from(origin.distance_to(point)),
            });
        }
    }
    hits
}

impl Hit {
    /// The node hit, or `None` when it is gone or was a toy: a shot beach ball bounces by the toy box's own push.
    fn first(&self, k: &Keys, game: &Gd<Object>) -> Option<Gd<Node>> {
        let collider = object(&self.collider)?;
        if collider.has_meta(&k.gs_prop_toy)
            && read::<bool>(game, &k.authoritative)
            && let Some(mut toys) = alive::<Object>(game, &k.toys)
            && (self.bounced(&mut toys, &collider)
                || object(&collider.get_meta(&k.gs_prop_toy)).is_some())
        {
            return None;
        }
        collider.try_cast::<Node>().ok()
    }

    /// `GSPropBodyBox.shot`: whether the toy box took the hit.
    fn bounced(&self, toys: &mut Gd<Object>, collider: &Gd<Object>) -> bool {
        #[cfg(feature = "present")]
        let toy = crate::toy_box::shot(toys, collider, self.point, self.direction, self.damage);
        #[cfg(not(feature = "present"))]
        let toy = {
            let with = vslice![collider, self.point, self.direction, self.damage];
            toys.call("shot", with)
                .try_to_relaxed::<i64>()
                .unwrap_or(-1)
        };
        toy >= 0
    }

    /// Hurts something with health of its own: a `take_damage`, or a pack's monster.
    fn hurts(&self, k: &Keys, game: &Gd<Object>, node: &Gd<Node>, by: &StringName) -> bool {
        if super::soldier::hurt(&node.clone().upcast(), self.damage, by) {
            return true;
        }
        alive::<Object>(game, &k.addons).is_some()
            && super::harm::hurt_monster(game, node, self.damage, by, self.point, self.direction)
    }

    /// Hurts a breakable map box.
    fn pane(&self, k: &Keys, game: &Gd<Object>, node: &Gd<Node>, by: &StringName) -> bool {
        node.has_meta(&k.pg_box) && super::panes::hurt_pane(game, node, self.damage, by)
    }

    /// The push on a loose body that is still there.
    fn shove(&self, mut body: Gd<RigidBody3D>) {
        if !body.is_instance_valid() || body.is_freeze_enabled() || !body.is_inside_tree() {
            return;
        }
        let push = self.direction * self.damage as f32 * SHOT_IMPULSE as f32;
        let from = self.point - body.get_global_position();
        body.apply_impulse_ex(push).position(from).done();
    }
}

fn objects(rows: &AnyArray) -> Vec<Gd<Object>> {
    rows.iter_shared().filter_map(|row| object(&row)).collect()
}

fn space_of(body: &Gd<Node3D>) -> Option<Gd<PhysicsDirectSpaceState3D>> {
    if !body.is_inside_tree() {
        return None;
    }
    body.get_world_3d()?.get_direct_space_state()
}
