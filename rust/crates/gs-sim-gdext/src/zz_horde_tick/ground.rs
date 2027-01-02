//! Spawn choices for mobs, special infected and waves. The horde's own
//! random generator advances in draw order, including the second search
//! when the whole-map sample had no usable ground.
use super::{GSSimZzHordeTick, Obj, dict, flag, int, num, obj, zz_asks};
use crate::stock::Stock;
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;
use std::collections::HashSet;
type Rng = Gd<RandomNumberGenerator>;
static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &[
        "spawn_mob",
        "_mob_size",
        "_spawn_point",
        "_wave_origin",
        "_first_unseen",
        "_survivor_nodes",
        "_reaches_somebody",
        "seen_by_survivors",
        "survivor_ids",
        "survivor_position",
        "spawn_wave",
    ],
);
static GROUND: Stock = Stock::new("zz_spawn_ground.gd", &["around", "ranked"]);
static FLOW: Stock = Stock::new("gs_npc_director_flow.gd", &["has_route", "flow_of"]);

fn gap(point: Vector3, team: &PackedVector3Array) -> f64 {
    team.as_slice()
        .iter()
        .map(|&at| f64::from(point.distance_to(at)))
        .fold(f64::INFINITY, f64::min)
}

fn around(ground: &mut Obj, team: &PackedVector3Array, near: f64, far: f64) -> PackedVector3Array {
    if !GROUND.extends(ground) || GROUND.own(ground) & 1 != 0 {
        return ground.call("around", vslice![*team, near, far]).to();
    }
    let mut taken = HashSet::new();
    let cells = dict(ground, "_cells");
    let points = ground.get("_points").to::<PackedVector3Array>();
    let mut out = PackedVector3Array::new();
    for at in team.as_slice().iter().filter(|at| at.is_finite()) {
        let low = |x: f32| ((f64::from(x) - far) / 16.).floor() as i32;
        let high = |x: f32| ((f64::from(x) + far) / 16.).floor() as i32;
        for x in low(at.x)..=high(at.x) {
            for z in low(at.z)..=high(at.z) {
                let cell = Vector2i::new(x, z);
                if !taken.insert(cell) {
                    continue;
                }
                let Some(indices) = cells.get(cell) else {
                    continue;
                };
                for &i in indices.to::<PackedInt32Array>().as_slice() {
                    let Some(point) = points.get(i as usize) else {
                        continue;
                    };
                    let distance = gap(point, team);
                    if distance >= near && distance <= far {
                        out.push(point);
                    }
                }
            }
        }
    }
    out
}

fn flow_at(flow: &mut Obj, points: &[Vector3]) -> PackedFloat64Array {
    if FLOW.extends(flow) && FLOW.own(flow) == 0 {
        return crate::npc_director::route_flow(&flow.get("points").to(), points);
    }
    points
        .iter()
        .map(|&point| flow.call("flow_of", vslice![point]).to::<f64>())
        .collect()
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn ranked(
    ground: &mut Obj,
    points: &PackedVector3Array,
    team: &PackedVector3Array,
    near: f64,
    far: f64,
    flow: Option<&mut Obj>,
    party: f64,
    rng: &mut Rng,
    draws: usize,
) -> PackedVector3Array {
    if !GROUND.extends(ground) || GROUND.own(ground) & 2 != 0 {
        let flow = flow.map(|f| f.to_variant()).unwrap_or_default();
        return ground
            .call(
                "ranked",
                vslice![*points, *team, near, far, flow, party, *rng, draws as i64],
            )
            .to();
    }
    let whole = points.len() <= draws;
    let mut candidates = Vec::new();
    let mut scores = Vec::new();
    for i in 0..points.len().min(draws) {
        let index = if whole {
            i
        } else {
            rng.randi_range(0, points.len() as i32 - 1) as usize
        };
        let point = points[index];
        let distance = gap(point, team);
        if distance < near || distance > far {
            continue;
        }
        let mut score = -(distance - (near + far) * 0.5).abs();
        if whole {
            score += f64::from(rng.randf_range(0., 8.));
        }
        candidates.push(point);
        scores.push(score);
    }
    if let Some(flow) = flow {
        for (score, &value) in scores.iter_mut().zip(flow_at(flow, &candidates).as_slice()) {
            *score += (value - party).clamp(-30., 30.) * 0.5;
        }
    }
    let mut order = (0..candidates.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| (scores[b] as f32).total_cmp(&(scores[a] as f32)));
    order.into_iter().map(|index| candidates[index]).collect()
}

fn nodes(horde: &mut Obj) -> PackedInt32Array {
    if HORDE.own(horde) & 32 != 0 {
        return horde.call("_survivor_nodes", &[]).to();
    }
    let Some(mut data) = obj(horde, "spawner")
        .and_then(|s| obj(&s, "nav"))
        .and_then(|nav| obj(&nav, "data"))
    else {
        return PackedInt32Array::new();
    };
    super::near_points(&mut data, super::places(horde).to_variant()).to()
}

fn reaches(horde: &mut Obj, point: Vector3, nodes: &PackedInt32Array) -> bool {
    if HORDE.own(horde) & 64 != 0 {
        return horde
            .call("_reaches_somebody", vslice![point, *nodes])
            .booleanize();
    }
    if nodes.is_empty() {
        return true;
    }
    let Some(mut nav) = obj(horde, "spawner").and_then(|s| obj(&s, "nav")) else {
        return false;
    };
    let Some(mut data) = obj(&nav, "data") else {
        return false;
    };
    let from = super::near_points(
        &mut data,
        PackedVector3Array::from(vec![point]).to_variant(),
    )
    .to::<PackedInt32Array>();
    let Some(index) = from.get(0) else {
        return false;
    };
    static NAV: Stock = Stock::new("gs_npc_nav_graph.gd", &["reaching"]);
    let answer = if NAV.extends(&nav) && NAV.own(&nav) == 0 {
        crate::gs_npc::reach::GSSimNavReach {}.reaching(nav, from, nodes.clone())
    } else {
        nav.call(
            "reaching",
            vslice![PackedInt32Array::from(vec![index]), *nodes],
        )
        .to()
    };
    answer.get(0) == Some(1)
}

fn seen(horde: &mut Obj, point: Vector3) -> bool {
    if HORDE.own(horde) & 128 != 0 {
        return horde.call("seen_by_survivors", vslice![point]).booleanize();
    }
    super::tables(horde).is_some_and(|tables| {
        crate::zz::horde::GSSimZzHorde::seen_by(
            tables,
            horde.clone(),
            horde.get("_survivors").to(),
            point + Vector3::UP * 1.4,
        )
    })
}

/// The first of `spots` (best first) that reaches somebody and nobody sees, else infinity. Looked at in order, not all of
/// them: ninety spots times a dozen survivors' eyes was over a thousand rays.
fn first(horde: &mut Obj, spots: &PackedVector3Array) -> Vector3 {
    if HORDE.own(horde) & 16 != 0 {
        return horde.call("_first_unseen", vslice![*spots]).to();
    }
    let nodes = nodes(horde);
    spots
        .as_slice()
        .iter()
        .copied()
        .find(|&point| reaches(horde, point, &nodes) && !seen(horde, point))
        .unwrap_or(Vector3::INF)
}

pub(super) fn survivors(horde: &mut Obj) -> Vec<(StringName, Vector3)> {
    if HORDE.own(horde) & 768 != 0 {
        let ids = horde.call("survivor_ids", &[]).to::<Array<StringName>>();
        return ids
            .iter_shared()
            .map(|id| {
                let point = horde.call("survivor_position", vslice![id]).to::<Vector3>();
                (id, point)
            })
            .collect();
    }
    dict(horde, "_survivors")
        .iter_shared()
        .filter_map(|(id, facts)| {
            let row = facts.try_to::<VarDictionary>().ok()?;
            if !row.get("alive")?.booleanize() {
                return None;
            }
            Some((id.to(), row.get("position")?.to()))
        })
        .collect()
}

pub(super) fn point(
    horde: &mut Obj,
    near: f64,
    far: f64,
    ahead: bool,
    around_id: &StringName,
) -> Vector3 {
    if !HORDE.extends(horde) || HORDE.own(horde) & 4 != 0 {
        return horde
            .call("_spawn_point", vslice![near, far, ahead, *around_id])
            .to();
    }
    let (Some(director), Some(mut ground), Ok(mut rng)) = (
        obj(horde, "director"),
        obj(horde, "_near_ground"),
        horde.get("_rng").try_to::<Rng>(),
    ) else {
        return Vector3::INF;
    };
    let mut flow = obj(&director, "flow").filter(|flow| {
        ahead
            && (if FLOW.own(flow) & 1 != 0 {
                flow.clone().call("has_route", &[]).booleanize()
            } else {
                flow.get("points").to::<PackedVector3Array>().len() >= 2
            })
    });
    let team = survivors(horde);
    let points = team.iter().map(|(_, point)| *point).collect::<Vec<_>>();
    let party = flow.as_mut().map_or(0., |flow| {
        flow_at(flow, &points)
            .as_slice()
            .iter()
            .copied()
            .fold(0., f64::max)
    });
    let team = team
        .iter()
        .filter(|(id, _)| around_id.is_empty() || around_id == id)
        .map(|(_, point)| *point)
        .collect::<PackedVector3Array>();
    let ground_points = director.get("spawn_points").to::<PackedVector3Array>();
    let spots = ranked(
        &mut ground,
        &ground_points,
        &team,
        near,
        far,
        flow.as_mut(),
        party,
        &mut rng,
        90,
    );
    let spot = first(horde, &spots);
    if spot != Vector3::INF {
        return spot;
    }
    let close = around(&mut ground, &team, near, far);
    let spots = ranked(
        &mut ground,
        &close,
        &team,
        near,
        far,
        flow.as_mut(),
        party,
        &mut rng,
        240,
    );
    first(horde, &spots)
}

fn hint(entry: &Variant) -> Option<Vector3> {
    let row = entry.try_to::<godot::builtin::AnyArray>().ok()?;
    Some(Vector3::new(
        crate::game_frame::float(&row.get(0)?) as f32,
        crate::game_frame::float(&row.get(1)?) as f32,
        crate::game_frame::float(&row.get(2)?) as f32,
    ))
}

pub(super) fn origin(horde: &mut Obj) -> Vector3 {
    if HORDE.own(horde) & 8 != 0 {
        return horde.call("_wave_origin", &[]).to();
    }
    let nodes = nodes(horde);
    let Some(config) = obj(horde, "config") else {
        return Vector3::INF;
    };
    let Ok(mut rng) = horde.get("_rng").try_to::<Rng>() else {
        return Vector3::INF;
    };
    let key = crate::random::mix(u64::from(rng.randi()));
    let hints = dict(horde, "_doc")
        .get("zombie_spawns")
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
        .unwrap_or_else(crate::any_dict::no_array);
    let mut order = (0..hints.len()).collect::<Vec<_>>();
    for (draw, i) in (1..order.len()).rev().enumerate() {
        let j = (crate::random::unit_at(key, draw as i64) * (i + 1) as f64) as usize % (i + 1);
        order.swap(i, j);
    }
    let team = super::places(horde);
    let limit = num(&config, "wave_origin_far");
    let mut far = Vector3::INF;
    let mut best = f64::INFINITY;
    for i in order {
        let Some(point) = hints.get(i).and_then(|v| hint(&v)) else {
            continue;
        };
        let next = gap(point, &team);
        if next < 15. || next >= best || seen(horde, point) || !reaches(horde, point, &nodes) {
            continue;
        }
        if limit <= 0. || next <= limit {
            return point;
        }
        far = point;
        best = next;
    }
    let preferred = point(horde, 15., 90., false, &StringName::default());
    if preferred != Vector3::INF {
        return preferred;
    }
    if far != Vector3::INF {
        return far;
    }
    let Some(data) = obj(horde, "spawner")
        .and_then(|s| obj(&s, "nav"))
        .and_then(|nav| obj(&nav, "data"))
    else {
        return Vector3::INF;
    };
    let mut best = 2.;
    let mut picked = Vector3::INF;
    for &point in data.get("points").to::<PackedVector3Array>().as_slice() {
        let next = gap(point, &team);
        if next > best && reaches(horde, point, &nodes) {
            picked = point;
            best = next;
        }
    }
    picked
}

pub(crate) fn mob_size(horde: &mut Obj) -> i64 {
    if HORDE.own(horde) & 2 != 0 {
        return horde.call("_mob_size", &[]).to();
    }
    let Some(cfg) = obj(horde, "config") else {
        return 0;
    };
    let count = zz_asks::known_survivors(horde);
    let mut size = num(&cfg, "mob_size") + num(&cfg, "mob_size_per_survivor") * (count - 1) as f64;
    if flag(horde, "survival") {
        size *= num(horde, "intensity");
    }
    (size * num(horde, "mob_size_scale")).round().max(1.) as i64
}

pub(crate) fn mob(horde: &mut Obj, size: i64, target: &StringName) -> i64 {
    if !HORDE.extends(horde) || HORDE.own(horde) & 1 != 0 {
        return horde.call("spawn_mob", vslice![size, *target]).to();
    }
    let room = int(horde, "wave_room");
    let size = if flag(horde, "waves_mode") && room >= 0 {
        size.min((room - zz_asks::commons(horde) - zz_asks::pending_commons(horde)).max(0))
    } else {
        size
    };
    let team = survivors(horde);
    if team.is_empty() || size <= 0 {
        return 0;
    }
    let mut origins = Vec::new();
    for _ in 0..(1 + size / 12).min(3) {
        let spot = point(horde, 18., 55., true, &StringName::default());
        if spot != Vector3::INF {
            origins.push(spot);
        }
    }
    if origins.is_empty() {
        return 0;
    }
    let mut queue = horde.get("_pending").to::<VarArray>();
    for index in 0..size as usize {
        let id = if target.is_empty() {
            &team[index % team.len()].0
        } else {
            target
        };
        queue.push(
            &varray![
                &StringName::from("common"),
                origins[index % origins.len()],
                id,
                4i64
            ]
            .to_variant(),
        );
    }
    horde.emit_signal("mob_started", vslice![size]);
    size
}

pub(crate) fn wave(horde: &mut Obj, size: i64) -> i64 {
    if HORDE.own(horde) & 1024 != 0 {
        return horde.call("spawn_wave", vslice![size]).to();
    }
    let team = survivors(horde);
    if team.is_empty() || size <= 0 {
        return 0;
    }
    let mut origins = Vec::new();
    for _ in 0..(1 + size / 8).min(4) {
        let spot = origin(horde);
        if spot != Vector3::INF {
            origins.push(spot);
        }
    }
    if origins.is_empty() {
        return 0;
    }
    let Ok(mut rng) = horde.get("_rng").try_to::<Rng>() else {
        return 0;
    };
    let mut queue = horde.get("_pending").to::<VarArray>();
    for index in 0..size as usize {
        let id = &team[(index + rng.randi() as usize) % team.len()].0;
        queue.push(
            &varray![
                &StringName::from("common"),
                origins[index % origins.len()],
                id,
                4i64,
                &StringName::from("wave")
            ]
            .to_variant(),
        );
    }
    size
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn mob_size(mut horde: Obj) -> i64 {
        let _entered = crate::stock::entered(&horde, "_mob_size");
        mob_size(&mut horde)
    }
    #[func]
    fn spawn_mob(mut horde: Obj, size: i64, target: StringName) -> i64 {
        let _entered = crate::stock::entered(&horde, "spawn_mob");
        mob(&mut horde, size, &target)
    }
    #[func]
    fn spawn_wave(mut horde: Obj, size: i64) -> i64 {
        let _entered = crate::stock::entered(&horde, "spawn_wave");
        wave(&mut horde, size)
    }
    #[func]
    fn wave_origin(mut horde: Obj) -> Vector3 {
        let _entered = crate::stock::entered(&horde, "_wave_origin");
        origin(&mut horde)
    }
    /// Whether a zombie at `point` could walk to any survivor. A graph cut by a shut gate is two pieces, and a mob spawned
    /// in the other one presses against the gate for the whole hold-out.
    #[func]
    fn reaches_somebody(mut horde: Obj, point: Vector3) -> bool {
        let nodes = nodes(&mut horde);
        reaches(&mut horde, point, &nodes)
    }
    #[func]
    fn spawn_point(
        mut horde: Obj,
        near: f64,
        far: f64,
        ahead: bool,
        around: StringName,
    ) -> Vector3 {
        let _entered = crate::stock::entered(&horde, "_spawn_point");
        point(&mut horde, near, far, ahead, &around)
    }
}
