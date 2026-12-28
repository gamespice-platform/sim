//! What a shot touches on a Zombie Zone game, asked once a shot from [`crate::zz_ballistics`]: the loot crates, the
//! map's toys and supports on each bullet's ray, and the marks it leaves on the world. A hit is handed to the game's
//! own objects (gs-props' box, gs-map's supports); only the rays and the sums are here.

use godot::classes::{
    CollisionObject3D, Node, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
};
use godot::prelude::*;
use std::cell::Cell;

/// Marks one shot may send.
const MAX_MARKS: usize = 12;
/// A stop this close to the shot's full reach hit nothing (open air).
const MISS_SLACK: f64 = 0.05;

/// The parts of a `GSShot` these read.
pub struct Fired {
    pub origin: Vector3,
    pub directions: Vec<Vector3>,
    pub max_range: f64,
    pub damage: f64,
    pub weapon_id: Variant,
}

fn read<T: FromGodot + Default>(of: &Gd<Object>, name: &str) -> T {
    of.get(name).try_to().unwrap_or_default()
}

fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to().ok()
}

pub fn fired(shot: &Gd<Object>) -> Fired {
    let pellets: Array<Vector3> = read(shot, "pellets");
    let directions = if pellets.is_empty() {
        vec![read(shot, "direction")]
    } else {
        pellets.iter_shared().collect()
    };
    Fired {
        origin: read(shot, "origin"),
        directions,
        max_range: read(shot, "max_range"),
        damage: read(shot, "damage"),
        weapon_id: shot.get("weapon_id"),
    }
}

/// gs-props' shot constants (speed per damage, its floor and cap, the mass cap), read off the box's script once.
#[derive(Default)]
pub struct ShotTuning(Cell<Option<[f64; 4]>>);

impl ShotTuning {
    fn get(&self, toys: &Gd<Object>) -> Option<[f64; 4]> {
        if self.0.get().is_none() {
            let map: VarDictionary = toys
                .get_script()?
                .call("get_script_constant_map", &[])
                .try_to()
                .ok()?;
            let of = |name: &str| map.get(name).and_then(|v| v.try_to::<f64>().ok());
            self.0.set(Some([
                of("SHOT_SPEED_PER_DAMAGE")?,
                of("SHOT_SPEED_MIN")?,
                of("SHOT_SPEED_MAX")?,
                of("SHOT_MASS_CAP")?,
            ]));
        }
        self.0.get()
    }
}

fn space_of(node: &Gd<Node3D>) -> Option<Gd<PhysicsDirectSpaceState3D>> {
    node.get_world_3d()?.get_direct_space_state()
}

fn cast(
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    from: Vector3,
    to: Vector3,
    mask: u32,
    exclude: Option<Rid>,
) -> VarDictionary {
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_from(from);
    query.set_to(to);
    query.set_collision_mask(mask);
    if let Some(rid) = exclude {
        let mut skip = Array::<Rid>::new();
        skip.push(rid);
        query.set_exclude(&skip);
    }
    space.intersect_ray(&query)
}

fn found_at(found: &VarDictionary, name: &str) -> Vector3 {
    found
        .get(name)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn mask_of(toys: &Gd<Object>, walls: i64) -> u32 {
    (walls | read::<i64>(toys, "loose_layer") | read::<i64>(toys, "solid_layer")) as u32
}

/// The meta a physics prop's body carries (gs-props' `GSPropPhysField`).
pub const PHYS_PROP: &str = "phys_prop";

fn on_prop(found: &VarDictionary) -> bool {
    found
        .get("collider")
        .and_then(|c| c.try_to::<Gd<Object>>().ok())
        .is_some_and(|c| c.has_meta(PHYS_PROP))
}

fn toy_of(found: &VarDictionary) -> Option<Gd<Object>> {
    let collider = found.get("collider")?.try_to::<Gd<Object>>().ok()?;
    if !collider.has_meta("gs_prop_toy") {
        return None;
    }
    collider.get_meta("gs_prop_toy").try_to().ok()
}

fn live(toys: &Gd<Object>) -> Option<Gd<Node3D>> {
    let node = toys.clone().try_cast::<Node3D>().ok()?;
    let enabled = object(toys, "rules").is_some_and(|r| r.get("enabled").booleanize());
    (node.is_inside_tree() && enabled).then_some(node)
}

fn speed(tuning: [f64; 4], damage: f64) -> f64 {
    (damage * tuning[0]).clamp(tuning[1], tuning[2])
}

/// The first loot crate on the ray (`ZzCrates`), pushed along whatever it rests or leans on. Its loot toy's id, or -1.
pub fn crate_shoot(
    tuning: &ShotTuning,
    game: &mut Gd<Node>,
    crates: &mut Gd<Object>,
    origin: Vector3,
    direction: Vector3,
    reach: f64,
    damage: f64,
) -> i64 {
    let held: VarDictionary = read(crates, "_toys");
    if held.is_empty() || damage <= 0.0 {
        return -1;
    }
    let Some(mut toys) = object(crates, "_box") else {
        return -1;
    };
    let Some(node) = live(&toys) else {
        return -1;
    };
    let Some(mut space) = space_of(&node) else {
        return -1;
    };
    let walls: i64 = game.call("world_mask", &[]).try_to().unwrap_or_default();
    let along = direction.normalized_or_zero();
    let found = cast(
        &mut space,
        origin,
        origin + along * reach as f32,
        mask_of(&toys, walls),
        None,
    );
    let Some(toy) = toy_of(&found) else {
        return -1;
    };
    let Some(body) = object(&toy, "body").and_then(|b| b.try_cast::<CollisionObject3D>().ok())
    else {
        return -1;
    };
    // A map toy on the ray is `push_toy`'s, which scales it by `props/forces.json`.
    let id: i64 = crates
        .call("id_of", &[toy.to_variant()])
        .try_to()
        .unwrap_or(-1);
    if id < 0 {
        return -1;
    }
    // Fired down into the floor, the push would only press it there: keep what runs along the surface.
    let mut along = along;
    let def: VarDictionary = read(&toy, "def");
    let size: Vector3 = def
        .get("size")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default();
    let from = body.get_global_position();
    let down = from + Vector3::DOWN * (f64::from(size.y) * 0.5 + 0.25) as f32;
    let ground = cast(&mut space, from, down, walls as u32, Some(body.get_rid()));
    if !ground.is_empty() {
        let normal = found_at(&ground, "normal");
        if along.dot(normal) < 0.0 {
            along -= normal * along.dot(normal);
        }
        if along.length_squared() < 0.01 {
            along = normal;
        }
    }
    let Some(tuned) = tuning.get(&toys) else {
        return -1;
    };
    let config = object(&game.clone().upcast(), "config");
    let limit = |name: &str| config.as_ref().map_or_else(Variant::nil, |c| c.get(name));
    let factor: f64 = crates
        .call(
            "_factor",
            &[
                id.to_variant(),
                "shot_push".to_variant(),
                limit("crate_shot_push_min"),
                limit("crate_shot_push_max"),
            ],
        )
        .try_to()
        .unwrap_or_default();
    let mass =
        f64::from(body.get("mass").try_to::<f32>().unwrap_or_default()).clamp(0.25, tuned[3]);
    let impulse = speed(tuned, damage) * factor * mass;
    toys.call(
        "hit",
        &[
            body.to_variant(),
            found_at(&found, "position").to_variant(),
            along.to_variant(),
            impulse.to_variant(),
        ],
    )
    .try_to()
    .unwrap_or(-1)
}

/// The first map toy on the ray (a loot crate is `crate_shoot`'s), nearer than a wall, pushed from the shot's damage
/// times the weapon's `props/forces.json` multiplier for that kind of toy. The toy's index, or -1.
pub fn push_toy(
    tuning: &ShotTuning,
    game: &mut Gd<Node>,
    toys: &mut Gd<Object>,
    shot: &Fired,
    direction: Vector3,
) -> i64 {
    if !toys.get("authoritative").booleanize() {
        return -1;
    }
    let Some(node) = live(toys) else {
        return -1;
    };
    let Some(mut space) = space_of(&node) else {
        return -1;
    };
    let walls: i64 = game.call("world_mask", &[]).try_to().unwrap_or_default();
    let reach = shot.max_range.max(1.0);
    let found = cast(
        &mut space,
        shot.origin,
        shot.origin + direction.normalized_or_zero() * reach as f32,
        mask_of(toys, walls),
        None,
    );
    let Some(toy) = toy_of(&found) else {
        return -1;
    };
    let index: i64 = read(&toy, "index");
    let kept = toys
        .call("toy", &[index.to_variant()])
        .try_to::<Gd<Object>>()
        .is_ok_and(|t| t == toy);
    if !kept || shot.damage <= 0.0 {
        return -1;
    }
    let Some(tuned) = tuning.get(toys) else {
        return -1;
    };
    let scale: f64 = game
        .call("_prop_force", &[])
        .try_to::<Gd<Object>>()
        .ok()
        .and_then(|mut f| {
            f.call("multiplier", &[shot.weapon_id.clone(), toy.get("kind")])
                .try_to()
                .ok()
        })
        .unwrap_or(1.0);
    let def: VarDictionary = read(&toy, "def");
    let mass = def
        .get("mass")
        .and_then(|v| v.try_to::<f64>().ok())
        .unwrap_or(1.0)
        .clamp(0.25, tuned[3]);
    let impulse = speed(tuned, shot.damage) * mass * scale;
    toys.call(
        "hit",
        &[
            found.get("collider").unwrap_or_default(),
            found_at(&found, "position").to_variant(),
            direction.to_variant(),
            impulse.to_variant(),
        ],
    )
    .try_to()
    .unwrap_or(-1)
}

/// A survivor's shot against the crates, the map's toys and its supports, a bullet at a time. The shot goes on to the
/// combat, whose trace never sees a toy, so a barrel is never cover between a survivor and a zombie. Server side.
pub fn shoot_toys(tuning: &ShotTuning, game: &mut Gd<Node>, shot: &Fired) {
    if !game.get("authoritative").booleanize() {
        return;
    }
    let Some(map) = object(&game.clone().upcast(), "map") else {
        return;
    };
    let mut crates = object(&game.clone().upcast(), "crates");
    let reach = shot.max_range.max(1.0);
    for &direction in &shot.directions {
        if let Some(crates) = crates.as_mut() {
            crate_shoot(
                tuning,
                game,
                crates,
                shot.origin,
                direction,
                reach,
                shot.damage,
            );
        }
        if let Some(mut toys) = object(&map, "toys")
            && toys.call("count", &[]).try_to::<i64>().unwrap_or_default() > 0
        {
            push_toy(tuning, game, &mut toys, shot, direction);
        }
        shoot_supports(game, &map, shot, direction, reach);
    }
}

fn shoot_supports(
    game: &mut Gd<Node>,
    map: &Gd<Object>,
    shot: &Fired,
    direction: Vector3,
    reach: f64,
) {
    let supports = map.get("supports");
    if supports.is_nil() || supports.call("is_empty", &[]).booleanize() {
        return;
    }
    let Some(mut script) = supports
        .call("front", &[])
        .try_to::<Gd<Object>>()
        .ok()
        .and_then(|s| s.get_script())
    else {
        return;
    };
    let mut wall = f64::INFINITY;
    if let Some(mut space) = game
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|n| space_of(&n))
    {
        let walls: i64 = game.call("world_mask", &[]).try_to().unwrap_or_default();
        let to = shot.origin + direction.normalized_or_zero() * reach as f32;
        let found = cast(&mut space, shot.origin, to, walls as u32, None);
        if !found.is_empty() {
            wall = f64::from(shot.origin.distance_to(found_at(&found, "position")));
        }
    }
    script.call(
        "shoot",
        &[
            supports,
            shot.origin.to_variant(),
            direction.to_variant(),
            reach.to_variant(),
            shot.damage.to_variant(),
            wall.to_variant(),
        ],
    );
}

fn mark(point: Vector3, normal: Vector3) -> Variant {
    let mut pair = VarArray::new();
    pair.push(&point.to_variant());
    pair.push(&normal.normalized_or_zero().to_variant());
    pair.to_variant()
}

/// One hole in the list `shot_marked` carries, or nothing for a face too short to be one.
pub fn one_mark(point: Vector3, normal: Vector3) -> Option<VarArray> {
    if normal.length_squared() < 0.25 {
        return None;
    }
    let mut marks = VarArray::new();
    marks.push(&mark(point, normal));
    Some(marks)
}

/// `[[point, normal], ...]` for a resolved shot: both faces of each wall it went through, each bounce, and where each
/// pellet stopped, re-cast on `mask` for the face (none when it stopped on a body).
pub fn collect(
    shot: &Gd<Object>,
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    mask: u32,
) -> VarArray {
    let mut marks = VarArray::new();
    let penetrations: Array<VarDictionary> = read(shot, "penetrations");
    for p in penetrations.iter_shared() {
        for (side, facing) in [("entry", "entry_normal"), ("exit", "exit_normal")] {
            let normal = found_at(&p, facing);
            if marks.len() < MAX_MARKS && p.contains_key(side) && normal.length_squared() >= 0.25 {
                marks.push(&mark(found_at(&p, side), normal));
            }
        }
    }
    let ricochets: Array<VarDictionary> = read(shot, "ricochets");
    for r in ricochets.iter_shared() {
        let normal = found_at(&r, "normal");
        if marks.len() < MAX_MARKS && r.contains_key("point") && normal.length_squared() >= 0.25 {
            marks.push(&mark(found_at(&r, "point"), normal));
        }
    }
    let Some(mut space) = space else {
        return marks;
    };
    let origin: Vector3 = read(shot, "origin");
    let range: f64 = read(shot, "max_range");
    let impacts: Array<Vector3> = read(shot, "impacts");
    for end in impacts.iter_shared() {
        if marks.len() >= MAX_MARKS {
            break;
        }
        let along = end - origin;
        let length = f64::from(along.length());
        if length < 0.01 || length >= range - MISS_SLACK {
            continue;
        }
        let step = along / length as f32 * 0.15;
        let found = cast(&mut space, end - step, end + step, mask, None);
        if !found.is_empty() && !on_prop(&found) {
            marks.push(&mark(
                found_at(&found, "position"),
                found_at(&found, "normal"),
            ));
        }
    }
    marks
}

fn heard(game: &Gd<Node>) -> bool {
    !game.get_signal_connection_list("shot_marked").is_empty()
}

/// Tells the world where a shot left marks (`shot_marked`); nothing on a client or when no one listens.
pub fn mark_shot(game: &mut Gd<Node>, shot: &Gd<Object>) {
    if !game.get("authoritative").booleanize() || !heard(game) {
        return;
    }
    let space = game
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|n| space_of(&n));
    let mask: i64 = game.call("world_mask", &[]).try_to().unwrap_or_default();
    let marks = collect(shot, space, mask as u32);
    if !marks.is_empty() {
        game.emit_signal("shot_marked", &[marks.to_variant()]);
    }
}

/// A flown bullet stopped on a face: its one mark.
pub fn mark_face(game: &mut Gd<Node>, point: Vector3, normal: Vector3) {
    if let Some(marks) = one_mark(point, normal)
        && heard(game)
    {
        game.emit_signal("shot_marked", &[marks.to_variant()]);
    }
}
