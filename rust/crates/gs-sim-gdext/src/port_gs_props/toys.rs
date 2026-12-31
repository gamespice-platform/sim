//! `GSPropBodyBox`: the rules that ask every toy, or the one a ray, a person or a shot met.

use godot::builtin::AnyArray;
use godot::classes::{Node3D, PhysicsRayQueryParameters3D};
use godot::obj::InstanceId;
use godot::prelude::*;

use super::bodies::{self, Obj, body, def, flag, kind, number};
use crate::game_frame::obj;
use crate::stock::Stock;

const LAUNCH_FOR: u32 = 1;
const CARRY_FOR: u32 = 1 << 1;
const TOY_OF: u32 = 1 << 2;
const HIT: u32 = 1 << 3;
const SHOT: u32 = 1 << 4;
const SHOT_ALONG: u32 = 1 << 5;
const BLAST: u32 = 1 << 6;

static BOX: Stock = Stock::new(
    "gs_prop_toy_box.gd",
    &[
        "launch_for",
        "carry_for",
        "toy_of",
        "hit",
        "shot",
        "shot_along",
        "blast",
    ],
);

/// Past this a bouncer, a pad or a roundabout has nobody on it, metres squared.
const NEAR: f32 = 9.0;

/// How hard a shot pushes a toy: `GSPropBodyBox.SHOT_*`.
const SHOT_SPEED_PER_DAMAGE: f64 = 0.2;
const SHOT_SPEED: (f64, f64) = (1.5, 9.0);
const SHOT_MASS: (f64, f64) = (0.25, 3.0);

fn own(toys: &Obj, bit: u32) -> bool {
    !BOX.extends(toys) || BOX.own(toys) & bit != 0
}

pub(crate) fn instance(id: i64) -> Option<Obj> {
    if id == 0 {
        return None;
    }
    Gd::try_from_instance_id(InstanceId::try_from_i64(id)?).ok()
}

fn list(toys: &Obj) -> AnyArray {
    toys.get("toys")
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

fn enabled(toys: &Obj) -> bool {
    obj(toys, "rules").is_some_and(|rules| flag(&rules, "enabled"))
}

fn live(toys: &Obj) -> bool {
    flag(toys, "authoritative") && enabled(toys)
}

fn index(toy: &Obj) -> i64 {
    toy.get("index").try_to().unwrap_or(-1)
}

fn at(toys: &Obj, index: i64) -> Option<Obj> {
    let list = list(toys);
    let index = usize::try_from(index).ok().filter(|i| *i < list.len())?;
    list.at(index).try_to().ok()
}

fn touch(toys: &Obj, toy: &mut Obj) {
    toy.set("touched_at", &toys.get("_now"));
}

fn near(toy: &Obj, feet: Vector3) -> bool {
    toy.clone()
        .try_cast::<Node3D>()
        .is_ok_and(|n| n.get_global_position().distance_squared_to(feet) <= NEAR)
}

fn stock_toy_of(collider: &Obj) -> Option<Obj> {
    if !collider.has_meta("gs_prop_toy") {
        return None;
    }
    let toy = collider.get_meta("gs_prop_toy").try_to::<Obj>().ok()?;
    bodies::is_toy(&toy).then_some(toy)
}

fn toy_of(toys: &mut Obj, collider: &Obj) -> Option<Obj> {
    if own(toys, TOY_OF) {
        return toys.call("toy_of", vslice![collider]).try_to().ok();
    }
    stock_toy_of(collider)
}

/// The box's bouncers and pads, listed again when the number of toys changed.
fn launchers(toys: &mut Obj) -> AnyArray {
    let all = list(toys);
    let count = i64::try_from(all.len()).unwrap_or(i64::MAX);
    let known = toys.get("_launchers");
    if toys.get("_launchers_of").try_to::<i64>().unwrap_or(-1) != count {
        known.call("clear", &[]);
        for value in all.iter_shared() {
            if value
                .try_to::<Obj>()
                .is_ok_and(|toy| matches!(kind(&toy).as_str(), "bouncer" | "pad"))
            {
                known.call("append", std::slice::from_ref(&value));
            }
        }
        toys.set("_launchers_of", &count.to_variant());
    }
    known
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

/// `launch_for`: the velocity a bouncer or a pad throws somebody at, and which toy.
fn stock_launch_for(toys: &mut Obj, feet: Vector3, velocity: Vector3) -> Option<(Vector3, i64)> {
    if !enabled(toys) {
        return None;
    }
    launchers(toys).iter_shared().find_map(|value| {
        let mut toy = value.try_to::<Obj>().ok()?;
        if !near(&toy, feet) {
            return None;
        }
        let out = bodies::launch(&mut toy, feet, velocity)?;
        Some((out, index(&toy)))
    })
}

fn carried(toy: &mut Obj, feet: Vector3, delta: f64) -> VarDictionary {
    let mut out = bodies::carry(toy, feet, delta);
    if !out.is_empty() {
        out.set("index", index(toy));
    }
    out
}

fn stock_carry_for(toys: &mut Obj, feet: Vector3, delta: f64, ground: i64) -> VarDictionary {
    let none = VarDictionary::new();
    if !enabled(toys) {
        return none;
    }
    let all = list(toys);
    if all.is_empty() {
        return none;
    }
    if ground != 0 {
        let toy = instance(ground).and_then(|on| toy_of(toys, &on));
        return match toy {
            Some(mut toy) if kind(&toy) == "spinner" => carried(&mut toy, feet, delta),
            _ => none,
        };
    }
    for value in all.iter_shared() {
        let Ok(mut toy) = value.try_to::<Obj>() else {
            continue;
        };
        if kind(&toy) == "spinner" && near(&toy, feet) {
            let out = carried(&mut toy, feet, delta);
            if !out.is_empty() {
                return out;
            }
        }
    }
    none
}

/// `carry_for`, a box's own first.
pub(crate) fn carry_for(toys: &mut Obj, feet: Vector3, delta: f64, ground: i64) -> VarDictionary {
    if own(toys, CARRY_FOR) {
        return toys
            .call("carry_for", vslice![feet, delta, ground])
            .try_to()
            .unwrap_or_default();
    }
    stock_carry_for(toys, feet, delta, ground)
}

/// What a ray from `origin` meets first on `mask`, bodies only: the collider and where.
fn ray(toys: &Obj, origin: Vector3, to: Vector3, mask: u32) -> Option<(Obj, Vector3)> {
    let node = toys.clone().try_cast::<Node3D>().ok()?;
    if !node.is_inside_tree() {
        return None;
    }
    let mut query = PhysicsRayQueryParameters3D::create_ex(origin, to)
        .collision_mask(mask)
        .done()?;
    query.set_collide_with_areas(false);
    let hit = node
        .get_world_3d()?
        .get_direct_space_state()?
        .intersect_ray(&query);
    let met = hit.get("collider")?.try_to::<Obj>().ok()?;
    Some((met, hit.get("position")?.try_to().ok()?))
}

/// A collision mask as a script keeps it.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn mask(toys: &Obj, name: &str) -> u32 {
    toys.get(name).try_to::<i64>().unwrap_or_default() as u32
}

fn stock_hit(toys: &mut Obj, on: &Obj, point: Vector3, direction: Vector3, impulse: f64) -> i64 {
    let Some(mut toy) = toy_of(toys, on) else {
        return -1;
    };
    if !live(toys) || !bodies::struck(&mut toy, point, direction, impulse) {
        return -1;
    }
    touch(toys, &mut toy);
    index(&toy)
}

fn stock_shot(toys: &mut Obj, on: &Obj, point: Vector3, direction: Vector3, damage: f64) -> i64 {
    if damage <= 0.0 {
        return -1;
    }
    let Some(toy) = toy_of(toys, on) else {
        return -1;
    };
    // A bell weighs nothing in the catalogue, and a push of nothing is refused.
    let mass = number(&def(&toy), "mass", 1.0).clamp(SHOT_MASS.0, SHOT_MASS.1);
    let speed = (damage * SHOT_SPEED_PER_DAMAGE).clamp(SHOT_SPEED.0, SHOT_SPEED.1);
    if own(toys, HIT) {
        return toys
            .call("hit", vslice![on, point, direction, speed * mass])
            .try_to()
            .unwrap_or(-1);
    }
    stock_hit(toys, on, point, direction, speed * mass)
}

#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn stock_shot_along(
    toys: &mut Obj,
    origin: Vector3,
    direction: Vector3,
    reach: f64,
    damage: f64,
    walls: u32,
) -> i64 {
    if reach <= 0.0 || !live(toys) || list(toys).is_empty() {
        return -1;
    }
    let to = origin + direction.normalized_or_zero() * reach as f32;
    let mask = walls | mask(toys, "loose_layer") | mask(toys, "solid_layer");
    let Some((on, point)) = ray(toys, origin, to, mask) else {
        return -1;
    };
    if own(toys, SHOT) {
        return toys
            .call("shot", vslice![on, point, direction, damage])
            .try_to()
            .unwrap_or(-1);
    }
    stock_shot(toys, &on, point, direction, damage)
}

/// `shot_along`, a box's own first: a shot from `origin` that pushes the first toy on it. The toy's index, or -1.
#[allow(dead_code)] // for the games' ports: see cross-repo.md
pub(crate) fn shot_along(
    toys: &mut Obj,
    origin: Vector3,
    direction: Vector3,
    reach: f64,
    damage: f64,
    walls: u32,
) -> i64 {
    if own(toys, SHOT_ALONG) {
        return toys
            .call(
                "shot_along",
                vslice![origin, direction, reach, damage, i64::from(walls)],
            )
            .try_to()
            .unwrap_or(-1);
    }
    stock_shot_along(toys, origin, direction, reach, damage, walls)
}

#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn stock_blast(toys: &mut Obj, at: Vector3, radius: f64, speed: f64) -> i64 {
    if radius <= 0.0 || !live(toys) {
        return 0;
    }
    let sight = toys
        .get("blast_sight")
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid);
    let mut moved = 0;
    for value in list(toys).iter_shared() {
        let Ok(mut toy) = value.try_to::<Obj>() else {
            continue;
        };
        let Some(body) = body(&toy) else {
            continue;
        };
        let centre = body.get_global_position();
        let from = centre - at;
        let far = f64::from(from.length());
        if far > radius {
            continue;
        }
        let away = if far > 0.01 {
            from / far as f32
        } else {
            Vector3::UP
        };
        // Up a little as well, or a blast on the ground slides a ball along it.
        let away = (away + Vector3::new(0.0, 0.35, 0.0)).normalized_or_zero();
        // The whole speed whatever the toy weighs: a blast throws a barrel as it throws a ball.
        let mass = number(&def(&toy), "mass", 1.0).max(SHOT_MASS.0);
        let push = speed * (1.0 - far / radius) * mass;
        if push <= 0.0
            || sight
                .as_ref()
                .is_some_and(|sees| !sees.call(vslice![at, centre]).booleanize())
        {
            continue;
        }
        if bodies::struck(&mut toy, centre, away, push) {
            touch(toys, &mut toy);
            moved += 1;
        }
    }
    moved
}

/// `blast`, a box's own first: how many toys a detonation moved.
#[allow(dead_code)] // for the games' ports: see cross-repo.md
pub(crate) fn blast(toys: &mut Obj, at: Vector3, radius: f64, speed: f64) -> i64 {
    if own(toys, BLAST) {
        return toys
            .call("blast", vslice![at, radius, speed])
            .try_to()
            .unwrap_or_default();
    }
    stock_blast(toys, at, radius, speed)
}

/// `launch_for`, a box's own first.
#[allow(dead_code)] // for the games' ports: see cross-repo.md
pub(crate) fn launch_for(
    toys: &mut Obj,
    feet: Vector3,
    velocity: Vector3,
) -> Option<(Vector3, i64)> {
    if own(toys, LAUNCH_FOR) {
        let out = toys
            .call("launch_for", vslice![feet, velocity])
            .try_to::<VarDictionary>()
            .ok()?;
        return Some((
            out.get("velocity")?.try_to().ok()?,
            out.get("index")?.try_to().ok()?,
        ));
    }
    stock_launch_for(toys, feet, velocity)
}

/// `GSSimPropToys`: the rules of one `GSPropBodyBox`. The script's methods of the same names are one call here each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropToys {}

#[godot_api]
impl GSSimPropToys {
    /// `{velocity, index}`, or empty.
    #[func]
    fn launch_for(&self, mut toys: Obj, feet: Vector3, velocity: Vector3) -> VarDictionary {
        crate::calls::hit("GSSimPropToys.launch_for");
        stock_launch_for(&mut toys, feet, velocity).map_or_else(
            VarDictionary::new,
            |(out, index)| vdict! { "velocity": out, "index": index },
        )
    }

    /// `{offset, yaw, index}`, or empty.
    #[func]
    fn carry_for(&self, mut toys: Obj, feet: Vector3, delta: f64, ground: i64) -> VarDictionary {
        crate::calls::hit("GSSimPropToys.carry_for");
        stock_carry_for(&mut toys, feet, delta, ground)
    }

    #[func]
    fn launched(&self, toys: Obj, index: i64) {
        crate::calls::hit("GSSimPropToys.launched");
        if flag(&toys, "authoritative")
            && let Some(mut toy) = at(&toys, index)
        {
            bodies::bump(&mut toy);
            touch(&toys, &mut toy);
        }
    }

    #[func]
    #[allow(clippy::cast_possible_truncation)] // a Vector3's width
    fn aimed(&self, mut toys: Obj, origin: Vector3, direction: Vector3, reach: f64) -> i64 {
        crate::calls::hit("GSSimPropToys.aimed");
        if !enabled(&toys) || list(&toys).is_empty() {
            return -1;
        }
        let to = origin + direction.normalized_or_zero() * reach as f32;
        let mask = mask(&toys, "aim_mask");
        ray(&toys, origin, to, mask)
            .and_then(|(on, _)| toy_of(&mut toys, &on))
            .and_then(|mut toy| bodies::usable(&mut toy).then(|| index(&toy)))
            .unwrap_or(-1)
    }

    #[func]
    fn toy_of(&self, collider: Variant) -> Option<Obj> {
        crate::calls::hit("GSSimPropToys.toy_of");
        stock_toy_of(&collider.try_to::<Obj>().ok()?)
    }

    #[func]
    fn use_toy(&self, mut toys: Obj, index: i64, origin: Vector3, direction: Vector3) -> bool {
        crate::calls::hit("GSSimPropToys.use_toy");
        if !live(&toys) {
            return false;
        }
        let Some(mut toy) = at(&toys, index) else {
            return false;
        };
        if !bodies::used(&mut toy, origin, direction) {
            return false;
        }
        touch(&toys, &mut toy);
        toys.emit_signal("used", vslice![index]);
        true
    }

    #[func]
    fn hit(
        &self,
        mut toys: Obj,
        collider: Variant,
        point: Vector3,
        direction: Vector3,
        impulse: f64,
    ) -> i64 {
        crate::calls::hit("GSSimPropToys.hit");
        collider.try_to::<Obj>().map_or(-1, |on| {
            stock_hit(&mut toys, &on, point, direction, impulse)
        })
    }

    #[func]
    fn shot(
        &self,
        mut toys: Obj,
        collider: Variant,
        point: Vector3,
        direction: Vector3,
        damage: f64,
    ) -> i64 {
        crate::calls::hit("GSSimPropToys.shot");
        collider.try_to::<Obj>().map_or(-1, |on| {
            stock_shot(&mut toys, &on, point, direction, damage)
        })
    }

    #[func]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a collision mask
    fn shot_along(
        &self,
        mut toys: Obj,
        origin: Vector3,
        direction: Vector3,
        reach: f64,
        damage: f64,
        walls: i64,
    ) -> i64 {
        crate::calls::hit("GSSimPropToys.shot_along");
        stock_shot_along(&mut toys, origin, direction, reach, damage, walls as u32)
    }

    #[func]
    fn blast(&self, mut toys: Obj, at: Vector3, radius: f64, speed: f64) -> i64 {
        crate::calls::hit("GSSimPropToys.blast");
        stock_blast(&mut toys, at, radius, speed)
    }

    /// Whether toy `index` is on after a switch flipped it, or null when there is no such toy.
    #[func]
    fn flip(&self, toys: Obj, index: i64) -> Variant {
        crate::calls::hit("GSSimPropToys.flip");
        at(&toys, index).map_or_else(Variant::nil, |mut toy| {
            bodies::flipped(&mut toy).to_variant()
        })
    }

    #[func]
    fn reset(&self, toys: Obj) {
        crate::calls::hit("GSSimPropToys.reset");
        for value in list(&toys).iter_shared() {
            if let Ok(mut toy) = value.try_to::<Obj>() {
                bodies::reset(&mut toy);
            }
        }
    }
}
