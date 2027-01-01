//! The number-key assignments belong to one client. A moved weapon
//! keeps its actual arsenal slot on the wire.
use super::{GSSimZzInventoryPreviewNode, Obj, dict, obj};
use godot::classes::ConfigFile;
use godot::prelude::*;

fn persist(items: &Obj) {
    let mut f = ConfigFile::new_gd();
    for (slot, id) in dict(items, "assigned").iter_shared() {
        f.set_value("slots", &id.stringify(), &slot);
    }
    for (id, key) in dict(items, "moved").iter_shared() {
        f.set_value("weapons", &id.stringify(), &key);
    }
    f.save("user://zz_item_slots.cfg");
}

fn assign(items: &Obj, id: &StringName, key: i64) {
    let assigned = dict(items, "assigned");
    if let Some(old) = assigned.iter_shared().find_map(|(slot, item)| {
        (item.try_to_relaxed::<StringName>().ok().as_ref() == Some(id)).then_some(slot)
    }) {
        assigned.to_variant().call("erase", vslice![old]);
    }
    if (5..=9).contains(&key) {
        assigned.to_variant().call("set", vslice![key, *id]);
    }
    persist(items);
}

fn key(slot: i64) -> i64 {
    match slot {
        4 => 3,
        5 => 4,
        n => n,
    }
}

fn put(moved: &Variant, id: &StringName, slot: i64, native: i64) {
    if slot == native {
        moved.call("erase", vslice![*id]);
    } else {
        moved.call("set", vslice![*id, slot]);
    }
}

fn move_weapon(items: &Obj, id: &StringName, to: i64, arsenal: &Obj) {
    if !(1..=4).contains(&to) {
        return;
    }
    let moved = dict(items, "moved");
    let mut from = 0;
    let mut native = 0;
    let mut there = Vec::new();
    crate::gs_weapon::carry::visit(arsenal, |slot, weapon| {
        let key = key(slot);
        let weapon = crate::gs_weapon::inventory::slot_id(&weapon);
        let actual = moved.get(&weapon.to_variant()).map_or(key, |v| v.to());
        if weapon == *id {
            from = actual;
            native = key;
        } else if actual == to {
            there.push((weapon, key));
        }
    });
    if from == 0 || from == to {
        return;
    }
    let moved = moved.to_variant();
    put(&moved, id, to, native);
    if let [(other, key)] = there.as_slice() {
        put(&moved, other, from, *key);
    }
    persist(items);
}

#[godot_api(secondary)]
impl GSSimZzInventoryPreviewNode {
    #[func]
    fn assign_item(id: StringName, key: i64, client: Obj) {
        let Some(items) = obj(&client, "_items") else {
            return;
        };
        if matches!(id.to_string().as_str(), "medkit" | "pills") {
            assign(&items, &id, key);
        } else if let Some(arsenal) = obj(&client, "weapons").and_then(|rig| obj(&rig, "arsenal")) {
            move_weapon(&items, &id, key, &arsenal);
        }
    }
    #[func]
    fn assign_key(items: Obj, id: StringName, key: i64) {
        assign(&items, &id, key)
    }
    #[func]
    fn move_key(items: Obj, id: StringName, key: i64, arsenal: Option<Obj>) {
        if let Some(arsenal) = arsenal {
            move_weapon(&items, &id, key, &arsenal)
        }
    }
}
