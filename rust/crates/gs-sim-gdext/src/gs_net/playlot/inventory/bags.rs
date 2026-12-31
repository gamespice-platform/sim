//! Playlot's server-owned backpack and the local manager's signal wiring.
use super::{GSSimPlaylotInventory, Obj, Stock, flag, obj};
use crate::{gs_net::moderation, inventory_runtime};
use godot::classes::{Node, Script};
use godot::prelude::*;
static BAGS: Stock = Stock::new(
    "playlot_inventory.gd",
    &[
        "for_player",
        "forget",
        "carries",
        "take",
        "give",
        "may_give",
        "has_bag",
    ],
);
static CLIENT: Stock = Stock::new(
    "playlot_inventory_net.gd",
    &["local_manager", "_on_bag_changed"],
);

pub(super) fn player(bags: &mut Obj, key: &StringName) -> Option<Obj> {
    if !BAGS.extends(bags) || BAGS.own(bags) & 1 != 0 {
        return bags.call("for_player", vslice![key]).try_to().ok();
    }
    let mut managers = bags.get("_managers").to::<VarDictionary>();
    if let Some(m) = managers.get(key) {
        return m.try_to().ok();
    }
    let mut script =
        try_load::<Script>("res://addons/gs_inventory/runtime/gs_inv_manager.gd").ok()?;
    let mut manager = script.call("new", &[]).try_to::<Gd<Node>>().ok()?;
    let authority = flag(bags, "authoritative");
    manager.set_name(&format!("Inv_{key}"));
    manager.set("catalogue", &bags.get("catalogue"));
    manager.set("authoritative", &authority.to_variant());
    manager.set("register_as_service", &false.to_variant());
    let rate = if authority {
        godot::tools::try_load::<Script>("res://game/playlot_inventory.gd")
            .ok()?
            .get_script_constant_map()
            .get("OPS_PER_SECOND")?
    } else {
        0i64.to_variant()
    };
    manager.set("ops_per_second", &rate);
    let mut exempt = manager.get("unlimited_actors").to::<Array<StringName>>();
    exempt.push(&StringName::from("server"));
    bags.clone().try_cast::<Node>().ok()?.add_child(&manager);
    let result = manager.call("setup", vslice![varray![StringName::from("pg_backpack")]]);
    if !result.try_to::<Obj>().is_ok_and(|v| flag(&v, "ok")) {
        godot_warn!("An inventory could not be made for {}", key);
    }
    let owner = bags.clone();
    let id = key.clone();
    manager.connect(
        "applied",
        &Callable::from_fn("bag_changed", move |_| {
            if owner.is_instance_valid() {
                owner.clone().emit_signal("changed", vslice![id]);
            }
            Ok(Variant::nil())
        }),
    );
    managers.set(key, &manager);
    Some(manager.upcast())
}

pub(super) fn forget(bags: &mut Obj, key: &StringName) {
    if !BAGS.extends(bags) || BAGS.own(bags) & 2 != 0 {
        bags.call("forget", vslice![key]);
        return;
    }
    if let Some(value) = bags.get("_managers").to::<VarDictionary>().remove(key)
        && let Ok(mut manager) = value.try_to::<Gd<Node>>()
    {
        manager.queue_free();
    }
}

pub(in crate::gs_net::playlot) fn carries(
    bags: &mut Obj,
    key: &StringName,
    item: &StringName,
) -> i64 {
    if !BAGS.extends(bags) || BAGS.own(bags) & 4 != 0 {
        return bags.call("carries", vslice![key, item]).to();
    }
    bags.get("_managers")
        .to::<VarDictionary>()
        .get(key)
        .and_then(|v| v.try_to::<Obj>().ok())
        .map_or(0, |m| inventory_runtime::count_of(&m, item))
}
pub(super) fn operation(row: &VarDictionary) -> Option<Obj> {
    let mut class = try_load::<Script>("res://addons/gs_inventory/core/gs_inv_op.gd").ok()?;
    let mut op = class.call("new", &[]).try_to::<Obj>().ok()?;
    for (field, name) in [
        ("from_container", "from"),
        ("to_container", "to"),
        ("item", "item"),
    ] {
        if let Some(value) = row.get(name) {
            op.set(field, &StringName::from(&value.stringify()).to_variant());
        }
    }
    for field in ["kind", "from_uid", "to_uid", "count"] {
        if let Some(value) = row.get(field) {
            op.set(field, &value.to::<i64>().to_variant());
        }
    }
    if let Some(value) = row
        .get("cell")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .filter(|a| a.len() >= 2)
    {
        op.set(
            "to_cell",
            &Vector2i::new(
                value.at(0).to::<i64>() as i32,
                value.at(1).to::<i64>() as i32,
            )
            .to_variant(),
        );
    }
    if let Some(rotated) = row.get("rotated") {
        op.set("to_rotated", &rotated.booleanize().to_variant());
    }
    if let Some(state) = row
        .get("state")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        op.set("state", &state.duplicate_deep().to_variant());
    }
    Some(op)
}

pub(in crate::gs_net::playlot) fn take(
    bags: &mut Obj,
    key: &StringName,
    item: &StringName,
) -> Variant {
    if !BAGS.extends(bags) || BAGS.own(bags) & 8 != 0 {
        return bags.call("take", vslice![key, item]);
    }
    let Some(mut manager) = player(bags, key) else {
        return Variant::nil();
    };
    let backpack = StringName::from("pg_backpack");
    let row = obj(&manager, "doc")
        .and_then(|doc| doc.get("containers").to::<VarDictionary>().get(&backpack))
        .and_then(|v| v.try_to::<Obj>().ok());
    let Some(bag) = row else {
        return moderation::fail("state", "no backpack", "").to_variant();
    };
    for (uid, entry) in bag.get("entries").to::<VarDictionary>().iter_shared() {
        if entry
            .to::<VarDictionary>()
            .get("item")
            .is_some_and(|v| StringName::from(&v.stringify()) == *item)
        {
            let Some(op) =
                operation(&vdict! {"kind"=>5i64,"from"=>backpack,"from_uid"=>uid,"count"=>1i64})
            else {
                return Variant::nil();
            };
            return manager.call("apply", vslice![op, StringName::from("server")]);
        }
    }
    moderation::fail("state", &format!("you are not carrying a {item}"), "").to_variant()
}

pub(super) fn give(bags: &mut Obj, key: &StringName, item: &StringName, check: bool) -> Variant {
    let bit = if check { 32 } else { 16 };
    if !BAGS.extends(bags) || BAGS.own(bags) & bit != 0 {
        return bags.call(if check { "may_give" } else { "give" }, vslice![key, item]);
    }
    let Some(mut manager) = player(bags, key) else {
        return Variant::nil();
    };
    let Some(op) = operation(
        &vdict! {"kind"=>7i64,"item"=>item,"count"=>1i64,"cell"=>varray![-1i64,-1i64],"to"=>"pg_backpack"},
    ) else {
        return Variant::nil();
    };
    if check {
        manager.call("validate", vslice![op])
    } else {
        manager.call("apply", vslice![op, StringName::from("server")])
    }
}

pub(super) fn local(inventory: &mut Obj) -> Option<Obj> {
    if CLIENT.own(inventory) & 1 != 0 {
        return inventory.call("local_manager", &[]).try_to().ok();
    }
    let key = inventory.get("_bag_key").to::<StringName>();
    if flag(inventory, "is_server") || key.is_empty() {
        return None;
    }
    let mut bags = obj(inventory, "inventory")?;
    let fresh = !bags
        .get("_managers")
        .to::<VarDictionary>()
        .contains_key(&key);
    let mut m = player(&mut bags, &key)?;
    if fresh {
        m.set("send_fn", &inventory.callable("_on_predicted").to_variant());
        let owner = inventory.clone();
        let callback = Callable::from_fn("inventory_changed", move |_| {
            if owner.is_instance_valid() {
                owner.clone().emit_signal("changed", &[]);
            }
            Ok(Variant::nil())
        });
        m.connect("applied", &callback);
        m.connect("reloaded", &callback);
    }
    Some(m)
}

#[godot_api(secondary)]
impl GSSimPlaylotInventory {
    #[func(gd_self)]
    fn local_manager(this: Gd<Self>) -> Option<Obj> {
        local(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _on_bag_changed(this: Gd<Self>, key: StringName) {
        let inventory = this.upcast::<Object>();
        if !flag(&inventory, "_applying_client") {
            inventory
                .get("_dirty")
                .to::<VarDictionary>()
                .set(&key, true);
        }
    }
}
