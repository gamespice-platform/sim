//! Start points are filtered against live map entities before selecting a seat.
//! Placement on threaded servers defers the clearance query until the next tick.
use super::{Obj, Stock, dict, flag, float, int, list, obj};
use crate::zz_tick::{GSSimZzTick, as_obj, rows};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{
    CapsuleShape3D, Engine, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
    PhysicsShapeQueryParameters3D,
};
use godot::prelude::*;

static MAP: Stock = Stock::new(
    "zz_map.gd",
    &[
        "spawn",
        "spawn_enabled",
        "clear_spot",
        "_fits",
        "moving_node_named",
        "id",
    ],
);
static MECH: Stock = Stock::new("zz_mechanics.gd", &["spawn_entities", "node_named"]);
static PHYSICS: Stock = Stock::new("gs_physics_layout.gd", &["collision_mask", "_ensure_built"]);
static LAYER: Stock = Stock::new("gs_physics_layer.gd", &["mask"]);
static GATE: Stock = Stock::new("gs_tick_gate.gd", &["run", "waits"]);
const HEIGHT: f32 = 1.83;

pub(super) fn player_mask(layout: &mut Obj) -> u32 {
    if PHYSICS.extends(layout) && PHYSICS.own(layout) == 0 && flag(layout, "_built") {
        let layers = dict(layout, "_by_id");
        if let Some(layer) = layers
            .get(&StringName::from("player"))
            .and_then(|v| as_obj(&v))
        {
            let mut mask = 0;
            for key in rows(&layer.get("collides_with")) {
                if let Some(other) = layers.get(&key).and_then(|v| as_obj(&v)) {
                    if LAYER.own(&other) != 0 {
                        return layout
                            .call("collision_mask", vslice![StringName::from("player")])
                            .to::<i64>() as u32;
                    }
                    mask |= 1u32
                        .checked_shl(int(&other, "bit") as u32)
                        .unwrap_or_default();
                }
            }
            return mask;
        }
    }
    layout
        .call("collision_mask", vslice![StringName::from("player")])
        .to::<i64>() as u32
}

fn space_open(map: &Obj) -> bool {
    Engine::singleton().is_in_physics_frame()
        || !map
            .get_script()
            .is_some_and(|script| script.get("threaded_physics").booleanize())
}

fn queries(
    mask: u32,
) -> (
    Gd<PhysicsShapeQueryParameters3D>,
    Gd<PhysicsRayQueryParameters3D>,
) {
    let mut shape = CapsuleShape3D::new_gd();
    shape.set_radius(0.4064);
    shape.set_height(HEIGHT);
    let mut query = PhysicsShapeQueryParameters3D::new_gd();
    query.set_shape(&shape);
    query.set_collision_mask(mask);
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_collision_mask(mask);
    (query, ray)
}

fn fits(
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    query: &mut Gd<PhysicsShapeQueryParameters3D>,
    ray: &mut Gd<PhysicsRayQueryParameters3D>,
    feet: Vector3,
) -> bool {
    query.set_transform(Transform3D::new(
        Basis::IDENTITY,
        feet + Vector3::UP * (HEIGHT * 0.5 + 0.08),
    ));
    if !space
        .intersect_shape_ex(&*query)
        .max_results(1)
        .done()
        .is_empty()
    {
        return false;
    }
    ray.set_from(feet + Vector3::UP * 0.5);
    ray.set_to(feet + Vector3::DOWN * 0.6);
    !space.intersect_ray(&*ray).is_empty()
}

fn clear(map: &mut Obj, at: Vector3) -> Vector3 {
    if !MAP.extends(map) || MAP.own(map) & 4 != 0 {
        return map.call("clear_spot", vslice![at]).to();
    }
    let Some(mut physics) = obj(map, "physics") else {
        return at;
    };
    let Some(mut space) = map
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .filter(|n| n.is_inside_tree() && space_open(map))
        .and_then(|n| n.get_world_3d())
        .and_then(|w| w.get_direct_space_state())
    else {
        return at;
    };
    let mask = player_mask(&mut physics);
    let (mut query, mut ray) = queries(mask);
    let custom = MAP.own(map) & 8 != 0;
    let mut test = |spot: Vector3| {
        if custom {
            map.call("_fits", vslice![space, i64::from(mask), spot])
                .booleanize()
        } else {
            fits(&mut space, &mut query, &mut ray, spot)
        }
    };
    if test(at) {
        return at;
    }
    for reach in 1..=6 {
        for step in 0..12 {
            let angle = std::f64::consts::TAU * f64::from(step) / 12.;
            let spot = at
                + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32) * (reach as f32 * 0.5);
            if test(spot) {
                return spot;
            }
        }
    }
    at
}

fn points(mechanics: &mut Obj) -> AnyArray {
    if !MECH.extends(mechanics) || MECH.own(mechanics) & 1 != 0 {
        return mechanics.call("spawn_entities", &[]).to();
    }
    let mut out = VarArray::new();
    if let Some(mut logic) = obj(mechanics, "_logic") {
        for mut entity in list(&logic, "entities")
            .iter_shared()
            .filter_map(|v| as_obj(&v))
        {
            if !entity
                .get("classname")
                .to_string()
                .to_lowercase()
                .starts_with("info_player")
            {
                continue;
            }
            #[cfg(feature = "movers")]
            let origin = crate::map_entities::origin(&mut entity, &logic);
            #[cfg(not(feature = "movers"))]
            let origin = entity.call("origin", vslice![logic]).to::<Vector3>();
            out.push(&vdict!{"name"=>&entity.get("targetname"),"origin"=>origin,"enabled"=>&entity.get("enabled")}.to_variant());
        }
    }
    out.upcast_any_array()
}

fn position(entry: &AnyDictionary) -> Vector3 {
    let Some(at) = entry.get("at") else {
        return Vector3::ZERO;
    };
    if let Ok(pos) = at.try_to::<Vector3>() {
        return pos;
    }
    let values = rows(&at);
    if values.len() < 3 {
        return Vector3::ZERO;
    }
    Vector3::new(
        float(&values[0]) as f32,
        float(&values[1]) as f32,
        float(&values[2]) as f32,
    )
}

fn enabled(entry: &AnyDictionary, points: &AnyArray) -> bool {
    let name = entry
        .get("name")
        .map_or_else(String::new, |v| v.to_string());
    let at = position(entry);
    let mut best = None;
    let mut distance = if name.is_empty() { 0.75 } else { f32::INFINITY };
    for point in points
        .iter_shared()
        .filter_map(|v| v.try_to::<AnyDictionary>().ok())
    {
        if !name.is_empty()
            && point
                .at("name")
                .to_string()
                .trim()
                .chars()
                .take(64)
                .collect::<String>()
                != name
        {
            continue;
        }
        let origin = point.at("origin").to::<Vector3>();
        let d = Vector2::new(origin.x - at.x, origin.z - at.z).length();
        if d < distance {
            distance = d;
            best = Some(point.at("enabled").booleanize());
        }
    }
    best.unwrap_or_else(|| !entry.get("disabled").is_some_and(|v| v.booleanize()))
}

fn ring(at: Vector3, lap: i64) -> Vector3 {
    if lap <= 0 {
        return at;
    }
    let angle = lap as f64 * 2.39996;
    at + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32) * (1.1 * (lap as f32 / 6.).ceil())
}

fn edited(map: &mut Obj, seat: i64) -> Option<(Vector3, f64)> {
    let mut model = obj(map, "spawn_model")?;
    let id = if MAP.own(map) & 32 != 0 {
        map.call("id", &[]).stringify()
    } else {
        dict(map, "doc")
            .get("id")
            .map_or_else(GString::new, |v| v.stringify())
    };
    let seat = model
        .call("seat", vslice!["1", seat, id])
        .try_to::<AnyArray>()
        .ok()?;
    Some((seat.get(0)?.to(), float(&seat.get(1)?)))
}

pub(crate) fn start(map: &mut Obj, side: &GString, seat: i64) -> (Vector3, f64) {
    if !MAP.extends(map) || MAP.own(map) & 1 != 0 {
        let spot = map.call("spawn", vslice![*side, seat]).to::<AnyArray>();
        return (spot.at(0).to(), float(&spot.at(1)));
    }
    if let Some((at, yaw)) = edited(map, seat) {
        return (clear(map, at), yaw);
    }
    let doc = dict(map, "doc");
    let entries = doc
        .get("spawns")
        .and_then(|v| v.try_to::<AnyDictionary>().ok())
        .and_then(|spawns| spawns.get(side))
        .map_or_else(Vec::new, |v| rows(&v));
    let all: Vec<AnyDictionary> = entries
        .into_iter()
        .filter_map(|v| v.try_to().ok())
        .collect();
    if all.is_empty() {
        return (Vector3::UP, 0.);
    }
    let points =
        obj(map, "mechanics").map_or_else(crate::any_dict::no_array, |mut m| points(&mut m));
    let live: Vec<_> = all.iter().filter(|entry| enabled(entry, &points)).collect();
    let size = (if live.is_empty() {
        all.len()
    } else {
        live.len()
    }) as i64;
    let index = seat.rem_euclid(size) as usize;
    let base = if live.is_empty() {
        &all[index]
    } else {
        live[index]
    };
    let at = ring(position(base), seat / size);
    (clear(map, at), base.get("yaw").map_or(0., |v| float(&v)))
}

pub(crate) fn named(map: &mut Obj, name: &GString) -> Option<Gd<Node3D>> {
    if !MAP.extends(map) || MAP.own(map) & 16 != 0 {
        return map.call("moving_node_named", vslice![*name]).try_to().ok();
    }
    if let Some(mut mechanics) = obj(map, "mechanics") {
        if !MECH.extends(&mechanics) || MECH.own(&mechanics) & 2 != 0 {
            if let Ok(node) = mechanics.call("node_named", vslice![*name]).try_to() {
                return Some(node);
            }
        } else {
            let lower = name.to_string().to_lowercase();
            for entry in list(&mechanics, "_movers")
                .iter_shared()
                .filter_map(|v| v.try_to::<AnyDictionary>().ok())
            {
                if entry.at("name").to_string().to_lowercase() == lower
                    && let Ok(node) = entry.at("node").try_to::<Gd<Node3D>>()
                    && node.is_instance_valid()
                {
                    return Some(node);
                }
            }
        }
    }
    let drawn = obj(map, "_drawn")?
        .try_cast::<godot::classes::Node>()
        .ok()?;
    let path = GString::from(
        &name
            .to_string()
            .chars()
            .map(|c| if r#".:@/"%"#.contains(c) { '_' } else { c })
            .collect::<String>(),
    );
    drawn
        .find_child_ex(&path)
        .owned(false)
        .done()?
        .try_cast()
        .ok()
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn map_start(mut map: Obj, side: GString, seat: i64) -> VarArray {
        let _entered = crate::stock::entered(&map, "spawn");
        let (at, yaw) = start(&mut map, &side, seat);
        varray![at, yaw]
    }
    #[func]
    fn spawn_enabled(map: Obj, entry: AnyDictionary, known: Variant) -> bool {
        let Some(mut mechanics) = obj(&map, "mechanics") else {
            return enabled(&entry, &crate::any_dict::no_array());
        };
        let points = known
            .try_to::<AnyArray>()
            .unwrap_or_else(|_| points(&mut mechanics));
        enabled(&entry, &points)
    }
    #[func]
    fn map_clear(mut map: Obj, at: Vector3) -> Vector3 {
        let _entered = crate::stock::entered(&map, "clear_spot");
        clear(&mut map, at)
    }
    #[func]
    fn spot_fits(mut space: Gd<PhysicsDirectSpaceState3D>, mask: i64, feet: Vector3) -> bool {
        let (mut query, mut ray) = queries(mask as u32);
        fits(&mut space, &mut query, &mut ray, feet)
    }
    #[func]
    fn spawn_entities(mut mechanics: Obj) -> AnyArray {
        let _entered = crate::stock::entered(&mechanics, "spawn_entities");
        points(&mut mechanics)
    }
    #[func]
    fn named_node(mut map: Obj, name: GString) -> Option<Gd<Node3D>> {
        let _entered = crate::stock::entered(&map, "moving_node_named");
        named(&mut map, &name)
    }
    #[cfg(all(
        feature = "figure",
        feature = "present",
        feature = "volumes",
        feature = "survivors"
    ))]
    #[func(gd_self)]
    fn seat_on_start(this: Gd<Self>, game: Obj, mut player: Obj, seat: i64) {
        let Some(mut map) = obj(&game, "map") else {
            return;
        };
        let (at, yaw) = start(&mut map, &GString::from("survivors"), seat);
        crate::zz::volume_contacts::warp_player(&mut player, at, yaw);
        if space_open(&map) {
            return;
        }
        let Some(mut gate) = obj(&game, "tick_gate") else {
            return;
        };
        let placed = int(&player, "warps");
        let check = this
            .callable("check_start")
            .bindv(&varray![&game, &player, at, yaw, placed]);
        if !GATE.extends(&gate) || GATE.own(&gate) != 0 {
            gate.call("run", vslice![check]);
        } else if flag(&gate, "armed")
            && !gate.get("in_step").to::<Callable>().call(&[]).booleanize()
        {
            gate.get("_calls").to::<Array<Callable>>().push(&check);
        } else {
            check.call(&[]);
        }
    }
    #[cfg(all(
        feature = "figure",
        feature = "present",
        feature = "volumes",
        feature = "survivors"
    ))]
    #[func]
    fn check_start(&self, game: Obj, mut player: Obj, at: Vector3, yaw: f64, warps: i64) {
        if !player.is_instance_valid()
            || int(&player, "warps") != warps
            || dict(&game, "players").get(&player.get("player_id")) != Some(player.to_variant())
        {
            return;
        }
        let Some(mut map) = obj(&game, "map") else {
            return;
        };
        let safe = clear(&mut map, at);
        if safe != at {
            crate::zz::volume_contacts::warp_player(&mut player, safe, yaw)
        }
    }
}
