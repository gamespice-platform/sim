//! A map's flight envelope. The map reader and the height picker share one
//! time budget. A strike that starts early can still force a full map read.
use super::*;
mod shot;
use crate::game_frame::num;
use crate::stock::Stock;
use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
pub(super) use shot::{drop_rock, fly, impact, release};

static FIELD: Stock = Stock::new(
    "zz_sky_field.gd",
    &["warm", "play_ground", "sight", "_detect", "_warm_step"],
);
static GAME: Stock = Stock::new("zz_game.gd", &["ray_hit", "world_mask"]);
const HEIGHTS: [f32; 7] = [10., 14., 20., 28., 36., 46., 60.];
const DIRECTIONS: [Vector3; 4] = [
    Vector3::RIGHT,
    Vector3::LEFT,
    Vector3::FORWARD,
    Vector3::BACK,
];
const OPEN: f32 = 28.0;
const BUDGET: i64 = 1500;

fn vector(value: Variant) -> Vector3 {
    if let Ok(vector) = value.try_to::<Vector3>() {
        return vector;
    }
    let Ok(row) = value.try_to::<AnyArray>() else {
        return Vector3::ZERO;
    };
    if row.len() < 3 {
        return Vector3::ZERO;
    }
    Vector3::new(
        float(&row.at(0)) as f32,
        float(&row.at(1)) as f32,
        float(&row.at(2)) as f32,
    )
}

fn points(map: &Obj) -> Array<Vector3> {
    let mut points = Vec::new();
    let doc = crate::zz_asks::dict(map, "doc");
    let rows = |v: Option<Variant>| {
        v.and_then(|v| v.try_to::<AnyArray>().ok())
            .unwrap_or_else(crate::any_dict::no_array)
    };
    if let Some(spawns) = doc
        .get("spawns")
        .and_then(|v| v.try_to::<AnyDictionary>().ok())
    {
        for (_, list) in spawns.iter_shared() {
            for row in rows(Some(list))
                .iter_shared()
                .filter_map(|v| v.try_to::<VarDictionary>().ok())
            {
                points.push(vector(row.get("at").unwrap_or_default()));
            }
        }
    }
    for at in rows(doc.get("zombie_spawns"))
        .iter_shared()
        .filter(|v| v.try_to::<AnyArray>().is_ok())
    {
        points.push(vector(at));
    }
    if let Some(nav) = doc
        .get("nav")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        for row in rows(nav.get("floors"))
            .iter_shared()
            .filter_map(|v| v.try_to::<AnyArray>().ok())
            .filter(|v| v.len() >= 5)
        {
            points.push(Vector3::new(
                ((float(&row.at(0)) + float(&row.at(2))) * 0.5) as f32,
                float(&row.at(4)) as f32,
                ((float(&row.at(1)) + float(&row.at(3))) * 0.5) as f32,
            ));
        }
    }
    if let Some(mut terrain) = obj(map, "terrain")
        && let Ok(walked) = terrain
            .call("walk_points", vslice![12.0])
            .try_to::<PackedVector3Array>()
    {
        points.extend_from_slice(walked.as_slice());
    }
    if points.len() > 60 {
        return (0..60).map(|i| points[i * points.len() / 60]).collect();
    }
    points.into_iter().collect()
}

fn begin(field: &mut Obj, map: &Obj) {
    let mut region = map.get("boundary_region").to::<Aabb>();
    if region.size == Vector3::ZERO {
        region = map.clone().call("playable_region", &[]).to();
    }
    let doc = crate::zz_asks::dict(map, "doc");
    let boxes = doc
        .get("boxes")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .unwrap_or_else(crate::any_dict::no_array);
    field.set("_map_id", &map.instance_id().to_i64().to_variant());
    field.set("_region", &region.to_variant());
    field.set("_boxes", &boxes.to_variant());
    field.set("_read_at", &0_i64.to_variant());
    field.set("_sky", &Aabb::default().to_variant());
    field.set("_all", &Aabb::default().to_variant());
    field.set("_have_sky", &false.to_variant());
    field.set("_have_all", &false.to_variant());
    field.get("_hidden").to::<Array<Aabb>>().clear();
    field.set("_picking", &false.to_variant());
    field.set("_reading", &true.to_variant());
}

fn finish(field: &mut Obj, map: &Obj) {
    field.set("_reading", &false.to_variant());
    field.set("_boxes", &VarArray::new().to_variant());
    let mut region = field.get("_region").to::<Aabb>();
    if region.size == Vector3::ZERO {
        region = if flag(field, "_have_all") {
            field.get("_all").to()
        } else {
            Aabb::new(Vector3::new(-40., 0., -40.), Vector3::new(80., 8., 80.))
        };
        field.set("_region", &region.to_variant());
    }
    let extent = if flag(field, "_have_sky") {
        field.get("_sky").to::<Aabb>()
    } else {
        region.grow(40.)
    };
    field.set("_extent", &extent.to_variant());
    let ground = if FIELD.own(field) & 2 != 0 {
        field.call("play_ground", &[]).to()
    } else {
        points(map)
    };
    let mut heights: Vec<f32> = ground.iter_shared().map(|at| at.y).collect();
    heights.sort_by(f32::total_cmp);
    let base = if heights.is_empty() {
        region.position.y
    } else {
        heights[(heights.len() - 1) * 4 / 5]
    };
    let hidden: Array<Aabb> = field
        .get("_hidden")
        .to::<Array<Aabb>>()
        .iter_shared()
        .filter(|bounds| bounds.position.y + bounds.size.y > base + 3.)
        .map(|bounds| bounds.grow(0.1))
        .collect();
    field.set("_hidden", &hidden.to_variant());
    let altitude = base + OPEN;
    field.set("_altitude", &altitude.to_variant());
    field.set("_ground", &ground.to_variant());
    field.set("_base", &base.to_variant());
    field.set(
        "_half",
        &(extent.size.x.max(extent.size.z) * 0.5)
            .clamp(30., 70.)
            .to_variant(),
    );
    field.set("_picking", &(!ground.is_empty()).to_variant());
    field.set("_pick_height", &0_i64.to_variant());
    field.set("_pick_point", &0_i64.to_variant());
    field.set("_pick_ray", &0_i64.to_variant());
    field.set("_pick_total", &0.0.to_variant());
    field.set("_pick_score", &(-1.0).to_variant());
    field.set("_pick_best", &altitude.to_variant());
}

fn read(field: &mut Obj, map: &Obj, until: i64) {
    let boxes = crate::zz_asks::list(field, "_boxes");
    let mut index = int(field, "_read_at") as usize;
    let mut sky = flag(field, "_have_sky").then(|| field.get("_sky").to::<Aabb>());
    let mut all = flag(field, "_have_all").then(|| field.get("_all").to::<Aabb>());
    let mut hidden = field.get("_hidden").to::<Array<Aabb>>();
    while index < boxes.len() {
        let row = boxes.at(index).to::<VarDictionary>();
        index += 1;
        let size = vector(row.get("size").unwrap_or_default());
        let bounds = Aabb::new(vector(row.get("at").unwrap_or_default()) - size * 0.5, size);
        let kind = row.get("kind").unwrap_or_default().stringify().to_string();
        if kind == "sky" {
            sky = Some(sky.map_or(bounds, |old| old.merge(bounds)));
        } else {
            all = Some(all.map_or(bounds, |old| old.merge(bounds)));
            if kind == "clip" || kind == "nodraw" {
                hidden.push(bounds);
            }
        }
        if crate::zz_tick::usec() >= until {
            break;
        }
    }
    field.set("_read_at", &(index as i64).to_variant());
    if let Some(sky) = sky {
        field.set("_sky", &sky.to_variant());
        field.set("_have_sky", &true.to_variant());
    }
    if let Some(all) = all {
        field.set("_all", &all.to_variant());
        field.set("_have_all", &true.to_variant());
    }
    if index == boxes.len() && crate::zz_tick::usec() < until {
        finish(field, map);
    }
}

struct Ray {
    game: Obj,
    space: Option<(
        Gd<PhysicsDirectSpaceState3D>,
        Gd<PhysicsRayQueryParameters3D>,
    )>,
    custom: bool,
}

impl Ray {
    fn new(game: Obj) -> Self {
        let custom = !GAME.extends(&game) || GAME.own(&game) != 0;
        let space = game
            .clone()
            .try_cast::<Node3D>()
            .ok()
            .and_then(|node| node.get_world_3d())
            .and_then(|world| world.get_direct_space_state())
            .map(|space| {
                let mut query = PhysicsRayQueryParameters3D::new_gd();
                query.set_collision_mask(crate::zz_asks::world_mask(&game) as u32);
                (space, query)
            });
        Self {
            game,
            space,
            custom,
        }
    }

    fn hit(&mut self, from: Vector3, to: Vector3) -> Vector3 {
        if self.custom {
            return self.game.call("ray_hit", vslice![from, to]).to();
        }
        let Some((space, query)) = &mut self.space else {
            return Vector3::INF;
        };
        query.set_from(from);
        query.set_to(to);
        space
            .intersect_ray(&*query)
            .get("position")
            .and_then(|v| v.try_to().ok())
            .unwrap_or(Vector3::INF)
    }

    fn sight(
        &mut self,
        field: &mut Obj,
        hidden: &Array<Aabb>,
        from: Vector3,
        to: Vector3,
    ) -> Vector3 {
        if FIELD.own(field) & 4 != 0 {
            return field.call("sight", vslice![from, to]).to();
        }
        let mut start = from;
        for _ in 0..6 {
            let hit = self.hit(start, to);
            if hit == Vector3::INF {
                return hit;
            }
            let Some(bounds) = hidden.iter_shared().find(|b| b.contains_point(hit)) else {
                return hit;
            };
            if bounds.contains_point(to) {
                start = to;
                continue;
            }
            let delta = to - hit;
            let end = bounds.position + bounds.size;
            let mut distance = 1.0_f32;
            for (axis, lo, hi, at) in [
                (delta.x, bounds.position.x, end.x, hit.x),
                (delta.y, bounds.position.y, end.y, hit.y),
                (delta.z, bounds.position.z, end.z, hit.z),
            ] {
                if axis > 0.0 {
                    distance = distance.min((hi - at) / axis);
                }
                if axis < 0.0 {
                    distance = distance.min((lo - at) / axis);
                }
            }
            start = (hit + delta * distance).move_toward(to, 0.05);
        }
        Vector3::INF
    }
}

fn pick(field: &mut Obj, game: Obj, until: i64) {
    let ground = field.get("_ground").to::<Array<Vector3>>();
    let count = ground.len().min(8);
    if count == 0 {
        return;
    }
    let hidden = field.get("_hidden").to::<Array<Aabb>>();
    let base = num(field, "_base") as f32;
    let half = num(field, "_half") as f32;
    let mut height = int(field, "_pick_height") as usize;
    let mut point = int(field, "_pick_point") as usize;
    let mut step = int(field, "_pick_ray") as usize;
    let mut score = num(field, "_pick_score");
    let mut best = num(field, "_pick_best");
    let mut total = num(field, "_pick_total");
    let mut ray = Ray::new(game);
    while height < HEIGHTS.len() {
        let eye = ground.at(point * ground.len() / count) + Vector3::UP * 1.6;
        let mid = Vector3::new(eye.x, (base + HEIGHTS[height]).max(eye.y + 1.), eye.z);
        if step < 4 {
            let look = mid + DIRECTIONS[step] * 30.;
            if ray.sight(field, &hidden, eye, look) == Vector3::INF {
                total += 2.;
                step = 4;
            } else {
                step += 1;
            }
        } else if step == 4 {
            step = if ray.sight(field, &hidden, eye, mid) == Vector3::INF {
                5
            } else {
                9
            };
        } else {
            let hit = ray.sight(field, &hidden, mid, mid + DIRECTIONS[step - 5] * half);
            total += if hit == Vector3::INF {
                0.25
            } else {
                f64::from(mid.distance_to(hit) / half) * 0.25
            };
            step += 1;
        }
        if step == 9 {
            step = 0;
            point += 1;
            if point == count {
                let h = HEIGHTS[height];
                let next = total / count as f64 + f64::from(h.min(OPEN) / OPEN) * 0.5;
                if next > score {
                    score = next;
                    best = f64::from(base + h);
                }
                height += 1;
                point = 0;
                total = 0.0;
            }
        }
        if crate::zz_tick::usec() >= until {
            break;
        }
    }
    field.set("_pick_height", &(height as i64).to_variant());
    field.set("_pick_point", &(point as i64).to_variant());
    field.set("_pick_ray", &(step as i64).to_variant());
    field.set("_pick_total", &total.to_variant());
    field.set("_pick_score", &score.to_variant());
    field.set("_pick_best", &best.to_variant());
    if height == HEIGHTS.len() {
        field.set("_altitude", &best.to_variant());
        field.set("_picking", &false.to_variant());
    }
}

pub(super) fn warm(field: &mut Obj, game: &Obj, map: &Obj) {
    if !FIELD.extends(field) || FIELD.own(field) & 1 != 0 {
        field.call("warm", &[]);
        return;
    }
    if map.instance_id().to_i64() != int(field, "_map_id") {
        let waited = int(field, "_waited") + 1;
        field.set("_waited", &(waited % 10).to_variant());
        if waited >= 10 {
            begin(field, map);
        }
        return;
    }
    let until = crate::zz_tick::usec() + BUDGET;
    if FIELD.own(field) & 16 != 0 {
        while flag(field, "_reading") || flag(field, "_picking") {
            field.call("_warm_step", &[]);
            if crate::zz_tick::usec() >= until {
                break;
            }
        }
        return;
    }
    if flag(field, "_reading") {
        read(field, map, until);
    }
    if flag(field, "_picking") && crate::zz_tick::usec() < until {
        pick(field, game.clone(), until);
    }
}

fn detect(field: &mut Obj, game: &Obj) {
    if FIELD.own(field) & 8 != 0 {
        field.call("_detect", &[]);
        return;
    }
    let Some(map) = obj(game, "map") else {
        field.set(
            "_extent",
            &Aabb::new(Vector3::new(-60., 0., -60.), Vector3::new(120., 0., 120.)).to_variant(),
        );
        field.set("_altitude", &OPEN.to_variant());
        field.set("_reading", &false.to_variant());
        field.set("_picking", &false.to_variant());
        return;
    };
    if map.instance_id().to_i64() != int(field, "_map_id") {
        begin(field, &map);
    }
    if flag(field, "_reading") {
        read(field, &map, i64::MAX);
    }
}

#[godot_api(secondary)]
impl GSSimZzSmallTicks {
    #[func]
    fn warm_sky(mut field: Obj) {
        let _entered = crate::stock::entered(&field, "warm");
        if let Some(game) = obj(&field, "game")
            && let Some(map) = obj(&game, "map")
        {
            warm(&mut field, &game, &map);
        }
    }

    #[func]
    fn detect_sky(mut field: Obj, complete: bool) {
        let _entered = crate::stock::entered(&field, "_detect");
        let Some(game) = obj(&field, "game") else {
            return;
        };
        detect(&mut field, &game);
        if complete && flag(&field, "_picking") {
            pick(&mut field, game, i64::MAX);
        }
    }

    #[func]
    fn sky_ground(field: Obj) -> Array<Vector3> {
        obj(&field, "game")
            .and_then(|game| obj(&game, "map"))
            .map_or_else(Array::new, |map| points(&map))
    }

    #[func]
    fn sky_sight(mut field: Obj, from: Vector3, to: Vector3) -> Vector3 {
        let _entered = crate::stock::entered(&field, "sight");
        let Some(game) = obj(&field, "game") else {
            return Vector3::INF;
        };
        let hidden = field.get("_hidden").to::<Array<Aabb>>();
        Ray::new(game).sight(&mut field, &hidden, from, to)
    }
}
