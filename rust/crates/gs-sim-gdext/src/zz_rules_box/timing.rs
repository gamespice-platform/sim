//! Rescue and timed blast rules. The fuse is separate from the registry's
//! lifetime so an airborne player keeps lighting patches until they land.
use super::{Obj, at, expiry, int, number, obj, real};
use crate::{
    zz::{hazards, loot, volume_contacts},
    zz_asks,
    zz_modifiers::ZzModifiers,
    zz_survivor,
};
use godot::prelude::*;

pub(super) fn scatter(boxes: &mut Obj, game: &Obj, id: &Variant, player: &mut Obj) {
    let buddies = zz_asks::survivors(game)
        .into_iter()
        .filter(|p| p != player && zz_survivor::is_up(p) && !p.get("watching").booleanize())
        .collect::<Vec<_>>();
    if buddies.is_empty() {
        return;
    }
    let buddy = &buddies[godot::global::randi() as usize % buddies.len()];
    let from = zz_survivor::feet(buddy) + Vector3::UP;
    let angle = godot::global::randf() * std::f64::consts::TAU;
    let to = from
        + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32)
            * number(boxes, id, "distance", &[3., 8.]) as f32;
    if loot::ray(game, from, to).is_finite() {
        return;
    }
    let ground = loot::ray(game, to, to + Vector3::DOWN * 3.);
    if ground.is_finite()
        && let Some(state) = obj(buddy, "controller").and_then(|ctrl| obj(&ctrl, "state"))
    {
        volume_contacts::warp_player(player, ground + Vector3::UP * 0.1, real(&state.get("yaw")));
    }
}

fn patch(
    boxes: &mut Obj,
    game: &Obj,
    id: &Variant,
    data: &mut VarDictionary,
    feet: Vector3,
    owner: i64,
) {
    data.set("last", feet);
    let ground = loot::ray(game, feet + Vector3::UP * 0.3, feet + Vector3::DOWN * 30.);
    if !ground.is_finite() {
        return;
    }
    if let Some(mut hazards) = obj(game, "hazards") {
        hazards::landing::add(
            &mut hazards,
            StringName::from("fire"),
            ground,
            number(boxes, id, "fire_radius", &[1., 1.4]),
            number(boxes, id, "fire_seconds", &[5., 10.]),
            number(boxes, id, "burn_dps", &[6., 10.]),
            owner,
            0.,
        );
    }
}

fn rearm(boxes: &mut Obj, fx: &mut VarDictionary, data: &mut VarDictionary, time: f64) {
    if int(&at(data, "left")) <= 0 {
        fx.set("until", time);
    } else {
        data.set(
            "boom",
            time + number(boxes, &at(fx, "box"), "delay", &[1., 3.]),
        );
    }
}

fn launch(player: &Obj, speed: f64) {
    let Some(controller) = obj(player, "controller") else {
        return;
    };
    let direction = zz_survivor::aim(player).unwrap_or_default();
    let want = Vector3::new(direction.x, 0., direction.z).normalized_or_zero() * speed as f32;
    let modifiers = ZzModifiers::default();
    modifiers.change(&controller, "zz_launch", true);
    for (i, axis) in [
        Vector3::RIGHT,
        Vector3::LEFT,
        Vector3::BACK,
        Vector3::FORWARD,
    ]
    .into_iter()
    .enumerate()
    {
        let steps = (want.dot(axis) / 5.).round().clamp(0., 3.) as i32;
        for level in 0..2 {
            if steps & (1 << level) != 0 {
                modifiers.change(&controller, &format!("zz_launch_{i}_{level}"), true);
            }
        }
    }
}

fn explode(
    boxes: &mut Obj,
    game: &mut Obj,
    fx: &mut VarDictionary,
    data: &mut VarDictionary,
    player: &Obj,
    time: f64,
) {
    let id = at(fx, "box");
    let point = zz_survivor::feet(player) + Vector3::UP;
    let radius = number(boxes, &id, "blast_radius", &[4., 7.]);
    let damage = number(boxes, &id, "damage", &[60., 120.]);
    let owner = int(&player.get("entity_id"));
    data.set("left", int(&at(data, "left")) - 1);
    expiry::remove(game, int(&at(data, "area")));
    data.set("area", 0);
    hazards::explode(
        game,
        point,
        radius,
        damage,
        owner,
        StringName::from("box"),
        0.,
        false,
    );
    let blast = StringName::from("blast").to_variant();
    for row in hazards::survivors_within(game, point, radius, 3.).iter_shared() {
        let Some(other) = super::as_obj(&row) else {
            continue;
        };
        if other == *player {
            continue;
        }
        let falloff =
            1. - (f64::from(zz_survivor::feet(&other).distance_to(point)) / radius).clamp(0., 0.9);
        hazards::hazard_damage(game, &other, damage * falloff, owner, &blast);
        hazards::hits::knock(game, &other.get("player_id"), point, 0., owner);
    }
    let own = damage * number(boxes, &id, "self_damage", &[0., 0.]);
    if own > 0. {
        hazards::hazard_damage(game, player, own, owner, &blast);
    }
    patch(boxes, game, &id, data, zz_survivor::feet(player), owner);
    if zz_survivor::is_up(player) && !zz_survivor::is_pinned(player) {
        launch(player, number(boxes, &id, "launch_speed", &[8., 16.]));
        data.set("flying", time);
    } else {
        rearm(boxes, fx, data, time);
    }
}

pub(super) fn fuse(
    boxes: &mut Obj,
    game: &mut Obj,
    fx: &mut VarDictionary,
    data: &mut VarDictionary,
    player: &Obj,
    time: f64,
    ticking: Variant,
    reach: f64,
    air: i64,
    off_ground: f64,
    fire_gap: f64,
    max_flight: f64,
) {
    let feet = zz_survivor::feet(player);
    let flying = real(&at(data, "flying"));
    let owner = int(&player.get("entity_id"));
    if flying >= 0. {
        let airtime = time - flying;
        let landed = airtime > off_ground
            && obj(player, "controller")
                .and_then(|ctrl| obj(&ctrl, "state"))
                .is_some_and(|state| int(&state.get("mode")) != air);
        let last = at(data, "last").try_to::<Vector3>().unwrap_or_default();
        if f64::from(feet.distance_squared_to(last)) >= fire_gap * fire_gap {
            patch(boxes, game, &at(fx, "box"), data, feet, owner);
        }
        if landed || airtime >= max_flight {
            data.set("flying", -1.);
            rearm(boxes, fx, data, time);
        }
        return;
    }
    let left = real(&at(data, "boom")) - time;
    if left <= 0. {
        explode(boxes, game, fx, data, player, time);
        return;
    }
    let Some(mut hazards) = obj(game, "hazards") else {
        return;
    };
    let area = int(&at(data, "area"));
    if area == 0 {
        let id =
            hazards::landing::add(&mut hazards, ticking.to(), feet, reach, left, 0., owner, 0.);
        data.set("area", id);
    } else if let Some(row) = zz_asks::dict(&hazards, "areas").get(area) {
        row.to::<VarDictionary>().set("at", feet);
    }
}
