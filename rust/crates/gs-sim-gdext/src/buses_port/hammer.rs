//! Hammer contact is traced after the runner's movement. A shove precedes damage even on the breaking hit.
use super::{
    tick::GSSimBusesTick,
    world::{Obj, flag, int},
};
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::builtin::{AnyDictionary, EulerOrder};
use godot::classes::{Node, Node3D, PhysicsRayQueryParameters3D, RigidBody3D};
use godot::prelude::*;

pub(super) fn eyes(player: &Obj) -> Option<(Vector3, Vector3)> {
    let state = obj(&obj(player, "controller")?, "state")?;
    let origin = state.get("position").try_to::<Vector3>().ok()? + Vector3::UP * 1.6;
    let pitch = num(&state, "pitch").to_radians() as f32;
    let yaw = num(&state, "yaw").to_radians() as f32;
    let aim = -Basis::from_euler(EulerOrder::YXZ, Vector3::new(pitch, yaw, 0.0)).col_c();
    Some((origin, aim))
}

pub(super) fn player_swing(game: &Obj, player: &Obj, hammer: &mut Obj, mask: i64) -> bool {
    static PLAYER: Stock = Stock::new("bfh_player.gd", &["eye_position", "aim_direction"]);
    static HAMMER: Stock = Stock::new("bfh_hammer.gd", &["swing", "ready_to_swing"]);
    if !PLAYER.extends(player)
        || PLAYER.own(player) != 0
        || !HAMMER.extends(hammer)
        || HAMMER.own(hammer) != 0
    {
        return false;
    }
    if let Some((origin, direction)) = eyes(player) {
        swing(
            hammer,
            game,
            origin,
            direction,
            obj(game, "props"),
            obj(game, "prop_damage"),
            obj(game, "carry"),
            player.get("player_id").to(),
            mask,
        );
    }
    true
}

fn target(spawner: &mut Obj, collider: &Obj) -> Option<Obj> {
    static PROPS: Stock = Stock::new("gs_prop_spawner.gd", &["prop_for_node"]);
    if !PROPS.extends(spawner) || PROPS.own(spawner) != 0 {
        return spawner
            .call("prop_for_node", vslice![collider])
            .try_to()
            .ok();
    }
    let props = spawner.get("_props").to::<AnyDictionary>();
    let mut node = collider.clone().try_cast::<Node>().ok()?;
    loop {
        if let Some(prop) = props.get(node.instance_id().to_i64()) {
            return prop.try_to().ok();
        }
        node = node.get_parent()?;
    }
}

fn shove(carry: &mut Obj, prop: &Obj, id: i64, at: Vector3, impulse: Vector3) {
    static CARRY: Stock = Stock::new("gs_prop_carry.gd", &["push"]);
    if !CARRY.extends(carry) || CARRY.own(carry) != 0 {
        carry.call("push", vslice![id, at, impulse]);
        return;
    }
    if obj(carry, "_spawner").is_none()
        || !flag(prop, "alive")
        || obj(prop, "def").is_none_or(|d| !flag(&d, "rideable"))
    {
        return;
    }
    if let Ok(mut body) = prop.get("node").try_to::<Gd<RigidBody3D>>()
        && !body.is_freeze_enabled()
    {
        let offset = at - body.get_global_position();
        body.apply_impulse_ex(impulse).position(offset).done();
    }
}

fn damage(damage: &mut Obj, prop: &Obj, id: i64, amount: f64, by: &StringName) -> bool {
    static DAMAGE: Stock = Stock::new("gs_prop_damage.gd", &["is_breakable", "hurt", "_break"]);
    if !DAMAGE.extends(damage) || DAMAGE.own(damage) != 0 {
        if !damage.call("is_breakable", vslice![id]).booleanize() {
            return false;
        }
        return damage
            .call("hurt", vslice![id, amount, by])
            .try_to::<Obj>()
            .is_ok_and(|result| flag(&result, "ok") && num(&result, "value").abs() < 0.00001);
    }
    if amount <= 0.0 || !flag(damage, "authoritative") || !flag(prop, "alive") {
        return false;
    }
    let Some(spawner) = obj(damage, "_spawner") else {
        return false;
    };
    let owner = prop.get("owner_id");
    if owner != by.to_variant()
        && spawner
            .get("_protected")
            .to::<AnyDictionary>()
            .contains_key(&owner)
    {
        return false;
    }
    let mut health = damage.get("_health").to::<AnyDictionary>();
    let Some(old) = health.get(id) else {
        return false;
    };
    let left = (old.to::<f64>() - amount).max(0.0);
    health.set(id, left);
    if left > 0.0 {
        damage.emit_signal("damaged", vslice![prop, amount, left, by]);
    } else {
        damage.call("_break", vslice![prop, by]);
    }
    left < 0.00001
}

fn swing(
    hammer: &mut Obj,
    world: &Obj,
    origin: Vector3,
    direction: Vector3,
    mut props: Option<Obj>,
    mut prop_damage: Option<Obj>,
    mut carry: Option<Obj>,
    by: StringName,
    mask: i64,
) -> bool {
    if num(hammer, "cooldown") > 0.0 {
        return false;
    }
    hammer.set("cooldown", &hammer.get("interval"));
    hammer.set("swings", &(int(hammer, "swings") + 1).to_variant());
    let Some(mut space) = world
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|node| node.get_world_3d())
        .and_then(|world| world.get_direct_space_state())
    else {
        return false;
    };
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_from(origin);
    query.set_to(origin + direction.normalized_or_zero() * num(hammer, "reach") as f32);
    query.set_collision_mask(mask as u32);
    query.set_collide_with_bodies(true);
    query.set_collide_with_areas(false);
    let result = space.intersect_ray(&query);
    let at = result
        .get("position")
        .and_then(|v| v.try_to::<Vector3>().ok())
        .unwrap_or(origin);
    let Some(collider) = result.get("collider").and_then(|v| v.try_to::<Obj>().ok()) else {
        hammer.emit_signal("missed", vslice![at]);
        return true;
    };
    if let Some(mut toys) = obj(world, "toys")
        && crate::toy_box::shot(&mut toys, &collider, at, direction, 45.0) >= 0
    {
        return true;
    }
    let Some(prop) = props
        .as_mut()
        .and_then(|spawner| target(spawner, &collider))
    else {
        hammer.emit_signal("missed", vslice![at]);
        return true;
    };
    let id = int(&prop, "instance_id");
    let impulse = num(hammer, "push");
    if impulse > 0.0
        && let Some(carry) = carry.as_mut()
    {
        shove(
            carry,
            &prop,
            id,
            at,
            direction.normalized_or_zero() * impulse as f32,
        );
    }
    let broke = prop_damage
        .as_mut()
        .is_some_and(|d| damage(d, &prop, id, num(hammer, "damage"), &by));
    if broke {
        hammer.set("breaks", &(int(hammer, "breaks") + 1).to_variant());
    }
    hammer.emit_signal("hit", vslice![id, at, broke]);
    true
}

#[godot_api(secondary)]
impl GSSimBusesTick {
    #[func]
    fn swing(
        &self,
        mut hammer: Obj,
        world: Obj,
        origin: Vector3,
        direction: Vector3,
        props: Option<Obj>,
        prop_damage: Option<Obj>,
        carry: Option<Obj>,
        by: StringName,
        mask: i64,
    ) -> bool {
        swing(
            &mut hammer,
            &world,
            origin,
            direction,
            props,
            prop_damage,
            carry,
            by,
            mask,
        )
    }
}
