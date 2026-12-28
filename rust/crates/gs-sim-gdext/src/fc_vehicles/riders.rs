//! The seated players' bodies: hidden in a closed hull, else on their seat in its pose.

use std::collections::HashMap;

use godot::builtin::{AnyDictionary, EulerOrder};
use godot::classes::Node3D;
use godot::prelude::*;

use super::gunner::Gunner;
use super::{Kept, Own};
use crate::vehicle_game::{GSSimVehicleRider, num, object};
use crate::vehicle_match::{alive, closed, dict, node_of, seat_of, text, vector, whole};

fn body_of(player: &Gd<Object>) -> Option<Gd<Node3D>> {
    object(player, "body_mesh").and_then(|b| b.try_cast::<Node3D>().ok())
}

fn player_of(players: &AnyDictionary, id: i64) -> Option<Gd<Object>> {
    players
        .get(id)
        .and_then(|p| p.try_to::<Option<Gd<Object>>>().ok())
        .flatten()
}

fn riding(player: &mut Gd<Object>, pose: &str) {
    if text(player, "_riding") != pose {
        player.call("set_riding", &[StringName::from(pose).to_variant()]);
    }
}

/// Every rider of `seats`, then those who left theirs since the last call.
pub(super) fn show(
    kept: &mut Kept,
    fleet: &HashMap<i64, Gd<Object>>,
    seats: &[(i64, i64, String)],
    game: &Gd<Object>,
    me: Option<&Own>,
) {
    // Every frame, so it cannot outlive the seat: a rider can leave before the body it asks for is built.
    if let Some(me) = me {
        me.player.clone().set("chase_view", &false.to_variant());
    }
    if seats.is_empty() && kept.bodies.is_empty() {
        return;
    }
    let players = dict(game, "_players");
    for (id, vehicle, at) in seats {
        let (Some(mut player), Some(vehicle)) = (player_of(&players, *id), fleet.get(vehicle))
        else {
            continue;
        };
        let Some(def) = object(vehicle, "def") else {
            continue;
        };
        let mine = me.is_some_and(|me| me.player == player);
        let shown = !closed(&def) && (!mine || me.is_some_and(|me| me.third));
        // Before the body is asked for: with the own body off, the player only builds one when this says it is seen.
        if mine {
            let seen = shown && alive(&player) && node_of(vehicle).is_some();
            player.set("chase_view", &seen.to_variant());
        }
        let Some(mut body) = body_of(&player) else {
            continue;
        };
        // A dead rider's body is the ragdoll's to hide: showing it here leaves a corpse sitting in the seat.
        kept.bodies.insert(*id);
        if !alive(&player) {
            continue;
        }
        body.set_visible(shown);
        if shown {
            pose(kept, *id, &player, vehicle, at);
        }
    }
    let left: Vec<i64> = kept
        .bodies
        .iter()
        .filter(|id| !seats.iter().any(|(seated, ..)| seated == *id))
        .copied()
        .collect();
    for id in left {
        if let Some(mut player) = player_of(&players, id)
            && let Some(mut body) = body_of(&player)
        {
            riding(&mut player, "");
            body.set_position(Vector3::ZERO);
            // Held until the respawn: with no ragdoll, nothing else would show a body hidden in a closed hull.
            if !alive(&player) {
                continue;
            }
            let mine = me.is_some_and(|me| me.player == player);
            body.set_visible(!mine || player.get("third_person").booleanize());
        }
        kept.bodies.remove(&id);
        kept.gunners.remove(&id);
    }
    if kept.bodies.is_empty() {
        kept.drops.clear();
    }
}

/// How far a figure sinks into a seat; the figure is asked once for each skeleton and height it has.
fn drop_of(kept: &mut Kept, figure: &mut Gd<Object>) -> f64 {
    let skeleton = object(figure, "_skeleton").map(|s| s.instance_id());
    let height = num(&figure.get("height"));
    if let (Some(skeleton), Some(height)) = (skeleton, height) {
        let id = figure.instance_id();
        if let Some(&(of, at, drop)) = kept.drops.get(&id)
            && of == skeleton
            && at == height
        {
            return drop;
        }
        let drop = num(&figure.call("seat_height", &[])).unwrap_or(0.0);
        kept.drops.insert(id, (skeleton, height, drop));
        return drop;
    }
    num(&figure.call("seat_height", &[])).unwrap_or(0.0)
}

/// One seen rider on its seat. Runs after the player has drawn itself, so this placement is the one on screen.
pub(super) fn pose(
    kept: &mut Kept,
    id: i64,
    player: &Gd<Object>,
    vehicle: &Gd<Object>,
    seat_id: &str,
) {
    let (Some(node), Some(def)) = (node_of(vehicle), object(vehicle, "def")) else {
        return;
    };
    let (Some(seat), Some(body)) = (seat_of(&def, seat_id), body_of(player)) else {
        return;
    };
    let meta = dict(&seat, "meta");
    let drives = seat.get("drives").booleanize();
    let fires = seat.get("may_fire").booleanize();
    let stance = match meta.get("pose") {
        Some(pose) => pose.to_string(),
        None if drives => "drive".to_owned(),
        None if fires => "stand".to_owned(),
        None => "sit".to_owned(),
    };
    riding(&mut player.clone(), &stance);
    let stands = stance == "stand";
    let mut figure = object(player, "figure");
    let drop = match &mut figure {
        Some(figure) if !stands => drop_of(kept, figure),
        _ => 0.0,
    };
    let path = seat.get("attach_path");
    let attach = path
        .try_to::<NodePath>()
        .unwrap_or_else(|_| NodePath::from(&path.to_string()));
    let mut facing = meta.get("facing_deg").and_then(|v| num(&v)).unwrap_or(0.0);
    let gunner = match &mut figure {
        Some(figure) if fires && !drives || meta.contains_key("grips") => {
            let of = whole(vehicle, "instance_id");
            let fits = kept
                .gunners
                .get(&id)
                .is_some_and(|gunner| gunner.fits(figure, of, seat_id));
            if !fits {
                let made = Gunner::new(figure, vehicle, of, &def, &seat, &attach);
                kept.gunners.insert(id, made);
            }
            kept.gunners.get_mut(&id)
        }
        // Moved from a gun to a seat without one: the old grip must not stay with them.
        _ => {
            kept.gunners.remove(&id);
            None
        }
    };
    if let Some(gunner) = &gunner {
        let ring = gunner.ring.as_ref().filter(|r| r.is_instance_valid());
        let swivel = gunner.swivel.as_ref().filter(|s| s.is_instance_valid());
        if let (true, Some(ring)) = (stands, ring) {
            // A stander's seat hangs from the gun ring: the body turns round with it.
            let hull = node.get_global_basis().orthonormalized();
            let turn = hull.inverse() * ring.get_global_basis().orthonormalized();
            facing += f64::from(turn.get_euler_with(EulerOrder::YXZ).y).to_degrees();
        } else if let (false, Some(swivel)) = (stands, swivel) {
            // A sitter swivels on the stool.
            facing += (f64::from(swivel.get_rotation().y) - gunner.centre).to_degrees();
        }
    }
    let offset = vector(&seat, "seat_offset");
    GSSimVehicleRider::seated(body, node, attach, offset, drop, facing);
    if let Some(gunner) = gunner {
        gunner.hold();
    }
}
