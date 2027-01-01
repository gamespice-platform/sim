//! Repair a board only when its gap is clear, then step survivors out of the new solid.
use super::{GSSimZzTick, MAP, Obj, Stock, dict, entry, num, obj, show, tell};
use crate::{
    game_frame::float,
    gs_npc_ai::npc,
    zz_asks,
    zz_survivor::{feet, is_alive},
    zz_tick::int,
};
use godot::classes::{Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "mend_barricade",
        "barricade_torn",
        "_clear_gap",
        "_gap_exit",
        "_gap_spot",
        "ground_mask",
    ],
);

fn bounds(map: &mut Obj, id: &GString) -> Aabb {
    if MAP.own(map) & 2 != 0 {
        return map.call("barricade_bounds", vslice![*id]).to();
    }
    entry(map, "_barricades", id).map_or(Aabb::default(), |row| row.at("bounds").to())
}

fn floor(
    game: &mut Obj,
    map: &Obj,
    candidate: Vector3,
    from: Vector3,
    gap: Aabb,
) -> Option<Vector3> {
    if GAME.own(game) & 16 != 0 {
        let at = game
            .call("_gap_spot", vslice![candidate, from, gap])
            .to::<Vector3>();
        return at.is_finite().then_some(at);
    }
    let bounds = if crate::zz_own::says_again(map, &["bounds"]) {
        map.clone().call("bounds", &[]).to::<Aabb>()
    } else {
        map.get("_bounds").to::<Aabb>()
    };
    let end = bounds.position + bounds.size;
    if bounds.size != Vector3::ZERO
        && (candidate.x < bounds.position.x
            || candidate.x > end.x
            || candidate.z < bounds.position.z
            || candidate.z > end.z)
    {
        return None;
    }
    let Some(world) = game
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|node| node.get_world_3d())
    else {
        return Some(candidate);
    };
    let mut space = world.get_direct_space_state()?;
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_from(candidate + Vector3::UP * 0.5);
    ray.set_to(candidate + Vector3::DOWN);
    let mask = if GAME.own(game) & 32 != 0 {
        game.call("ground_mask", &[]).to::<i64>()
    } else {
        zz_asks::world_mask(game)
            | obj(game, "physics").map_or(0, |physics| zz_asks::layer_mask(&physics, "clip"))
    };
    ray.set_collision_mask(mask as u32);
    let spot = space.intersect_ray(&ray).get("position")?.to::<Vector3>();
    if (spot.y - from.y).abs() > 0.6 {
        return None;
    }
    let corner = gap.position + gap.size;
    let edge = Vector3::new(
        spot.x.clamp(gap.position.x, corner.x),
        spot.y,
        spot.z.clamp(gap.position.z, corner.z),
    );
    let chest = Vector3::UP * 0.9;
    let step = (spot - edge).normalized_or_zero() * 0.1;
    if !super::clear(game, edge + step + chest, spot + chest) {
        return None;
    }
    for dir in [
        Vector3::RIGHT,
        Vector3::LEFT,
        Vector3::BACK,
        Vector3::FORWARD,
    ] {
        if !super::clear(game, spot + chest, spot + chest + dir * 0.4) {
            return None;
        }
    }
    Some(spot)
}

fn exit(game: &mut Obj, map: &Obj, gap: Aabb, at: Vector3) -> Option<Vector3> {
    let across = gap.size.x < gap.size.z;
    if GAME.own(game) & 8 != 0 {
        let spot = game
            .call("_gap_exit", vslice![gap, at, across])
            .to::<Vector3>();
        return spot.is_finite().then_some(spot);
    }
    let end = gap.position + gap.size;
    let (lo, hi, here) = if across {
        (gap.position.x, end.x, at.x)
    } else {
        (gap.position.z, end.z, at.z)
    };
    let near_hi = (hi - here).abs() <= (here - lo).abs();
    let mut candidates = Vec::new();
    for margin in [0.5, 0.9, 1.4] {
        for upper in [near_hi, !near_hi] {
            let edge = if upper { hi + margin } else { lo - margin };
            candidates.push(if across {
                Vector3::new(edge, at.y, at.z)
            } else {
                Vector3::new(at.x, at.y, edge)
            });
        }
    }
    let mut ends = Vec::new();
    for margin in [0.5, 0.9, 1.4] {
        for upper in [true, false] {
            if across {
                ends.push(Vector3::new(
                    at.x,
                    at.y,
                    if upper {
                        end.z + margin
                    } else {
                        gap.position.z - margin
                    },
                ));
            } else {
                ends.push(Vector3::new(
                    if upper {
                        end.x + margin
                    } else {
                        gap.position.x - margin
                    },
                    at.y,
                    at.z,
                ));
            }
        }
    }
    ends.sort_by(|a, b| {
        a.distance_squared_to(at)
            .total_cmp(&b.distance_squared_to(at))
    });
    candidates.extend(ends);
    candidates
        .into_iter()
        .find_map(|c| floor(game, map, c, at, gap))
}

fn clear_gap(game: &mut Obj, map: &Obj, id: &GString, gap: Aabb) {
    if GAME.own(game) & 4 != 0 {
        game.call("_clear_gap", vslice![*id]);
        return;
    }
    let end = gap.position + gap.size;
    for mut player in zz_asks::survivors(game) {
        let at = feet(&player);
        if !is_alive(&player)
            || at.y < gap.position.y - 0.2
            || at.y > end.y
            || at.x < gap.position.x - 0.4
            || at.x > end.x + 0.4
            || at.z < gap.position.z - 0.4
            || at.z > end.z + 0.4
        {
            continue;
        }
        if let Some(to) = exit(game, map, gap, at) {
            let yaw = obj(&player, "controller")
                .and_then(|controller| obj(&controller, "state"))
                .map_or(0., |s| crate::fps_state::value::<f64>(&s, "yaw"));
            #[cfg(feature = "volumes")]
            crate::zz::volume_contacts::warp_player(&mut player, to, yaw);
            #[cfg(not(feature = "volumes"))]
            player.call("place_at", vslice![to, yaw]);
        }
    }
}

pub(crate) fn repair(game: &mut Obj, index: i64, mut by: Option<Obj>) -> bool {
    if GAME.own(game) & 1 != 0 {
        return game.call("mend_barricade", vslice![index, by]).booleanize();
    }
    let Some(id) = dict(game, "map_doc")
        .get("barricades")
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
        .and_then(|rows| rows.get(index as usize))
        .and_then(|row| row.try_to::<VarDictionary>().ok())
        .and_then(|row| row.get("id"))
        .map(|id| id.stringify())
    else {
        return false;
    };
    let Some(mut board) = entry(game, "barricades", &id).filter(|board| !board.is_empty()) else {
        return false;
    };
    let torn = if GAME.own(game) & 2 != 0 {
        game.call("barricade_torn", vslice![id]).booleanize()
    } else {
        zz_asks::barricade_torn(game, &id.to_variant())
    };
    if torn {
        if let Some(by) = by {
            game.emit_signal(
                "refused",
                vslice![
                    by.get("player_id"),
                    "They are tearing at it. Clear them off first."
                ],
            );
        }
        return false;
    }
    let (Some(mut map), Some(config)) = (obj(game, "map"), obj(game, "config")) else {
        return false;
    };
    let broken = !board.at("intact").booleanize();
    let gap = bounds(&mut map, &id);
    if broken && let Some(horde) = obj(game, "horde") {
        let box_ = gap.grow(0.4);
        let end = box_.position + box_.size;
        for zombie in crate::zz::hazards::landing::near(
            &horde,
            box_.center(),
            f64::from(box_.size.length()) * 0.5 + 0.5,
        ) {
            let p = npc::position(&zombie);
            if npc::is_alive(&zombie)
                && p.x >= box_.position.x
                && p.x <= end.x
                && p.z >= box_.position.z
                && p.z <= end.z
            {
                if let Some(by) = by {
                    game.emit_signal(
                        "refused",
                        vslice![by.get("player_id"), "Something is in the gap."],
                    );
                }
                return false;
            }
        }
    }
    let max = float(&board.at("max"));
    let health = (float(&board.at("health")) + num(&config, "barricade_repair")).min(max);
    let fraction = health / max;
    board.set("health", health);
    board.set("intact", true);
    show(&mut map, &id, true, fraction);
    if broken {
        clear_gap(game, &map, &id, gap);
        tell(game);
    }
    game.emit_signal("barricade_changed", vslice![id, fraction, true]);
    if let Some(by) = by.as_mut() {
        let points = (int(by, "points") + 1).to_variant();
        by.set("points", &points);
    }
    true
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn mend_barricade(mut game: Obj, index: i64, by: Option<Obj>) -> bool {
        let _entered = crate::stock::entered(&game, "mend_barricade");
        repair(&mut game, index, by)
    }
}
