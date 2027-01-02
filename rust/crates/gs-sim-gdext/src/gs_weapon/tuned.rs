//! The GSWeaponNativeWorld rows that moved since the last turn, and its rebuilt slots.

use godot::builtin::{AnyArray, AnyDictionary, VariantType};
use godot::prelude::*;

const HELD: usize = 14;

fn int(v: &Variant) -> i64 {
    match v.get_type() {
        VariantType::INT => v.to::<i64>(),
        VariantType::FLOAT => v.to::<f64>() as i64,
        VariantType::BOOL => i64::from(v.to::<bool>()),
        _ => 0,
    }
}

fn object(v: Variant) -> Option<Gd<Object>> {
    v.try_to::<Gd<Object>>().ok()
}

fn len(of: &Gd<Object>, name: &str) -> usize {
    of.get(name).try_to::<AnyArray>().map_or(0, |a| a.len())
}

fn say(host: &mut Gd<Object>, text: &str) {
    host.call("_say_once", &[GString::from(text).to_variant()]);
}

fn spread_row(arsenal: &Gd<Object>) -> PackedFloat64Array {
    let Some(mut r) = object(arsenal.get("spread_rules")) else {
        return PackedFloat64Array::new();
    };
    let enabled = if r.get("enabled").booleanize() {
        1.0
    } else {
        0.0
    };
    let f = |r: &Gd<Object>, n: &str| {
        r.get(n)
            .try_to_relaxed::<f64>()
            .unwrap_or(int(&r.get(n)) as f64)
    };
    let mut row = vec![enabled];
    for n in [
        "scale",
        "mult_hip",
        "mult_aim",
        "mult_stand",
        "mult_walk",
        "mult_run",
        "mult_air",
        "mult_sprint",
        "mult_slide",
        "mult_crouch",
        "walk_speed",
        "run_speed",
    ] {
        row.push(f(&r, n));
    }
    static SPREAD: crate::stock::Stock =
        crate::stock::Stock::new("gs_weapon_spread_rules.gd", &["recovery_per_tick"]);
    let rate = int(&arsenal.get("tick_rate")).max(1) as f64;
    let recovery = f(&r, "recovery");
    if SPREAD.own(&r) != 0 {
        row.push(
            r.call("recovery_per_tick", &[arsenal.get("tick_rate")])
                .to(),
        );
    } else {
        row.push(if recovery > 0.0 {
            recovery / rate
        } else {
            1000.0
        })
    }
    row.push(f(&r, "max_spread"));
    PackedFloat64Array::from(&row[..])
}

pub(super) fn same_rules(host: &Gd<Object>, arsenal: &Gd<Object>) -> bool {
    int(&arsenal.get("tick_rate")) == int(&host.get("_rate"))
        && arsenal.get("crosshair_cone").booleanize() == host.get("_cone").booleanize()
        && host
            .get("_spread")
            .try_to::<PackedFloat64Array>()
            .is_ok_and(|s| s == spread_row(arsenal))
}

pub(super) fn send_spread(host: &mut Gd<Object>, arsenal: &Gd<Object>) {
    let rate = arsenal.get("tick_rate");
    let cone = arsenal.get("crosshair_cone");
    let spread = spread_row(arsenal).to_variant();
    host.set("_rate", &rate);
    host.set("_cone", &cone);
    host.set("_spread", &spread);
    let Some(mut world) = object(host.get("world")) else {
        return;
    };
    #[cfg(feature = "world")]
    let ok = if let Ok(mut native) = world.clone().try_cast::<crate::world::GSSimWorld>() {
        native
            .bind_mut()
            .set_spread(spread.to(), cone.to(), rate.to())
    } else {
        world.call("set_spread", &[spread, cone, rate]).booleanize()
    };
    #[cfg(not(feature = "world"))]
    let ok = world.call("set_spread", &[spread, cone, rate]).booleanize();
    if !ok {
        say(host, "gs-sim did not take the spread rules");
    }
}

fn send_types(host: &mut Gd<Object>, defs: &mut Gd<Object>) {
    let count = len(defs, "types") as i64;
    if int(&host.get("_types_sent")) == count {
        return;
    }
    host.set("_types_sent", &count.to_variant());
    let Some(mut world) = object(host.get("world")) else {
        return;
    };
    let rows = super::definitions::type_rows(defs).to_variant();
    let groups = host.get("hit_groups");
    #[cfg(feature = "world")]
    let ok = if let Ok(mut native) = world.clone().try_cast::<crate::world::GSSimWorld>() {
        native.bind_mut().set_damage_types(rows.to(), groups.to())
    } else {
        world.call("set_damage_types", &[rows, groups]).booleanize()
    };
    #[cfg(not(feature = "world"))]
    let ok = world.call("set_damage_types", &[rows, groups]).booleanize();
    if !ok {
        say(host, "gs-sim did not take the damage types");
    }
}

/// The def's own revision and its ballistics' accuracy revision.
fn stamp(def: &Variant) -> i64 {
    let Some(def) = object(def.clone()) else {
        return 0;
    };
    let tuned = object(def.get("tuning"))
        .and_then(|b| b.get("accuracy_revision").try_to::<PackedInt64Array>().ok())
        .and_then(|a| a.get(0))
        .unwrap_or(0);
    int(&def.get("revision")) + tuned
}

fn take_rows(host: &mut Gd<Object>, fresh: &Array<VarDictionary>) -> bool {
    let Some(mut world) = object(host.get("world")) else {
        return false;
    };
    let sent = len(host, "_sent") as i64;
    if sent == 0 {
        #[cfg(feature = "world")]
        let ok = if let Ok(mut native) = world.clone().try_cast::<crate::world::GSSimWorld>() {
            native.bind_mut().set_weapons(fresh.to_variant().to())
        } else {
            world.call("set_weapons", vslice![*fresh]).booleanize()
        };
        #[cfg(not(feature = "world"))]
        let ok = world.call("set_weapons", vslice![fresh]).booleanize();
        if ok {
            return true;
        }
        say(
            host,
            &format!("gs-sim did not take the first {} weapon rows", fresh.len()),
        );
        return false;
    }
    // No rows adds nothing and answers the next number.
    let none = Array::<VarDictionary>::new();
    let mut append = |rows: &Array<VarDictionary>| {
        #[cfg(feature = "world")]
        if let Ok(mut native) = world.clone().try_cast::<crate::world::GSSimWorld>() {
            return native.bind_mut().append_weapons(rows.to_variant().to());
        }
        int(&world.call("append_weapons", vslice![*rows]))
    };
    let next = append(&none);
    if next == sent && append(fresh) == next {
        return true;
    }
    say(
        host,
        &format!(
            "gs-sim did not take {} weapon rows (next number {next}, {sent} expected)",
            fresh.len()
        ),
    );
    false
}

/// Sends the weapons met since the last time; the numbers already given stay.
pub(super) fn send_defs(host: &mut Gd<Object>, arsenal: &Gd<Object>) -> bool {
    let Some(mut defs) = object(host.get("defs")) else {
        return false;
    };
    let Ok(all) = defs.get("defs").try_to::<AnyArray>() else {
        return false;
    };
    let sent = len(host, "_sent");
    if sent == all.len() {
        return true;
    }
    let mut fresh = Array::<VarDictionary>::new();
    for i in sent..all.len() {
        let row = super::definitions::row_of(&mut defs, &all.at(i).to(), arsenal).to_variant();
        fresh.push(&row.try_to::<VarDictionary>().unwrap_or_default());
    }
    send_types(host, &mut defs);
    if !take_rows(host, &fresh) {
        return false;
    }
    let kept = host.get("_sent");
    let mut stamps = host
        .get("_stamps")
        .try_to::<PackedInt64Array>()
        .unwrap_or_default();
    for (k, row) in fresh.iter_shared().enumerate() {
        stamps.push(stamp(&all.at(sent + k)));
        kept.call("append", &[row.to_variant()]);
    }
    host.set("_stamps", &stamps.to_variant());
    true
}

/// A tuning field moved somewhere. Only a weapon whose own numbers did is worked out again, and only a row that came
/// out different is sent.
pub(super) fn resend_tuned(host: &mut Gd<Object>) {
    let Some(arsenal) = host
        .get("_arsenals")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|a| {
            a.iter_shared()
                .find_map(|(_, v)| object(v).filter(|o| o.is_instance_valid()))
        })
    else {
        return;
    };
    if !same_rules(host, &arsenal) {
        send_spread(host, &arsenal);
    }
    let (Some(mut defs), Some(mut world)) = (object(host.get("defs")), object(host.get("world")))
    else {
        return;
    };
    let Ok(all) = defs.get("defs").try_to::<AnyArray>() else {
        return;
    };
    let mut stamps = host
        .get("_stamps")
        .try_to::<PackedInt64Array>()
        .unwrap_or_default();
    let kept = host.get("_sent");
    let sent = len(host, "_sent").min(stamps.len()).min(all.len());
    let mut moved = false;
    for i in 0..sent {
        let def = all.at(i);
        let now = stamp(&def);
        if stamps.get(i) == Some(now) {
            continue;
        }
        stamps[i] = now;
        moved = true;
        let row = super::definitions::row_of(&mut defs, &def.to(), &arsenal).to_variant();
        let index = (i as i64).to_variant();
        if row == kept.call("get", std::slice::from_ref(&index)) {
            continue;
        }
        send_types(host, &mut defs);
        #[cfg(feature = "world")]
        let ok = if let Ok(mut native) = world.clone().try_cast::<crate::world::GSSimWorld>() {
            native.bind_mut().replace_weapon(i as i64, row.to())
        } else {
            world
                .call("replace_weapon", vslice![index, row])
                .booleanize()
        };
        #[cfg(not(feature = "world"))]
        let ok = world
            .call("replace_weapon", vslice![index, row])
            .booleanize();
        if ok {
            kept.call("set", &[index, row]);
        } else {
            let id = object(def).map_or_else(String::new, |d| d.get("id").to_string());
            say(
                host,
                &format!("gs-sim did not take the new numbers of {id}"),
            );
        }
    }
    if moved {
        host.set("_stamps", &stamps.to_variant());
    }
}

/// Lays the weapons of `arsenal` out as `held` (14 each) say; false when the catalogue cannot make one. The world
/// fills in their numbers.
pub(crate) fn rebuild(host: &Gd<Object>, held: &[f64], arsenal: &mut Gd<Object>) -> bool {
    let Some(defs) = object(host.get("defs")) else {
        return false;
    };
    let Ok(all) = defs.get("defs").try_to::<AnyArray>() else {
        return false;
    };
    let pieces = |v: Variant| -> Vec<Gd<Object>> {
        v.try_to::<AnyArray>().map_or_else(
            |_| Vec::new(),
            |a| a.iter_shared().filter_map(object).collect(),
        )
    };
    let mut spare: Vec<Gd<Object>> = Vec::new();
    if let Ok(slots) = arsenal.get("_slots").try_to::<AnyDictionary>() {
        spare.extend(slots.iter_shared().filter_map(|(_, v)| object(v)));
    }
    if let Ok(shelf) = arsenal.get("_shelf").try_to::<AnyDictionary>() {
        for (_, list) in shelf.iter_shared() {
            spare.extend(pieces(list));
        }
    }
    let mut slots = VarDictionary::new();
    let mut shelf = VarDictionary::new();
    for row in held.as_chunks::<HELD>().0 {
        let index = row[2] as usize;
        if index >= all.len() {
            return false;
        }
        let def = all.at(index);
        let piece = match spare.iter().position(|s| s.get("def") == def) {
            Some(at) => spare.remove(at),
            None => {
                let Some(def_object) = object(def.clone()) else {
                    return false;
                };
                if object(arsenal.get("catalogue")).is_none() {
                    return false;
                }
                let made = super::inventory::instantiate(
                    arsenal,
                    &def_object.get("id").to(),
                    &def_object,
                    None,
                );
                if !made.get("ok").booleanize() {
                    return false;
                }
                let Some(mut piece) = object(arsenal.get("_slot_type"))
                    .and_then(|mut class| object(class.call("new", &[])))
                else {
                    return false;
                };
                piece.set("def", &def);
                piece.set("behaviour", &made.get("_value"));
                piece.set("magazine", &def_object.get("magazine"));
                piece.set("revision_box", &arsenal.get("_revision_box"));
                piece
            }
        };
        let number = (row[0] as i64).to_variant();
        if row[1] == 0.0 {
            slots.set(&number, &piece);
        } else {
            let mut list = shelf
                .get(&number)
                .and_then(|v| v.try_to::<VarArray>().ok())
                .unwrap_or_default();
            list.push(&piece.to_variant());
            shelf.set(&number, &list);
        }
    }
    arsenal.set("_slots", &slots.to_variant());
    arsenal.set("_shelf", &shelf.to_variant());
    super::lanes::bump(arsenal.get("_revision_box").to());
    arsenal.emit_signal("held_changed", &[]);
    true
}
