//! The rest of `GSWeaponNativeWorld`: what a tuning edit or a new weapon sends the world (`_resend_tuned`,
//! `_send_defs`, `_send_spread`) and the slots a turn's moved weapons are rebuilt into (`_rebuild`). Aiming on a
//! client in the server's process scales a tuning field and puts it back every tick. `defs.row_of` stays the script's:
//! it asks the weapon's behaviour and calls the game's `extend` hook.

use godot::builtin::{AnyArray, AnyDictionary, VariantType};
use godot::classes::ResourceLoader;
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
    let f = |r: &Gd<Object>, n: &str| r.get(n).try_to::<f64>().unwrap_or(int(&r.get(n)) as f64);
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
    let recovery = r.call("recovery_per_tick", &[arsenal.get("tick_rate")]);
    row.push(recovery.try_to::<f64>().unwrap_or(0.0));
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
    if !world.call("set_spread", &[spread, cone, rate]).booleanize() {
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
    let rows = defs.call("type_rows", &[]);
    if !world
        .call("set_damage_types", &[rows, host.get("hit_groups")])
        .booleanize()
    {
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
        if world
            .call("set_weapons", &[fresh.to_variant()])
            .booleanize()
        {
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
    let next = int(&world.call("append_weapons", &[none.to_variant()]));
    if next == sent && int(&world.call("append_weapons", &[fresh.to_variant()])) == next {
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
        let row = defs.call("row_of", &[all.at(i), arsenal.to_variant()]);
        fresh.push(&row.try_to::<VarDictionary>().unwrap_or_default());
    }
    send_types(host, &mut defs);
    if !take_rows(host, &fresh) {
        return false;
    }
    let mut kept = host.get("_sent");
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
    let mut kept = host.get("_sent");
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
        let row = defs.call("row_of", &[def.clone(), arsenal.to_variant()]);
        let index = (i as i64).to_variant();
        if row == kept.call("get", std::slice::from_ref(&index)) {
            continue;
        }
        send_types(host, &mut defs);
        if world
            .call("replace_weapon", &[index.clone(), row.clone()])
            .booleanize()
        {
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
    let mut maker: Option<Gd<Object>> = None;
    for row in held.chunks_exact(HELD) {
        let index = row[2] as usize;
        if index >= all.len() {
            return false;
        }
        let def = all.at(index);
        let piece = match spare.iter().position(|s| s.get("def") == def) {
            Some(at) => spare.remove(at),
            None => {
                let (Some(mut catalogue), Some(def_object)) =
                    (object(arsenal.get("catalogue")), object(def.clone()))
                else {
                    return false;
                };
                let made = catalogue.call(
                    "instantiate",
                    &[def_object.get("id"), arsenal.to_variant(), def.clone()],
                );
                let Some(made) = object(made).filter(|m| m.get("ok").booleanize()) else {
                    return false;
                };
                if maker.is_none() {
                    maker = ResourceLoader::singleton()
                        .load("res://addons/gs_weapon/core/gs_weapon_slot.gd")
                        .map(|s| s.upcast::<Object>());
                }
                let Some(piece) = maker
                    .as_mut()
                    .and_then(|m| object(m.call("make", &[def, made.get("value")])))
                else {
                    return false;
                };
                let mut piece = piece;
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
    arsenal.call("_bump_revision", &[]);
    true
}
