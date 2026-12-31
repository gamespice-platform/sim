use super::*;
use godot::builtin::AnyArray;
use godot::classes::{RigidBody3D, Script, StandardMaterial3D, base_material_3d::Feature};
thread_local! {
    static LOOK:Option<Gd<Script>>=try_load("res://addons/gs_props/toys/gs_prop_toy_look.gd").ok();
}
fn material(toy: &Obj, part: &str, index: usize, emit: f32) {
    let Some(mut mesh) = obj(toy, part) else {
        return;
    };
    let colours = toy
        .get("def")
        .to::<VarDictionary>()
        .get_or_nil("colours")
        .try_to::<AnyArray>()
        .unwrap_or_else(|_| crate::any_dict::no_array());
    let colour = if colours.is_empty() {
        Color::WHITE
    } else {
        colours.at(index % colours.len()).to()
    };
    let key = GString::from(&format!("{}|0.30|{emit:.2}", colour.to_html()));
    let mut cache = LOOK
        .with(|s| {
            s.as_ref()
                .map(|s| s.get("_materials").to::<VarDictionary>())
        })
        .unwrap_or_default();
    let material = cache
        .get(&key)
        .and_then(|m| m.try_to::<Gd<StandardMaterial3D>>().ok())
        .unwrap_or_else(|| {
            let mut made = StandardMaterial3D::new_gd();
            made.set_albedo(colour);
            made.set_roughness(0.3);
            if emit > 0. {
                made.set_feature(Feature::EMISSION, true);
                made.set_emission(colour);
                made.set_emission_energy_multiplier(emit);
            }
            cache.set(&key, &made);
            made
        });
    mesh.set("material_override", &material.to_variant());
}
fn bump(toy: &mut Obj) {
    if TOY.own(toy) & 256 != 0 {
        toy.call("_bump_count", &[]);
        return;
    }
    let count = (toy.get("count").to::<i64>() + 1) % 256;
    toy.set("count", &count.to_variant());
}
fn set_on(toy: &mut Obj, on: bool) {
    if TOY.own(toy) & 128 != 0 {
        toy.call("_set_on", vslice![on]);
        return;
    }
    toy.set("on", &on.to_variant());
    static SHOW: Stock = Stock::new("gs_prop_toy.gd", &["_show_on", "_mat", "_colour"]);
    if SHOW.own(toy) != 0 {
        toy.call("_show_on", &[]);
        return;
    }
    material(toy, "_cap", if on { 2 } else { 1 }, 0.);
    material(toy, "_bulb", 1, if on { 2.5 } else { 0. });
    for (key, field, value) in [
        ("_light", "visible", on),
        ("_jets", "emitting", on),
        ("_water", "visible", true),
    ] {
        if let Some(mut node) = obj(toy, key) {
            node.set(field, &value.to_variant());
        }
    }
}
fn links(toys: &mut Obj, toy: &mut Obj) {
    if TOY.own(toy) & 64 != 0 {
        toy.call("_flip_links", &[]);
        return;
    }
    let mut on = !flag(toy, "on");
    let link = toy.get("link_fn").to::<Callable>();
    if link.is_valid() {
        for (i, id) in toy
            .get("links")
            .to::<PackedInt32Array>()
            .as_slice()
            .iter()
            .enumerate()
        {
            let result =
                if link.method_name().is_some_and(|m| m == "_flip") && TOYS.own(toys) & 16 == 0 {
                    lookup(toys, i64::from(*id))
                        .map(|mut target| {
                            if !TOY.extends(&target) || TOY.own(&target) & 512 != 0 {
                                return target.call("flip", &[]);
                            }
                            let next = !flag(&target, "on");
                            set_on(&mut target, next);
                            bump(&mut target);
                            next.to_variant()
                        })
                        .unwrap_or_default()
                } else {
                    link.call(vslice![*id])
                };
            if i == 0
                && let Ok(value) = result.try_to::<bool>()
            {
                on = value;
            }
        }
    }
    set_on(toy, on);
}
fn nudge(toy: &mut Obj, point: Vector3, velocity: Vector3, kind: &str) {
    if TOY.own(toy) & 16 != 0 {
        toy.call("_nudge", vslice![point, velocity]);
        return;
    }
    let node = toy.clone().cast::<Node3D>();
    let arm = point - node.get_global_transform() * toy.get("_pivot").to::<Vector3>();
    let spin = arm.cross(velocity) / arm.length_squared().max(0.04);
    let axes = match kind {
        "swing" => Vector3::RIGHT,
        "seesaw" => Vector3::BACK,
        _ => Vector3::new(1., 0., 1.),
    };
    let next = toy.get("_spin").to::<Vector3>() + (node.get_global_basis().inverse() * spin) * axes;
    toy.set("_spin", &next.to_variant());
}
fn drive(toys: &mut Obj, toy: &mut Obj, eye: Vector3, aim: Vector3) -> bool {
    let hooks = TOY.own(toy);
    if !TOY.extends(toy) || hooks & 4 != 0 {
        return toy.call("use", vslice![eye, aim]).booleanize();
    }
    if !flag(toy, "authoritative") || !usable(toy) {
        return false;
    }
    let node = toy.clone().cast::<Node3D>();
    let mut flat = Vector3::new(aim.x, 0., aim.z);
    flat = if flat.length_squared() > 0.0001 {
        flat.normalized_or_zero()
    } else {
        -node.get_global_basis().col_c()
    };
    let def = toy.get("def").to::<VarDictionary>();
    let speed = def.get("kick").map_or(0., |v| crate::game_frame::float(&v)) as f32;
    let kind = toy.get("kind").to_string();
    let size = toy.get("_size").to::<Vector3>();
    match kind.as_str() {
        "ball" | "pin" | "barrel" | "tyre" => {
            let Ok(mut body) = toy.get("body").try_to::<Gd<RigidBody3D>>() else {
                return false;
            };
            let mass = def.get("mass").map_or(1., |v| crate::game_frame::float(&v));
            let lift = if kind == "ball" && mass < 3. {
                speed * 0.35
            } else {
                0.
            };
            let at = if kind == "pin" {
                Vector3::UP * size.y * 0.3
            } else {
                Vector3::ZERO
            };
            if hooks & 8 != 0 {
                toy.call("_wake", &[]);
            } else if body.is_sleeping() {
                body.set_sleeping(false);
            }
            let impulse = (flat * speed + Vector3::UP * lift) * body.get_mass();
            body.apply_impulse_ex(impulse).position(at).done();
        }
        "swing" | "bag" | "seesaw" | "spinner" => {
            let Some(body) = obj(toy, "body").and_then(|v| v.try_cast::<Node3D>().ok()) else {
                return false;
            };
            if kind == "seesaw" {
                let frame = body.get_global_transform();
                let side = if (frame.affine_inverse() * eye).x < 0. {
                    -1.
                } else {
                    1.
                };
                nudge(
                    toy,
                    frame * (Vector3::RIGHT * side * size.x * 0.45),
                    Vector3::DOWN * speed,
                    &kind,
                );
            } else if kind == "spinner" {
                let mut arm = eye - body.get_global_position();
                arm.y = 0.;
                let tangent = if arm.length() > 0.01 {
                    Vector3::UP.cross(arm.normalized_or_zero())
                } else {
                    flat
                };
                let rim = if tangent.dot(flat) < 0. {
                    -speed
                } else {
                    speed
                };
                if hooks & 32 != 0 {
                    toy.call("_spin_by", vslice![rim]);
                } else {
                    let mut spin = toy.get("_spin").to::<Vector3>();
                    spin.y = (spin.y + rim / (size.x * 0.5).max(0.1)).clamp(-4., 4.);
                    toy.set("_spin", &spin.to_variant());
                }
            } else {
                nudge(toy, body.get_global_position(), flat * speed, &kind);
            }
        }
        "switch" => links(toys, toy),
        "lamp" | "fountain" => {
            let on = !flag(toy, "on");
            set_on(toy, on);
        }
        "horn" | "bell" => {}
        _ => return false,
    }
    bump(toy);
    true
}
pub(super) fn play(toys: &mut Obj, index: i64, eye: Vector3, aim: Vector3) -> bool {
    if !TOYS.extends(toys) || TOYS.own(toys) & 8 != 0 {
        return toys.call("use", vslice![index, eye, aim]).booleanize();
    }
    if !flag(toys, "authoritative") || !obj(toys, "rules").is_some_and(|r| flag(&r, "enabled")) {
        return false;
    }
    let Some(mut toy) = lookup(toys, index) else {
        return false;
    };
    if drive(toys, &mut toy, eye, aim) {
        toy.set("touched_at", &toys.get("_now"));
        toys.emit_signal("used", vslice![index]);
        return true;
    }
    false
}
