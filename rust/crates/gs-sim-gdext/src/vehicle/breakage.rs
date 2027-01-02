// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{GSSimVehicleBreakage, damage, wheeled};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Node3D, RigidBody3D, VehicleWheel3D};
use godot::prelude::*;

type Obj = Gd<Object>;
type Events = Array<VarDictionary>;
static BREAK: Stock = Stock::new(
    "gs_vehicle_breakage.gd",
    &[
        "hit",
        "_landed",
        "_show",
        "_lose_part",
        "_set_wheel",
        "_throw_wheel",
        "_throw_copy",
        "_kick",
        "_point_velocity",
        "_restore_all",
    ],
);
static CHASSIS: Stock = Stock::new("gs_vehicle_wheeled.gd", &["set_wheel_grip"]);

fn permitted(host: &Obj) -> bool {
    let gate = host.get("harm_gate").to::<Callable>();
    !gate.is_valid() || gate.call(&[]).booleanize()
}

fn impact(host: &mut Obj, at: Vector3, dv: f64) -> Events {
    host.set("last_hit", &dv.to_variant());
    host.set("last_hit_at", &at.to_variant());
    if !permitted(host) {
        return Events::new();
    }
    host.emit_signal("impact", vslice![at, dv]);
    let Some(mut model) = obj(host, "damage") else {
        return Events::new();
    };
    let scaled = dv * num(host, "hit_scale");
    let events = damage::hit(&mut model, at, scaled);
    show(host, &events, at, scaled);
    events
}

fn landing(host: &mut Obj, index: usize, down: f64) {
    if !permitted(host) {
        return;
    }
    let Some(mut model) = obj(host, "damage") else {
        return;
    };
    let Some(wheel) = wheel(host, index) else {
        return;
    };
    let at = wheel.get_position();
    host.set("last_hit", &down.to_variant());
    host.set("last_hit_at", &at.to_variant());
    let events = damage::land(&mut model, index, down);
    show(host, &events, at, down);
}

fn wheel(host: &Obj, index: usize) -> Option<Gd<VehicleWheel3D>> {
    host.get("_wheels")
        .to::<Array<Gd<VehicleWheel3D>>>()
        .get(index)
}

fn frame(mut host: Obj, delta: f64) {
    let (Ok(mut native), Ok(body), Some(model)) = (
        host.get("_native").try_to::<Gd<GSSimVehicleBreakage>>(),
        host.get("body").try_to::<Gd<RigidBody3D>>(),
        obj(&host, "damage"),
    ) else {
        return;
    };
    if host.get("_native_damage") != model.to_variant() {
        host.set("_native_damage", &model.to_variant());
        native.bind_mut().set_damage(model);
    }
    let simulate = host.get("simulate").booleanize();
    if simulate {
        let threshold = num(&host, "landing_threshold");
        let mut felt = native
            .bind_mut()
            .feel(num(&host, "hit_threshold"), threshold);
        let hooks = BREAK.own(&host);
        if let [_, x, y, z, dv] = felt.as_slice() {
            let at = body.to_local(Vector3::new(*x as f32, *y as f32, *z as f32));
            if hooks & 1 != 0 {
                host.call("hit", vslice![at, *dv]);
            } else {
                impact(&mut host, at, *dv);
            }
            felt = native.bind_mut().land(0, threshold);
        }
        while let [index, down] = felt.as_slice() {
            let i = *index as i64;
            if hooks & 2 != 0 {
                host.call("_landed", vslice![i, *down]);
            } else {
                landing(&mut host, i as usize, *down);
            }
            felt = native.bind_mut().land(i + 1, threshold);
        }
    }
    let sparks = native.bind_mut().drag(delta, simulate);
    for row in sparks.as_slice().as_chunks::<5>().0 {
        let point = Vector3::new(row[1] as f32, row[2] as f32, row[3] as f32);
        host.emit_signal("scraping", vslice![row[0] as i64, point, row[4]]);
    }
}

fn show(host: &mut Obj, events: &Events, at: Vector3, dv: f64) {
    if events.is_empty() {
        return;
    }
    let hooks = BREAK.own(host);
    if hooks & 4 != 0 {
        host.call("_show", vslice![*events, at, dv]);
        return;
    }
    let Ok(body) = host.get("body").try_to::<Gd<RigidBody3D>>() else {
        return;
    };
    for mut event in events.iter_shared() {
        match event.at("kind").to_string().as_str() {
            "part" => {
                if hooks & 8 != 0 {
                    host.call("_lose_part", vslice![event, at, dv]);
                } else {
                    part(host, &body, &mut event, at, dv);
                }
            }
            "popped" | "worn" | "lost" => {
                let i = event.at("wheel").to::<i64>();
                if hooks & 16 != 0 {
                    host.call("_set_wheel", vslice![i, event]);
                } else {
                    set_wheel(host, i as usize, &mut event);
                }
                if event.at("kind").to_string() == "lost" {
                    if hooks & 32 != 0 {
                        host.call("_throw_wheel", vslice![i, event, at, dv]);
                    } else {
                        throw_wheel(host, &body, i as usize, &mut event, at, dv);
                    }
                }
            }
            _ => (),
        }
        host.emit_signal("broke", &[event.to_variant()]);
    }
}

fn speed(
    host: &mut Obj,
    body: &Gd<RigidBody3D>,
    center: Vector3,
    at: Vector3,
    dv: f64,
    share: f32,
) -> Vector3 {
    let basis = body.get_global_basis();
    let hooks = BREAK.own(host);
    let initial = if hooks & 256 != 0 {
        host.call("_point_velocity", &[center.to_variant()]).to()
    } else {
        body.get_linear_velocity() + body.get_angular_velocity().cross(basis * center)
    };
    if dv <= 0.0 {
        return initial;
    }
    let kick = if hooks & 128 != 0 {
        host.call("_kick", vslice![at, center, dv]).to::<Vector3>()
    } else {
        let mut away = basis * (center - at);
        away.y = away.y.max(0.0) + 0.5;
        away.normalized() * (dv * num(host, "kick_share")).min(num(host, "kick_most")) as f32
    };
    initial + kick * share
}

fn part(host: &mut Obj, body: &Gd<RigidBody3D>, event: &mut VarDictionary, at: Vector3, dv: f64) {
    let Some(model) = obj(host, "damage") else {
        return;
    };
    let Some(part) = model
        .get("parts")
        .to::<VarDictionary>()
        .get(&event.at("id"))
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    let center = part.get("centre").to::<Vector3>();
    event.set("at", body.to_global(center));
    if !event.contains_key("velocity") {
        event.set("velocity", speed(host, body, center, at, dv, 1.0));
    }
    let mass = num(&part, "mass");
    if mass > 0.0 && host.get("simulate").booleanize() {
        let floor = num(host, "_start_mass") * num(host, "min_mass_fraction");
        let total = body.get_mass() as f64;
        let lost = mass.min((total - floor).max(0.0));
        body.clone().set_mass((total - lost) as f32);
        let taken = num(host, "mass_taken") + lost;
        host.set("mass_taken", &taken.to_variant());
    }
    if let Some(node) = host
        .get("_parts")
        .to::<VarDictionary>()
        .get(&part.get("id"))
        .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
        .filter(|n| n.is_visible())
    {
        let spin = body.get_global_basis() * Vector3::new(2.0, 1.0, -1.5);
        throw_copy(host, node, event.at("velocity").to(), spin, mass.max(15.0));
    }
}

fn set_wheel(host: &mut Obj, index: usize, event: &mut VarDictionary) {
    let (Some(mut wheel), Some(mut model)) = (wheel(host, index), obj(host, "damage")) else {
        return;
    };
    let (state, wear, grip) = damage::tyre(&mut model, index);
    event.set("at", wheel.get_global_position());
    let base = host.get("_radius").to::<Array<f64>>().at(index);
    let popped = num(&model, "popped_radius");
    let radius = match state {
        1 => popped,
        2 => num(&model, "hub_radius"),
        _ => 1.0,
    };
    wheel.set_radius((base * radius) as f32);
    if state == 2 {
        if !wheel.has_meta("gs_breakage_traction") {
            let used = wheel.get("use_as_traction");
            wheel.set_meta("gs_breakage_traction", &used);
        }
        wheel.set("use_as_traction", &false.to_variant());
    }
    if let Some(mut chassis) = obj(host, "chassis") {
        if !CHASSIS.extends(&chassis) || CHASSIS.own(&chassis) != 0 {
            chassis.call("set_wheel_grip", vslice![wheel, grip]);
        } else {
            let mut fractions = chassis.get("_wheel_grip").to::<VarDictionary>();
            if godot::global::is_equal_approx(grip, 1.0) {
                fractions.remove(&wheel);
            } else {
                fractions.set(&wheel, grip.max(0.0));
            }
            wheeled::apply(&mut chassis);
        }
    } else {
        let slip = num(&wheel.clone().upcast(), "wheel_friction_slip") * grip;
        wheel.set("wheel_friction_slip", &slip.to_variant());
    }
    let scale = if state == 1 { popped } else { 1.0 - 0.1 * wear };
    for child in wheel.get_children().iter_shared() {
        let Ok(mut model) = child.try_cast::<Node3D>() else {
            continue;
        };
        if !model.has_meta("gs_breakage_scale") {
            let scale = model.get_scale();
            model.set_meta("gs_breakage_scale", &scale.to_variant());
        }
        let initial = model.get_meta("gs_breakage_scale").to::<Vector3>();
        model.set_scale(initial * scale as f32);
    }
}

fn throw_wheel(
    host: &mut Obj,
    body: &Gd<RigidBody3D>,
    index: usize,
    event: &mut VarDictionary,
    at: Vector3,
    dv: f64,
) {
    let Some(wheel) = wheel(host, index) else {
        return;
    };
    if !event.contains_key("velocity") {
        event.set(
            "velocity",
            speed(host, body, wheel.get_position(), at, dv, 0.5),
        );
    }
    let velocity = event.at("velocity").to::<Vector3>();
    let radius = host.get("_radius").to::<Array<f64>>().at(index).max(0.1) as f32;
    let spin = body.get_global_basis() * Vector3::new(-velocity.length() / radius, 0.0, 0.0);
    for child in wheel.get_children().iter_shared() {
        if let Ok(model) = child.try_cast::<Node3D>()
            && model.is_visible()
        {
            throw_copy(host, model, velocity, spin, 60.0);
        }
    }
}

fn throw_copy(host: &mut Obj, mut model: Gd<Node3D>, velocity: Vector3, spin: Vector3, mass: f64) {
    if BREAK.own(host) & 64 != 0 {
        host.call("_throw_copy", vslice![model, velocity, spin, mass]);
        return;
    }
    if let Some(mut debris) = obj(host, "debris")
        && model.is_inside_tree()
        && let Some(mut parent) = model.get_parent()
        && let Some(mut copy) = model
            .duplicate_node_ex()
            .done_or_null()
            .and_then(|n| n.try_cast::<Node3D>().ok())
    {
        parent.add_child(&copy);
        copy.set_transform(model.get_transform());
        crate::vehicle_port::debris::throw(&mut debris, copy, velocity, spin, mass);
    }
    model.set_visible(false);
}

fn restore(host: &mut Obj) {
    for value in host
        .get("_parts")
        .to::<VarDictionary>()
        .values_array()
        .iter_shared()
    {
        if let Ok(mut node) = value.try_to::<Gd<Node3D>>() {
            node.set_visible(true);
        }
    }
    for (i, mut wheel) in host
        .get("_wheels")
        .to::<Array<Gd<VehicleWheel3D>>>()
        .iter_shared()
        .enumerate()
    {
        set_wheel(host, i, &mut VarDictionary::new());
        if wheel.has_meta("gs_breakage_traction") {
            let used = wheel.get_meta("gs_breakage_traction");
            wheel.set("use_as_traction", &used);
            wheel.remove_meta("gs_breakage_traction");
        }
        for child in wheel.get_children().iter_shared() {
            if let Ok(mut node) = child.try_cast::<Node3D>() {
                node.set_visible(true);
            }
        }
    }
    let removed = num(host, "mass_taken");
    if removed > 0.0
        && host.get("simulate").booleanize()
        && let Ok(mut body) = host.get("body").try_to::<Gd<RigidBody3D>>()
    {
        let mass = body.get_mass() + removed as f32;
        body.set_mass(mass);
        host.set("mass_taken", &0.0f64.to_variant());
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimVehicleBreakageNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimVehicleBreakageNode {
    fn physics_process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        frame(node, delta);
    }
}

#[godot_api]
impl GSSimVehicleBreakageNode {
    #[func(gd_self)]
    fn hit(this: Gd<Self>, at: Vector3, dv: f64) -> Events {
        impact(&mut this.upcast(), at, dv)
    }
    #[func(gd_self)]
    fn show_events(
        this: Gd<Self>,
        events: Events,
        #[opt(default = Vector3::ZERO)] at: Vector3,
        #[opt(default = 0.0)] dv: f64,
    ) {
        show(&mut this.upcast(), &events, at, dv);
    }
    #[func(gd_self)]
    pub(crate) fn apply_state(
        this: Gd<Self>,
        state: VarDictionary,
        #[opt(default=crate::any_dict::Opt(VarDictionary::new()))] velocities: crate::any_dict::Opt<
            VarDictionary,
        >,
    ) -> Events {
        let mut host = this.upcast::<Object>();
        let Some(mut model) = obj(&host, "damage") else {
            return Events::new();
        };
        let events = damage::apply(&mut model, state);
        for mut event in events.iter_shared() {
            let key = event.get("id").map_or_else(
                || format!("wheel{}", event.at("wheel").to::<i64>()),
                |id| id.to_string(),
            );
            if let Some(speed) = velocities.0.get(key.as_str()) {
                event.set("velocity", &speed);
            }
        }
        show(&mut host, &events, Vector3::ZERO, 0.0);
        if events.is_empty()
            && !model
                .get("parts")
                .to::<VarDictionary>()
                .values_array()
                .iter_shared()
                .any(|v| v.to::<Obj>().get("lost").booleanize())
        {
            if BREAK.own(&host) & 512 != 0 {
                host.call("_restore_all", &[]);
            } else {
                restore(&mut host);
            }
        }
        events
    }
    #[func(gd_self)]
    fn _show(this: Gd<Self>, events: Events, at: Vector3, dv: f64) {
        let _entered = crate::stock::entered(&this, "_show");
        show(&mut this.upcast(), &events, at, dv);
    }
    #[func(gd_self)]
    fn _set_wheel(this: Gd<Self>, i: i64, mut event: VarDictionary) {
        if i >= 0 {
            set_wheel(&mut this.upcast(), i as usize, &mut event);
        }
    }
    #[func(gd_self)]
    fn _restore_all(this: Gd<Self>) {
        restore(&mut this.upcast());
    }
}
