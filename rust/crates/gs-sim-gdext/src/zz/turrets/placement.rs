//! Sentry placement, clearance, owner limits and refused box returns.
use crate::any_dict::AnySet as _;
use super::GSSimZzTurrets;
use crate::{
    game_frame::obj,
    stock::Stock,
    zz_asks::{dict, now, world_mask},
    zz_rules_box::activate::number,
    zz_survivor::feet,
    zz_tick::{Obj, as_obj},
};
use godot::classes::{
    Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, PhysicsShapeQueryParameters3D,
    SphereShape3D,
};
use godot::prelude::*;

static TURRETS: Stock = Stock::new(
    "zz_turrets.gd",
    &[
        "deploy",
        "defaults",
        "_cfg",
        "_make_room",
        "remove",
        "count_for",
    ],
);

fn spot(
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    eye: Vector3,
    direction: Vector3,
    reach: f32,
    mask: u32,
) -> Option<Vector3> {
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_collision_mask(mask);
    let mut cast = |from: Vector3, to: Vector3| {
        ray.set_from(from);
        ray.set_to(to);
        space.intersect_ray(&ray)
    };
    let direction = direction.normalized_or_zero();
    let mut ahead = eye + direction * reach;
    if let Some(hit) = cast(eye, ahead).get("position") {
        ahead = hit.to::<Vector3>() - direction * 0.35;
    }
    let floor = cast(ahead + Vector3::UP * 0.1, ahead + Vector3::DOWN * 3.);
    let at = floor.get("position")?.to::<Vector3>();
    if floor
        .at("normal")
        .to::<Vector3>()
        .angle_to(Vector3::UP)
        .to_degrees()
        > 25.
    {
        return None;
    }
    if !cast(at + Vector3::UP * 0.05, at + Vector3::UP * 1.4).is_empty() {
        return None;
    }
    let mut sphere = SphereShape3D::new_gd();
    sphere.set_radius(0.35);
    let mut ring = PhysicsShapeQueryParameters3D::new_gd();
    ring.set_shape(&sphere);
    ring.set_transform(Transform3D::new(Basis::IDENTITY, at + Vector3::UP * 0.45));
    ring.set_collision_mask(mask);
    space
        .intersect_shape_ex(&ring)
        .max_results(1)
        .done()
        .is_empty()
        .then_some(at)
}

fn room(turrets: &mut Obj, config: &Obj, owner: i64) {
    if TURRETS.own(turrets) & 40 != 0 {
        turrets.call("_make_room", vslice![owner]);
        return;
    }
    let mut rows = dict(turrets, "turrets");
    let cap = config.get("turret_max_per_owner").to::<i64>().max(1) as usize;
    let mut ids = rows
        .iter_shared()
        .filter_map(|(id, row)| {
            (row.to::<VarDictionary>().at("owner").to::<i64>() == owner).then(|| id.to::<i64>())
        })
        .collect::<Vec<_>>();
    ids.sort_unstable();
    let remove = (ids.len() + 1).saturating_sub(cap);
    for id in ids.into_iter().take(remove) {
        if TURRETS.own(turrets) & 16 != 0 {
            turrets.call("remove", vslice![id]);
        } else if rows.remove(id).is_some() {
            turrets.emit_signal("ended", vslice![id]);
        }
    }
}

fn place(turrets: &mut Obj, player: &Obj, params: &VarDictionary) -> Result<i64, GString> {
    let missing = || GString::from("No world to stand it in.");
    let game = obj(turrets, "game").ok_or_else(missing)?;
    let config = obj(&game, "config").ok_or_else(missing)?;
    let mut space = game
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|node| node.get_world_3d())
        .and_then(|world| world.get_direct_space_state())
        .ok_or_else(missing)?;
    let state = obj(player, "controller")
        .and_then(|ctrl| obj(&ctrl, "state"))
        .ok_or_else(missing)?;
    let yaw = state.get("yaw").to::<f64>().to_radians();
    let eye = feet(player) + Vector3::UP * 1.5;
    let facing = Vector3::new(-yaw.sin() as f32, 0., -yaw.cos() as f32);
    let mask = world_mask(&game) as u32;
    let at = spot(
        &mut space,
        eye,
        facing,
        config.get("turret_place_reach").to(),
        mask,
    )
    .or_else(|| {
        spot(
            &mut space,
            eye,
            Vector3::DOWN + facing * 0.01,
            config.get("turret_foot_reach").to(),
            mask,
        )
    })
    .ok_or_else(|| GString::from("A turret cannot stand there."))?;
    let mut sentry_type = turrets
        .get_script()
        .and_then(|script| as_obj(&script.get_script_constant_map().get("_SENTRY")?))
        .ok_or_else(missing)?;
    let mut sentry =
        as_obj(&sentry_type.call("new", vslice![at, now(&game), yaw])).ok_or_else(missing)?;
    let defaults = if TURRETS.own(turrets) & 6 != 0 {
        turrets.call("defaults", &[]).to::<VarDictionary>()
    } else {
        VarDictionary::new()
    };
    let read = |key: &str| {
        params
            .get(key)
            .or_else(|| defaults.get(key))
            .unwrap_or_else(|| config.get(format!("turret_{key}").as_str()))
    };
    let seconds = read("seconds").to::<f64>();
    sentry.set("lifetime", &seconds.to_variant());
    sentry.set("ammo", &read("ammo").to::<i64>().to_variant());
    sentry.set("reach", &read("reach"));
    sentry.set("interval", &read("interval"));
    sentry.set("muzzle_height", &config.get("turret_muzzle_height"));
    let owner = player.get("entity_id").to::<i64>();
    room(turrets, &config, owner);
    let id = turrets.get("_next_id").to::<i64>();
    turrets.set("_next_id", &(id + 1).to_variant());
    dict(turrets,"turrets").set(id,&vdict!{"sentry"=>&sentry,"owner"=>owner,"owner_key"=>&player.get("player_id"),"damage"=>&read("damage")});
    turrets.emit_signal("placed", vslice![id, at, yaw, seconds]);
    Ok(id)
}

pub(crate) fn action(boxes: &mut Obj, game: &mut Obj, action: &VarDictionary, ctx: &VarDictionary) {
    let (Some(mut turrets), Some(player)) = (
        obj(game, "turrets"),
        ctx.get("opener").and_then(|v| as_obj(&v)),
    ) else {
        return;
    };
    let id = StringName::from(&ctx.at("box").stringify());
    let params = dict(boxes, "types")
        .get(&id)
        .and_then(|v| v.to::<VarDictionary>().get("params"))
        .map_or_else(VarDictionary::new, |v| v.to::<VarDictionary>());
    let mut options = action.duplicate_shallow();
    for key in ["seconds", "ammo", "damage", "reach", "interval"] {
        if params.contains_key(key) {
            options.set(key, number(boxes, &id, key, 0., -1.));
        }
    }
    let result = if !TURRETS.extends(&turrets) || TURRETS.own(&turrets) & 1 != 0 {
        let Some(reply) = as_obj(&turrets.call("deploy", vslice![player, options])) else {
            return;
        };
        if reply.get("ok").booleanize() {
            return;
        }
        Err(obj(&reply, "error")
            .map_or_else(GString::new, |error| error.get("message").stringify()))
    } else {
        place(&mut turrets, &player, &options)
    };
    if let Err(message) = result
        && !ctx.get("bonus").is_some_and(|v| v.booleanize())
    {
        crate::any_dict::array(crate::zz_asks::list(&player, "carried")).push_front(&id.to_variant());
        ctx.clone().set("refused", true);
        game.emit_signal("refused", vslice![player.get("player_id"), message]);
    }
}

#[godot_api(secondary)]
impl GSSimZzTurrets {
    /// Takes down an owner's oldest turrets until one more fits under the cap.
    #[func]
    fn make_room(mut turrets: Obj, owner: i64) {
        if let Some(config) = obj(&turrets, "game").and_then(|game| obj(&game, "config")) {
            room(&mut turrets, &config, owner);
        }
    }
    #[func]
    fn place(mut turrets: Obj, player: Obj, params: VarDictionary) -> VarDictionary {
        match place(&mut turrets, &player, &params) {
            Ok(id) => vdict! {"id"=>id},
            Err(message) => vdict! {"message"=>&message},
        }
    }
}
