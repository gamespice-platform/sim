//! Impact falloff, fatigue and ordered tyre, hub and body losses.
use crate::game_frame::{float, num};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
type Events = Array<VarDictionary>;
static DAMAGE: Stock = Stock::new(
    "gs_vehicle_damage.gd",
    &[
        "hit",
        "hit_wheel",
        "_falloff",
        "wheel_state",
        "wear_of",
        "grip_of",
        "apply_dict",
    ],
);

fn wheels(model: &Obj) -> AnyArray {
    model.get("wheels").to()
}

fn parts(model: &Obj) -> VarDictionary {
    model.get("parts").to()
}

fn loss(kind: &str, index: usize) -> VarDictionary {
    vdict! {"kind"=>kind,"wheel"=>index as i64}
}

fn impact(model: &Obj, at: Vector3, dv: f64) -> Events {
    let mut out = Events::new();
    if dv <= 0.0 {
        return out;
    }
    let widen = 1.0 + dv * num(model, "reach_growth");
    let min = num(model, "min_share");
    let fatigue = num(model, "fatigue");
    let felt = |part: &Obj| {
        let distance = at.distance_to(part.get("centre").to::<Vector3>()) as f64;
        let reach = num(part, "reach") * widen;
        dv * (1.0 - distance / reach).clamp(0.0, 1.0)
    };
    for (id, value) in parts(model).iter_shared() {
        let mut part = value.to::<Obj>();
        if part.get("lost").booleanize() {
            continue;
        }
        let force = felt(&part);
        let strength = num(&part, "strength");
        let health = num(&part, "health");
        if force < strength * min {
            if fatigue > 0.0 && force > 0.0 {
                part.set(
                    "health",
                    &(health - force / strength * fatigue).max(0.05).to_variant(),
                );
            }
            continue;
        }
        let next = health - force / strength;
        part.set("health", &next.max(0.0).to_variant());
        if next <= 0.0 {
            part.set("lost", &true.to_variant());
            out.push(&vdict! {"kind"=>"part","id"=>id});
        }
    }
    for (i, entry) in wheels(model).iter_shared().enumerate() {
        let wheel = entry.to::<Obj>();
        let speed = felt(&wheel);
        if DAMAGE.own(model) & 2 != 0 {
            let changes = model
                .clone()
                .call("hit_wheel", &vslice![i as i64, speed])
                .to::<Events>();
            for event in changes.iter_shared() {
                out.push(&event);
            }
        } else {
            wheel_hit(model, wheel, i, speed, &mut out);
        }
    }
    out
}

fn wheel_hit(model: &Obj, mut wheel: Obj, index: usize, dv: f64, out: &mut Events) {
    let mut state = wheel.get("state").to::<i64>();
    if state == 2 {
        return;
    }
    let start = out.len();
    let min = num(model, "min_share");
    let tyre = num(&wheel, "tyre_strength");
    let hub = num(&wheel, "hub_strength");
    let mut worn = false;
    if state == 0 && dv > 0.0 {
        let before = num(&wheel, "wear");
        let rate = if dv >= tyre * min { 1.0 } else { 0.1 };
        let after = (before + dv / tyre * num(model, "wear_rate") * rate).min(0.98);
        wheel.set("wear", &after.to_variant());
        worn = (after * 4.0) as i64 > (before * 4.0) as i64;
    }
    if state == 0 && dv >= tyre * min {
        let health = num(&wheel, "tyre_health") - dv / tyre;
        wheel.set("tyre_health", &health.max(0.0).to_variant());
        if health <= 0.0 {
            state = 1;
            wheel.set("state", &state.to_variant());
            out.push(&loss("popped", index));
        }
    }
    if dv >= hub * min {
        let health = num(&wheel, "hub_health") - dv / hub;
        wheel.set("hub_health", &health.max(0.0).to_variant());
        if health <= 0.0 {
            if state == 0 {
                wheel.set("state", &1i64.to_variant());
                out.push(&loss("popped", index));
            }
            wheel.set("state", &2i64.to_variant());
            out.push(&loss("lost", index));
        }
    }
    if worn && out.len() == start {
        out.push(&loss("worn", index));
    }
}

pub(super) fn hit(model: &mut Obj, at: Vector3, dv: f64) -> Events {
    if !DAMAGE.extends(model) || DAMAGE.own(model) & 5 != 0 {
        return model.call("hit", &vslice![at, dv]).to();
    }
    impact(model, at, dv)
}

pub(super) fn land(model: &mut Obj, index: usize, dv: f64) -> Events {
    if !DAMAGE.extends(model) || DAMAGE.own(model) & 2 != 0 {
        return model.call("hit_wheel", &vslice![index as i64, dv]).to();
    }
    let mut out = Events::new();
    if let Some(wheel) = wheels(model).get(index) {
        wheel_hit(model, wheel.to(), index, dv, &mut out);
    }
    out
}

pub(super) fn tyre(model: &mut Obj, i: usize) -> (i64, f64, f64) {
    let hooks = DAMAGE.own(model);
    if hooks & 56 != 0 || !DAMAGE.extends(model) {
        let index = (i as i64).to_variant();
        return (
            model.call("wheel_state", std::slice::from_ref(&index)).to(),
            model.call("wear_of", std::slice::from_ref(&index)).to(),
            model.call("grip_of", &[index]).to(),
        );
    }
    let Some(wheel) = wheels(model).get(i).and_then(|v| v.try_to::<Obj>().ok()) else {
        return (0, 0.0, 1.0);
    };
    let state = wheel.get("state").to::<i64>();
    let wear = if state == 0 { num(&wheel, "wear") } else { 1.0 };
    let grip = match state {
        1 => num(model, "popped_grip"),
        2 => num(model, "hub_grip"),
        _ => 1.0 - num(model, "worn_grip_loss") * wear,
    };
    (state, wear, grip)
}

pub(crate) fn to_dict(model: &mut Obj) -> VarDictionary {
    static WIRE: Stock = Stock::new("gs_vehicle_damage.gd", &["to_dict", "lost_parts"]);
    if !WIRE.extends(model) || WIRE.own(model) != 0 {
        return model.call("to_dict", &[]).to();
    }
    let mut states = Array::<i64>::new();
    let mut wear = Array::<i64>::new();
    let mut lost = Array::<GString>::new();
    for wheel in wheels(model)
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
    {
        states.push(wheel.get("state").to::<i64>());
        wear.push((num(&wheel, "wear") * 100.).round() as i64);
    }
    for (id, value) in parts(model).iter_shared() {
        if value
            .try_to::<Obj>()
            .is_ok_and(|part| part.get("lost").booleanize())
        {
            lost.push(&id.stringify());
        }
    }
    vdict! {"lost"=>lost,"wheels"=>states,"wear"=>wear}
}

pub(super) fn apply(model: &mut Obj, data: VarDictionary) -> Events {
    if !DAMAGE.extends(model) || DAMAGE.own(model) & 64 != 0 {
        return model.call("apply_dict", &[data.to_variant()]).to();
    }
    let list = |key: &str| data.get(key).and_then(|v| v.try_to::<AnyArray>().ok());
    let mut out = Events::new();
    let mut lost = VarDictionary::new();
    if let Some(ids) = list("lost") {
        for id in ids.iter_shared() {
            lost.set(StringName::from(&id.stringify()), true);
        }
    }
    for (id, entry) in parts(model).iter_shared() {
        let mut part = entry.to::<Obj>();
        let missing = lost.contains_key(&id);
        if missing && !part.get("lost").booleanize() {
            out.push(&vdict! {"kind"=>"part","id"=>id});
        }
        part.set("lost", &missing.to_variant());
        part.set("health", &(if missing { 0.0f64 } else { 1.0 }).to_variant());
    }
    let Some(states) = list("wheels") else {
        return out;
    };
    let wear = list("wear");
    for (i, entry) in wheels(model).iter_shared().enumerate().take(states.len()) {
        let mut wheel = entry.to::<Obj>();
        let state = states.at(i).to::<i64>().clamp(0, 2);
        let before = wheel.get("state").to::<i64>();
        if state > before {
            if before == 0 {
                out.push(&loss("popped", i));
            }
            if state == 2 {
                out.push(&loss("lost", i));
            }
        }
        wheel.set("state", &state.to_variant());
        wheel.set(
            "tyre_health",
            &(if state == 0 { 1.0f64 } else { 0.0 }).to_variant(),
        );
        if let Some(percent) = wear.as_ref().and_then(|w| w.get(i)) {
            let previous = num(&wheel, "wear");
            let next = if state == 0 {
                (float(&percent) / 100.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            wheel.set("wear", &next.to_variant());
            if state == 0 && (next - previous).abs() >= 0.05 {
                out.push(&loss("worn", i));
            }
        }
        wheel.set(
            "hub_health",
            &(if state == 2 { 0.0f64 } else { 1.0 }).to_variant(),
        );
    }
    out
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimVehicleDamage {}

#[godot_api]
impl GSSimVehicleDamage {
    #[func(gd_self)]
    fn hit(this: Gd<Self>, at: Vector3, dv: f64) -> Events {
        impact(&this.upcast(), at, dv)
    }
    #[func(gd_self)]
    fn hit_wheel(this: Gd<Self>, index: i64, dv: f64) -> Events {
        let model = this.upcast::<Object>();
        let mut out = Events::new();
        if index >= 0
            && let Some(wheel) = wheels(&model).get(index as usize)
        {
            wheel_hit(&model, wheel.to(), index as usize, dv, &mut out);
        }
        out
    }
    #[func(gd_self)]
    fn apply_dict(this: Gd<Self>, data: VarDictionary) -> Events {
        apply(&mut this.upcast(), data)
    }
}
