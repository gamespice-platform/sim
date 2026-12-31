//! Kill drops use the same seeded scatter and floor query as the server's pickup field.
use super::{GSSimDeadlines, HEALTH, POINT, as_object, float, int, mirror, object};
use godot::classes::{Node, Node3D, PhysicsRayQueryParameters3D, RandomNumberGenerator};
use godot::prelude::*;

type Obj = Gd<Object>;

pub(super) fn stock(drops: &mut Obj, origin: Vector3, critical: bool, tick: i64, seed: i64) -> i64 {
    if !drops.get("is_authority").booleanize() || (!critical && !drops.get("any_kill").booleanize())
    {
        return 0;
    }
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed(seed as u64);
    let points = int(&drops.get("points_per_kill")).max(0);
    let mut made = 0;
    for i in 0..points {
        let angle =
            std::f64::consts::TAU * (i as f64 + f64::from(rng.randf()) * 0.5) / points as f64;
        let reach = f64::from(rng.randf_range(1.0, 2.2));
        let at = origin
            + Vector3::new(
                (angle.cos() * reach) as f32,
                0.0,
                (angle.sin() * reach) as f32,
            );
        let value = int(&drops.get("point_value"));
        made += i64::from(spawn(drops, POINT, value, origin, at, tick));
    }
    let health = float(&drops.get("health_amount"));
    if health > 0.0 {
        made += i64::from(spawn(drops, HEALTH, health as i64, origin, origin, tick));
    }
    made
}

fn floor(drops: &Obj, mut at: Vector3) -> Option<Vector3> {
    let mask = int(&drops.get("floor_mask")) as u32;
    let node = drops.clone().try_cast::<Node3D>().ok()?;
    if mask == 0 || !node.is_inside_tree() {
        return None;
    }
    let mut query =
        PhysicsRayQueryParameters3D::create(at + Vector3::UP, at + Vector3::DOWN * 32.0)?;
    query.set_collision_mask(mask);
    let mut space = node.get_world_3d()?.get_direct_space_state()?;
    at.y = space
        .intersect_ray(&query)
        .get("position")?
        .try_to::<Vector3>()
        .ok()?
        .y;
    Some(at)
}

fn spawn(
    drops: &mut Obj,
    kind: i64,
    value: i64,
    from: Vector3,
    position: Vector3,
    tick: i64,
) -> bool {
    let Some(mut field) = object(drops, "field") else {
        return false;
    };
    let Some(mut class) = super::super::global("GSPickup") else {
        return false;
    };
    let Some(mut pickup) = as_object(&class.call("new", &[])) else {
        return false;
    };
    let Ok(mut node) = pickup.clone().try_cast::<Node3D>() else {
        return false;
    };
    let Ok(mut root) = field.clone().try_cast::<Node>() else {
        return false;
    };
    let id = int(&drops.get("_next_id"));
    drops.set("_next_id", &(id + 1).to_variant());
    node.set_name(&format!("Drop{id}"));
    let item = StringName::from(if kind == POINT { "point" } else { "health" });
    pickup.set("item_id", &item.to_variant());
    pickup.set("count", &value.to_variant());
    pickup.set("respawn_sec", &0.0.to_variant());
    pickup.set("radius", &1.0.to_variant());
    pickup.set("height", &2.0.to_variant());
    let rate = int(&drops.get("_tick_rate"));
    pickup.set("_tick_rate", &rate.max(1).to_variant());
    pickup.set_meta("drop_id", &id.to_variant());
    root.add_child(&node);
    node.set_global_position(floor(drops, position).unwrap_or(position));
    let expires = tick + (float(&drops.get("life_sec")) * rate as f64) as i64;
    drops.get("_live").to::<VarDictionary>().set(
        id,
        &vdict! {"pickup"=>&pickup, "kind"=>kind, "value"=>value, "expires"=>expires},
    );
    if let Some(mut deadlines) = object(drops, "_deadlines") {
        if let Ok(mut native) = deadlines.clone().try_cast::<GSSimDeadlines>() {
            native.bind_mut().set_due(id, expires);
        } else {
            deadlines.call("set_due", &vslice![id, expires]);
        }
    }
    crate::pickup_field::refresh(&mut field);
    let at = node.get_global_position();
    drops.emit_signal("dropped", &vslice![id, kind, at, from, value]);
    static DROPS: crate::stock::Stock = crate::stock::Stock::new("fc_drops.gd", &["mirror_drop"]);
    if DROPS.own(drops) != 0 {
        drops.call(
            "mirror_drop",
            &vslice![id, kind, node.get_global_position(), from, value],
        );
    } else {
        mirror(drops, id, kind, node.get_global_position(), from, value);
    }
    true
}
