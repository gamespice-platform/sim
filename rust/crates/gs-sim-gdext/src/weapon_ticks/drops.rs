//! The moving bodies in GSWeaponDrops. The native clock supplies the actions in drop order;
//! these handlers write the bodies and public rows before notifying the host.
use super::GSSimWeaponTicks;
use crate::drop_clock::GSSimDropClock;
use crate::drop_rays::GSSimDropRays;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{KinematicCollision3D, RandomNumberGenerator, RigidBody3D};
use godot::prelude::*;

type Obj = Gd<Object>;
type Body = Gd<RigidBody3D>;
const SUPPORT_GAP: f64 = 0.04;
const RESCUE_DEPTH: f32 = 40.0;
const GROUND_TICKS: i64 = 2;
const MAX_PARKED: usize = 8;
static DROPS: Stock = Stock::new(
    "gs_weapon_drops.gd",
    &[
        "count",
        "hit",
        "blast",
        "_act_on",
        "check_support",
        "scan",
        "_remove",
        "_park",
        "_rest",
        "_wake",
        "_announce_push",
        "_enforce_cap",
        "_enforce_active",
        "_victim",
    ],
);
const COUNT: u32 = 1;
const HIT: u32 = 2;
const BLAST: u32 = 4;
const ACT: u32 = 8;
const CHECK: u32 = 16;
const SCAN: u32 = 32;
const REMOVE: u32 = 64;
const PARK: u32 = 128;
const REST: u32 = 256;
const WAKE: u32 = 512;
const ANNOUNCE: u32 = 1024;
const CAP: u32 = 2048;
const ACTIVE: u32 = 4096;
const VICTIM: u32 = 8192;

fn owns(drops: &Obj, hook: u32) -> bool {
    !DROPS.extends(drops) || DROPS.own(drops) & hook != 0
}

pub(crate) fn rows(drops: &Obj) -> Option<Gd<GSSimDropClock>> {
    drops.get("_rows").try_to().ok()
}

pub(crate) fn entries(drops: &Obj) -> VarDictionary {
    drops.get("_entries").to()
}

pub(super) fn entry(drops: &Obj, id: i64) -> Option<(VarDictionary, Body)> {
    let data = entries(drops).get(id)?.try_to::<VarDictionary>().ok()?;
    let body = data.get("body")?.try_to::<Body>().ok()?;
    Some((data, body))
}

fn inside(drops: &Obj) -> bool {
    drops
        .clone()
        .try_cast::<Node>()
        .is_ok_and(|node| node.is_inside_tree())
}

pub(super) fn bump(drops: &mut Obj, key: &str) {
    let rev = drops.get(key).to::<i64>() + 1;
    drops.set(key, &rev.to_variant());
}

pub(crate) fn count(drops: &mut Obj) -> i64 {
    if owns(drops, COUNT) {
        return drops.call("count", &[]).to();
    }
    entries(drops).len() as i64
}

fn announce(drops: &mut Obj, id: i64, body: &Body) {
    if owns(drops, ANNOUNCE) {
        drops.call("_announce_push", &[id.to_variant()]);
    } else {
        drops.emit_signal(
            "pushed",
            vslice![
                id,
                body.get_global_transform(),
                body.get_linear_velocity(),
                body.get_angular_velocity()
            ],
        );
    }
}

fn still(body: &mut Body) {
    body.set_linear_velocity(Vector3::ZERO);
    body.set_angular_velocity(Vector3::ZERO);
}

fn park(drops: &mut Obj, body: Body, weapon: StringName, size: Vector3) {
    if owns(drops, PARK) {
        drops.call("_park", vslice![body, weapon, size]);
        return;
    }
    park_stock(drops, body, weapon, size);
}

pub(crate) fn park_stock(drops: &mut Obj, mut body: Body, weapon: StringName, size: Vector3) {
    let mut parked = drops.get("_parked").to::<VarDictionary>();
    let mut list = parked
        .get(&weapon)
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    if list.len() >= MAX_PARKED {
        if body.is_inside_tree() {
            body.queue_free();
        } else {
            body.free();
        }
        return;
    }
    body.set_freeze_enabled(true);
    still(&mut body);
    if let Some(mut parent) = body.get_parent() {
        parent.remove_child(&body);
    }
    list.push(&varray![&body, size].to_variant());
    parked.set(&weapon, &list);
}

pub(super) fn remove(drops: &mut Obj, id: i64, taker: i64, tell: bool) {
    if owns(drops, REMOVE) {
        drops.call("_remove", vslice![id, taker, tell]);
        return;
    }
    remove_stock(drops, id, taker, tell);
}

fn remove_stock(drops: &mut Obj, id: i64, taker: i64, tell: bool) {
    let Some(data) = entries(drops)
        .remove(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    if let Ok(mut rays) = drops.get("_rays").try_to::<Gd<GSSimDropRays>>() {
        rays.bind_mut().remove(id);
    }
    if let Some(mut clock) = rows(drops) {
        clock.bind_mut().remove(id);
    }
    drops.get("_pinned").to::<AnyDictionary>().remove(id);
    bump(drops, "_revision");
    bump(drops, "_contents_revision");
    if let Some(body) = data.get("body").and_then(|v| v.try_to::<Body>().ok()) {
        let weapon = body
            .get_meta_ex("weapon")
            .default(&StringName::default().to_variant())
            .done()
            .to::<StringName>();
        park(drops, body, weapon, data.at("size").to());
    }
    if tell {
        drops.emit_signal("removed", vslice![id, taker]);
    }
}

fn rest(drops: &mut Obj, id: i64, data: &mut VarDictionary, body: &mut Body) {
    if owns(drops, REST) {
        drops.call("_rest", vslice![id, *data, *body]);
        return;
    }
    let hit = KinematicCollision3D::new_gd();
    for _ in 0..4 {
        let at = body.get_global_transform();
        if !body
            .test_move_ex(at, Vector3::ZERO)
            .collision(&hit)
            .safe_margin(0.001)
            .recovery_as_collision(true)
            .max_collisions(4)
            .done()
        {
            break;
        }
        let travel = hit.get_travel();
        if travel.length() < 0.0005 {
            break;
        }
        body.set_global_position(at.origin + travel);
    }
    still(body);
    data.set("rest", true);
    if let Some(mut clock) = rows(drops) {
        clock.bind_mut().rested(id);
    }
    body.set_freeze_enabled(true);
    bump(drops, "_revision");
    drops.emit_signal("settled", vslice![id, body.get_global_transform()]);
}

fn queue(drops: &Obj, id: i64, data: &mut VarDictionary, ticks: i64) {
    data.set("ground_in", ticks);
    if let Some(mut clock) = rows(drops) {
        clock.bind_mut().ground_in(id, ticks);
    }
}

fn rest_grounded(drops: &mut Obj, id: i64, data: &mut VarDictionary, body: &mut Body) {
    rest(drops, id, data, body);
    queue(drops, id, data, GROUND_TICKS);
}

pub(super) fn active(drops: &mut Obj, keep: i64) {
    if owns(drops, ACTIVE) {
        drops.call("_enforce_active", &[keep.to_variant()]);
        return;
    }
    active_stock(drops, keep);
}

fn active_stock(drops: &mut Obj, keep: i64) {
    let Some(clock) = rows(drops) else {
        return;
    };
    let cap = drops.get("rules").to::<Obj>().get("max_active").to::<i64>();
    while cap > 0 && clock.bind().active() > cap {
        let oldest = entries(drops)
            .iter_shared()
            .filter_map(|(id, data)| {
                let id = id.to::<i64>();
                let data = data.to::<VarDictionary>();
                (id != keep && !data.at("rest").booleanize())
                    .then(|| (id, data.at("order").to::<i64>()))
            })
            .min_by_key(|(_, order)| *order);
        let Some((id, _)) = oldest else {
            break;
        };
        let Some((mut data, mut body)) = entry(drops, id) else {
            break;
        };
        rest_grounded(drops, id, &mut data, &mut body);
    }
}

fn wake(drops: &mut Obj, id: i64, data: &mut VarDictionary, body: &mut Body) {
    if owns(drops, WAKE) {
        drops.call("_wake", &[id.to_variant()]);
        return;
    }
    let clock = drops.get("_clock").to::<f64>();
    data.set("touched", clock);
    bump(drops, "_revision");
    if data.at("rest").booleanize() {
        data.set("rest", false);
        body.set_freeze_enabled(false);
    }
    data.remove("ground_in");
    data.remove("floorless");
    data.set("still", 0.0);
    data.set("moving", 0.0);
    let at = body.get_global_position();
    data.set("origin", at);
    data.set("last", at);
    if let Some(mut rows) = rows(drops) {
        rows.bind_mut().woken(id, clock, at);
    }
    active(drops, id);
}

fn place(drops: &mut Obj, id: i64, data: &mut VarDictionary, body: &mut Body, at: Transform3D) {
    body.set_global_transform(at);
    still(body);
    bump(drops, "_revision");
    data.set("last", at.origin);
    data.set("still", 0.0);
    data.set("moving", 0.0);
    if let Some(mut rows) = rows(drops) {
        rows.bind_mut().placed(id, at.origin);
    }
    if drops.get("is_authority").booleanize() {
        announce(drops, id, body);
    }
}

fn increment(data: &mut VarDictionary, name: &str) -> i64 {
    let value = data.get(name).map_or(0, |v| v.to::<i64>()) + 1;
    data.set(name, value);
    value
}

fn rescue(drops: &mut Obj, id: i64, data: &mut VarDictionary, body: &mut Body) {
    let Some(mut clock) = rows(drops) else {
        return;
    };
    let origin = data.at("origin").to::<Vector3>();
    let at = body.get_global_transform();
    let lost = at.origin.y < origin.y - RESCUE_DEPTH;
    let last = clock.bind_mut().last_of(id);
    data.set("last", last);
    let (from, to) = if lost {
        (origin, origin + Vector3::DOWN * RESCUE_DEPTH)
    } else {
        (last, at.origin)
    };
    let mask = drops.get("collision_mask").to::<i64>();
    let hit = clock.bind_mut().floor_at(body, from, to, mask);
    if !lost && hit.is_none() {
        data.set("last", at.origin);
        return;
    }
    let times = increment(data, if lost { "lost" } else { "rescued" });
    let freeze = drops.get("is_authority").booleanize() && times >= if lost { 2 } else { 4 };
    let Some((floor, normal)) = hit else {
        if freeze {
            remove(drops, id, 0, true);
        } else {
            place(drops, id, data, body, Transform3D::new(at.basis, origin));
        }
        return;
    };
    let half = body.get_meta("half_extents").to::<Vector3>();
    let centre = body.get_meta("shape_centre").to::<Vector3>();
    let height = crate::drop_clock::support(at.basis, half, normal) as f32;
    let gap = if freeze { 0.005 } else { 0.15 };
    let position = floor + normal * (height + gap) - at.basis * centre;
    place(drops, id, data, body, Transform3D::new(at.basis, position));
    if freeze {
        rest(drops, id, data, body);
    }
}

fn long_axis(data: &VarDictionary, basis: Basis) -> Vector3 {
    let size = data.at("size").to::<Vector3>();
    let axis = if size.x >= size.y && size.x >= size.z {
        basis.col_a()
    } else if size.y >= size.z {
        basis.col_b()
    } else {
        basis.col_c()
    };
    axis.normalized_or_zero()
}

fn topple(data: &mut VarDictionary, body: &mut Body) -> bool {
    let axis = long_axis(data, body.get_global_basis());
    if axis.y.abs() < 0.35 || data.get("topples").is_some_and(|v| v.to::<i64>() >= 4) {
        return false;
    }
    increment(data, "topples");
    let away = Vector3::new(axis.x, 0.0, axis.z);
    let away = if away.length() > 0.01 {
        away.normalized()
    } else {
        Vector3::RIGHT
    };
    let torque = Vector3::UP.cross(away) * body.get_mass() * 0.6;
    body.apply_torque_impulse(torque);
    body.set_sleeping(false);
    true
}

fn land(drops: &mut Obj, id: i64, data: &mut VarDictionary, body: &mut Body) {
    data.remove("ground_in");
    let Some(mut clock) = rows(drops) else {
        return;
    };
    if !inside(drops) {
        return;
    }
    let at = body.get_global_transform();
    let axis = long_axis(data, at.basis);
    let level = Vector3::new(axis.x, 0.0, axis.z);
    let level = if level.length() < 0.01 {
        Vector3::RIGHT
    } else {
        level.normalized()
    };
    let turn = axis.cross(level);
    let mut flat = at.basis.orthonormalized();
    if turn.length() >= 0.0001 {
        let normal = turn.normalized();
        flat = Basis::from_axis_angle(normal, axis.signed_angle_to(level, normal)) * flat;
    }
    let landing = clock.bind_mut().ground(
        body.clone(),
        Transform3D::new(flat, at.origin),
        RESCUE_DEPTH as f64,
        SUPPORT_GAP,
    );
    match landing.at(0).to::<i64>() {
        1 => {
            data.set("floorless", true);
            clock.bind_mut().mark_floorless(id);
        }
        2 => {
            body.set_global_transform(landing.at(1).to());
            bump(drops, "_revision");
            drops.emit_signal("settled", vslice![id, body.get_global_transform()]);
        }
        _ => {}
    }
}

pub(super) fn acts(drops: &mut Obj, actions: PackedInt64Array) {
    if owns(drops, ACT) {
        drops.call("_act_on", &[actions.to_variant()]);
        return;
    }
    for &[id, what] in actions.as_slice().as_chunks::<2>().0 {
        let Some((mut data, mut body)) = entry(drops, id) else {
            continue;
        };
        match what {
            1 => rescue(drops, id, &mut data, &mut body),
            2 => {
                if drops.get("rules").to::<Obj>().get("lie_flat").booleanize()
                    && topple(&mut data, &mut body)
                {
                    if let Some(mut clock) = rows(drops) {
                        clock.bind_mut().nudged(id);
                    }
                } else {
                    rest(drops, id, &mut data, &mut body);
                }
            }
            3 => rest_grounded(drops, id, &mut data, &mut body),
            4 => land(drops, id, &mut data, &mut body),
            5 => remove(drops, id, 0, true),
            _ => {}
        }
    }
}

pub(super) fn check(drops: &mut Obj) -> i64 {
    if owns(drops, CHECK) {
        return drops.call("check_support", &[]).to();
    }
    check_stock(drops)
}

fn check_stock(drops: &mut Obj) -> i64 {
    if !drops.get("is_authority").booleanize()
        || !inside(drops)
        || drops.get("collision_mask").to::<i64>() == 0
    {
        return 0;
    }
    let Some(mut clock) = rows(drops) else {
        return 0;
    };
    let unsupported = clock.bind_mut().unsupported(SUPPORT_GAP);
    let mut woke = 0;
    for id in unsupported.as_slice().iter().copied() {
        let Some((mut data, mut body)) = entry(drops, id) else {
            continue;
        };
        let times = increment(&mut data, "refalls");
        let max = drops.get("rules").to::<Obj>().get("refall_max").to::<i64>();
        if max > 0 && times > max {
            queue(drops, id, &mut data, 1);
            continue;
        }
        wake(drops, id, &mut data, &mut body);
        body.set_sleeping(false);
        announce(drops, id, &body);
        woke += 1;
    }
    woke
}

fn victim(drops: &mut Obj, keep: i64) -> i64 {
    if owns(drops, VICTIM) {
        return drops.call("_victim", &[keep.to_variant()]).to();
    }
    let pinned = drops.get("_pinned").to::<AnyDictionary>();
    let mut ids = entries(drops)
        .iter_shared()
        .filter_map(|(id, data)| {
            let id = id.to::<i64>();
            (id != keep && !pinned.contains_key(id)).then_some((id, data.to::<VarDictionary>()))
        })
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return 0;
    }
    let policy = drops.get("rules").to::<Obj>().get("evict").to::<i64>();
    if policy == 2 {
        let mut rng = drops.get("rng").to::<Gd<RandomNumberGenerator>>();
        return ids[rng.randi() as usize % ids.len()].0;
    }
    let mut clock = rows(drops);
    let mut best = 0;
    let mut key = f64::INFINITY;
    for (id, data) in ids.drain(..) {
        let order = data.at("order").to::<i64>() as f64;
        let at = if policy == 0 {
            order
        } else {
            let last = clock
                .as_mut()
                .and_then(|rows| rows.bind_mut().times_of(id).get(5))
                .unwrap_or_else(|| data.at("touched").to());
            last + order * 1e-6
        };
        if at < key {
            key = at;
            best = id;
        }
    }
    best
}

pub(super) fn cap(drops: &mut Obj, max: i64, keep: i64) -> i64 {
    if owns(drops, CAP) {
        return drops.call("_enforce_cap", vslice![max, keep]).to();
    }
    cap_stock(drops, max, keep)
}

fn cap_stock(drops: &mut Obj, max: i64, keep: i64) -> i64 {
    let mut gone = 0;
    while max > 0 && entries(drops).len() as i64 > max {
        let id = victim(drops, keep);
        if id == 0 {
            break;
        }
        remove(drops, id, 0, true);
        gone += 1;
    }
    gone
}

pub(super) fn scan(drops: &mut Obj) -> i64 {
    if owns(drops, SCAN) {
        return drops.call("scan", &[]).to();
    }
    scan_stock(drops)
}

fn scan_stock(drops: &mut Obj) -> i64 {
    if !drops.get("is_authority").booleanize() {
        return 0;
    }
    let expired = rows(drops)
        .map(|clock| clock.bind().expired())
        .unwrap_or_default();
    for id in expired.as_slice() {
        remove(drops, *id, 0, true);
    }
    let count = drops.get("rules").to::<Obj>().get("max_count").to::<i64>();
    expired.len() as i64 + cap(drops, count, 0)
}

pub(crate) fn hit(
    drops: &mut Obj,
    id: i64,
    point: Vector3,
    direction: Vector3,
    momentum: f64,
) -> bool {
    if owns(drops, HIT) {
        return drops
            .call("hit", vslice![id, point, direction, momentum])
            .booleanize();
    }
    hit_stock(drops, id, point, direction, momentum)
}

fn hit_stock(drops: &mut Obj, id: i64, point: Vector3, direction: Vector3, momentum: f64) -> bool {
    let rules = drops.get("rules").to::<Obj>();
    if !drops.get("is_authority").booleanize() || !rules.get("shootable").booleanize() {
        return false;
    }
    let Some((mut data, mut body)) = entry(drops, id) else {
        return false;
    };
    wake(drops, id, &mut data, &mut body);
    let impulse = direction.normalized_or_zero()
        * momentum as f32
        * rules.get("impulse_scale").to::<f64>() as f32;
    let mass = body.get_mass();
    let velocity = body.get_linear_velocity() + impulse / mass;
    let spin = body.get_angular_velocity()
        + (point - body.get_global_position()).cross(impulse) / mass * 6.0;
    body.set_linear_velocity(velocity);
    body.set_angular_velocity(spin);
    announce(drops, id, &body);
    true
}

pub(crate) fn blast(drops: &mut Obj, centre: Vector3, radius: f64, strength: f64) -> i64 {
    if owns(drops, BLAST) {
        return drops.call("blast", vslice![centre, radius, strength]).to();
    }
    blast_stock(drops, centre, radius, strength)
}

fn blast_stock(drops: &mut Obj, centre: Vector3, radius: f64, strength: f64) -> i64 {
    let rules = drops.get("rules").to::<Obj>();
    let scale = rules.get("blast_scale").to::<f64>();
    if !drops.get("is_authority").booleanize()
        || !rules.get("shootable").booleanize()
        || radius <= 0.0
        || scale <= 0.0
    {
        return 0;
    }
    let see = drops.get("can_see").to::<Callable>();
    let mut rng = drops.get("rng").to::<Gd<RandomNumberGenerator>>();
    let mut moved = 0;
    for key in entries(drops).keys_array().iter_shared() {
        let id = key.to::<i64>();
        let Some((mut data, mut body)) = entry(drops, id) else {
            continue;
        };
        let at = body.get_global_position();
        let offset = at - centre;
        let d = offset.length();
        if d as f64 > radius || !crate::gs_combat::resolve::bullets::visible(&see, centre, at) {
            continue;
        }
        let fall = 1.0 - d as f64 / radius;
        let dir = if d > 0.01 { offset / d } else { Vector3::UP };
        wake(drops, id, &mut data, &mut body);
        let mass = body.get_mass();
        let velocity = body.get_linear_velocity()
            + (dir + Vector3::UP * 0.35).normalized_or_zero()
                * strength as f32
                * fall as f32
                * scale as f32
                / mass;
        let mut roll = || rng.randf_range(-1.0, 1.0);
        let spin = body.get_angular_velocity()
            + Vector3::new(roll(), roll(), roll()) * strength as f32 * fall as f32 * 0.5 / mass;
        body.set_linear_velocity(velocity);
        body.set_angular_velocity(spin);
        announce(drops, id, &body);
        moved += 1;
    }
    moved
}

#[godot_api(secondary)]
impl GSSimWeaponTicks {
    #[func]
    fn hit_drop(
        mut drops: Obj,
        id: i64,
        point: Vector3,
        direction: Vector3,
        momentum: f64,
    ) -> bool {
        hit_stock(&mut drops, id, point, direction, momentum)
    }

    #[func]
    fn blast_drops(mut drops: Obj, centre: Vector3, radius: f64, strength: f64) -> i64 {
        blast_stock(&mut drops, centre, radius, strength)
    }

    #[func]
    fn remove_drop(mut drops: Obj, id: i64, taker: i64, tell: bool) {
        remove_stock(&mut drops, id, taker, tell);
    }
    /// Puts drop [param id] to rest where it lies now.
    #[func]
    fn rest_drop(mut drops: Obj, id: i64) {
        let _entered = crate::stock::entered(&drops, "_rest");
        if let Some((mut data, mut body)) = entry(&drops, id) {
            rest(&mut drops, id, &mut data, &mut body);
        }
    }
    /// Lets drop [param id] move again.
    #[func]
    fn wake_drop(mut drops: Obj, id: i64) {
        let _entered = crate::stock::entered(&drops, "_wake");
        if let Some((mut data, mut body)) = entry(&drops, id) {
            wake(&mut drops, id, &mut data, &mut body);
        }
    }
    #[func]
    fn check_support(mut drops: Obj) -> i64 {
        check_stock(&mut drops)
    }
    #[func]
    fn scan(mut drops: Obj) -> i64 {
        scan_stock(&mut drops)
    }
    #[func]
    fn enforce_cap(mut drops: Obj, max: i64, keep: i64) -> i64 {
        cap_stock(&mut drops, max, keep)
    }
    #[func]
    fn enforce_active(mut drops: Obj, keep: i64) {
        active_stock(&mut drops, keep);
    }
}
