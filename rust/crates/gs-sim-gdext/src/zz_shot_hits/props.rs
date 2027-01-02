//! The direct impact of a shot on a crate, a map toy or a support.
use super::{object, read};
use crate::zz_own::says_again;
use godot::classes::{RandomNumberGenerator, RigidBody3D, Script};
use godot::prelude::*;
type Obj = Gd<Object>;

pub(crate) fn crate_id(crates: &mut Obj, toy: &Obj) -> i64 {
    if says_again(crates, &["id_of"]) {
        return crates
            .call("id_of", vslice![*toy])
            .try_to_relaxed()
            .unwrap_or(-1);
    }
    let rows = crates.get("_toys").to::<VarDictionary>();
    rows.iter_shared()
        .find_map(|(id, row)| (row == toy.to_variant()).then(|| id.to()))
        .unwrap_or(-1)
}

fn number(value: Option<Variant>, default: f64) -> f64 {
    value
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(default)
}

pub(crate) fn factor(crates: &mut Obj, id: i64, key: &str, low: f64, high: f64) -> f64 {
    if says_again(crates, &["_factor"]) {
        return crates.call("_factor", vslice![id, key, low, high]).to();
    }
    let Some(game) = object(crates, "game") else {
        return low;
    };
    let item = object(&game, "loot")
        .and_then(|loot| loot.get("entries").to::<VarDictionary>().get(id))
        .and_then(|row| row.to::<VarDictionary>().get("item"))
        .and_then(|value| value.try_to_relaxed::<StringName>().ok())
        .unwrap_or_default();
    let Some(mut boxes) = object(&game, "boxes")
        .filter(|boxes| boxes.get("types").to::<VarDictionary>().contains_key(&item))
    else {
        return crates
            .get("_rng")
            .try_to::<Gd<RandomNumberGenerator>>()
            .map_or(low, |mut rng| {
                f64::from(rng.randf_range(low as f32, high.max(low) as f32))
            });
    };
    if says_again(&boxes, &["number", "span", "_draw"]) {
        return boxes.call("number", vslice![item, key, low, high]).to();
    }
    let row = boxes
        .get("types")
        .to::<VarDictionary>()
        .at(&item)
        .to::<VarDictionary>();
    let params = row
        .get("params")
        .map_or_else(VarDictionary::new, |v| v.to());
    let mut min = low;
    let mut max = high;
    if let Some(raw) = params.get(key) {
        if let Ok(values) = raw.try_to::<VarArray>()
            && !values.is_empty()
        {
            min = number(values.get(0), min);
            max = number(values.get(values.len() - 1), max);
        } else if let Ok(value) = raw.try_to_relaxed::<f64>() {
            min = value;
            max = value
        }
    }
    if let Some(config) = object(&game, "config") {
        let overrides = config.get("box_params").to::<VarDictionary>();
        let low = number(overrides.get(format!("{item}.{key}.min").as_str()), -1.0);
        let high = number(overrides.get(format!("{item}.{key}.max").as_str()), -1.0);
        if low >= 0.0 {
            min = low
        }
        if high >= 0.0 {
            max = high
        }
    }
    let max = max.max(min);
    if boxes.get("_extreme").booleanize() || min >= max {
        return max;
    }
    boxes
        .get("_rng")
        .try_to::<Gd<RandomNumberGenerator>>()
        .map_or(max, |mut rng| {
            f64::from(rng.randf_range(min as f32, max as f32))
        })
}

pub(crate) fn count(toys: &mut Obj) -> i64 {
    if says_again(toys, &["count"]) {
        return toys.call("count", &[]).to();
    }
    toys.get("toys").to::<VarArray>().len() as i64
}

pub(crate) fn kept(toys: &mut Obj, index: i64, toy: &Obj) -> bool {
    if says_again(toys, &["toy"]) {
        return toys
            .call("toy", vslice![index])
            .try_to::<Obj>()
            .is_ok_and(|held| held == *toy);
    }
    index >= 0
        && toys
            .get("toys")
            .to::<VarArray>()
            .get(index as usize)
            .and_then(|held| held.try_to::<Obj>().ok())
            .is_some_and(|held| held.is_instance_valid() && held == *toy)
}

pub(crate) fn multiplier(game: &mut Obj, id: &Variant, kind: &Variant) -> f64 {
    let force = if says_again(game, &["_prop_force"]) {
        game.call("_prop_force", &[]).try_to::<Obj>().ok()
    } else {
        object(game, "prop_force").or_else(|| {
            let mut script = crate::zz_asks::constant(game, "ZzPropForce")?
                .try_to::<Gd<Script>>()
                .ok()?;
            let force = script.call("load_file", &[]).try_to::<Obj>().ok()?;
            game.set("prop_force", &force.to_variant());
            Some(force)
        })
    };
    let Some(mut force) = force else { return 1.0 };
    if says_again(&force, &["multiplier"]) {
        return force.call("multiplier", &[id.clone(), kind.clone()]).to();
    }
    let table = force.get("table").to::<VarDictionary>();
    let Some(row) = table.get(&id.stringify()).or_else(|| table.get("*")) else {
        return 1.0;
    };
    let row = row.to::<VarDictionary>();
    number(
        row.get(&kind.stringify()).or_else(|| row.get("default")),
        1.0,
    )
}

fn nudge(toy: &mut Obj, at: Vector3, velocity: Vector3) {
    let Ok(node) = toy.clone().try_cast::<Node3D>() else {
        return;
    };
    let arm = at - node.get_global_transform() * read::<Vector3>(toy, "_pivot");
    let spin = arm.cross(velocity) / arm.length_squared().max(0.04);
    let axes = match toy.get("kind").to_string().as_str() {
        "swing" => Vector3::RIGHT,
        "seesaw" => Vector3::BACK,
        "spinner" => Vector3::UP,
        "bag" | "wobble" => Vector3::new(1.0, 0.0, 1.0),
        _ => Vector3::ZERO,
    };
    let next = read::<Vector3>(toy, "_spin") + (node.get_global_basis().inverse() * spin) * axes;
    toy.set("_spin", &next.to_variant());
}

pub(crate) fn hit(
    toys: &mut Obj,
    toy: &mut Obj,
    collider: &Variant,
    at: Vector3,
    direction: Vector3,
    impulse: f64,
) -> i64 {
    if says_again(toys, &["hit", "toy_of"]) {
        return toys
            .call("hit", vslice![*collider, at, direction, impulse])
            .to();
    }
    if !toys.get("authoritative").booleanize()
        || !object(toys, "rules").is_some_and(|rules| rules.get("enabled").booleanize())
    {
        return -1;
    }
    if says_again(
        toy,
        &[
            "hit",
            "_wake",
            "_nudge",
            "_axes",
            "_pivot_global",
            "_bump_count",
        ],
    ) {
        if !toy
            .call("hit", vslice![at, direction, impulse])
            .booleanize()
        {
            return -1;
        }
    } else {
        if !toy.get("authoritative").booleanize() || impulse <= 0.0 {
            return -1;
        }
        if toy.get("kind").to::<StringName>() == "bell" {
            let count = (read::<i64>(toy, "count") + 1) % 256;
            toy.set("count", &count.to_variant());
        } else {
            let Some(mut body) =
                object(toy, "body").and_then(|body| body.try_cast::<RigidBody3D>().ok())
            else {
                return -1;
            };
            let push = direction.normalized_or_zero() * impulse as f32;
            if toy.get("_driven").booleanize() {
                let mass = number(toy.get("def").to::<VarDictionary>().get("mass"), 1.0);
                nudge(toy, at, push / mass.max(0.1) as f32);
            } else {
                if body.is_sleeping() {
                    body.set_sleeping(false)
                }
                let offset = at - body.get_global_position();
                body.apply_impulse_ex(push).position(offset).done();
            }
        }
    }
    toy.set("touched_at", &toys.get("_now"));
    read(toy, "index")
}

fn ray(box_: Aabb, from: Vector3, direction: Vector3) -> Option<f32> {
    let end = box_.position + box_.size;
    let mut near = 0.0f32;
    let mut far = f32::INFINITY;
    for (origin, delta, min, max) in [
        (from.x, direction.x, box_.position.x, end.x),
        (from.y, direction.y, box_.position.y, end.y),
        (from.z, direction.z, box_.position.z, end.z),
    ] {
        if delta == 0.0 {
            if origin < min || origin > max {
                return None;
            }
            continue;
        }
        let a = (min - origin) / delta;
        let b = (max - origin) / delta;
        near = near.max(a.min(b));
        far = far.min(a.max(b));
        if near > far {
            return None;
        }
    }
    Some(near * direction.length())
}

pub(super) fn support(
    supports: VarArray,
    from: Vector3,
    direction: Vector3,
    reach: f64,
    amount: f64,
) {
    let mut best = None;
    let mut distance = reach as f32;
    for s in supports
        .iter_shared()
        .filter_map(|s| s.try_to::<Obj>().ok())
    {
        if s.get("_broken").booleanize() {
            continue;
        }
        if let Some(t) = ray(s.get("box").to(), from, direction)
            && t < distance
        {
            distance = t;
            best = Some(s);
        }
    }
    let Some(mut best) = best else { return };
    let at = from + direction * distance;
    if says_again(&best, &["hurt", "_go"]) {
        best.call("hurt", vslice![amount, at]);
        return;
    }
    if !best.get("authoritative").booleanize() || amount <= 0.0 {
        return;
    }
    let left = read::<f64>(&best, "health") - amount;
    if left > 0.0 {
        best.set("health", &left.to_variant());
        best.emit_signal("damaged", vslice![left]);
        return;
    }
    broken(&mut best, at);
}

pub(crate) fn broken(best: &mut Obj, at: Vector3) {
    if best.get("_broken").booleanize() {
        return;
    }
    best.set("_broken", &true.to_variant());
    best.set("health", &0.0f64.to_variant());
    best.set("collision_layer", &0i64.to_variant());
    if let Some(mut visual) = object(best, "visual").filter(Gd::is_instance_valid) {
        visual.set("visible", &false.to_variant())
    }
    let broken_now = best.get("holds");
    best.emit_signal("broken", vslice![broken_now, at]);
}
