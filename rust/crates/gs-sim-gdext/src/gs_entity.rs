//! Shared entity indexes. A close removes all three keys before it emits;
//! the handle still has its node when listeners receive it.
use crate::any_dict::AnySet as _;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::Node;
use godot::prelude::*;

type Obj = Gd<Object>;
const STRIDE: i64 = 1_000_000_000_000;
static TABLE: Stock = Stock::new(
    "gs_entity_table.gd",
    &["open", "close", "id_for_node", "key_for_id", "id_for_key"],
);

fn map(table: &Obj, field: &str) -> AnyDictionary {
    table.get(field).to()
}
fn handle(table: &Obj, id: i64) -> Option<Obj> {
    map(table, "_by_id").get(id)?.try_to().ok()
}

fn insert(
    table: &mut Obj,
    kind: i64,
    node: &Obj,
    owner: &StringName,
    key: &StringName,
    now: f64,
    limit: i64,
) -> Option<Obj> {
    if kind <= 0 || kind > limit || kind > 9_223_371 || !node.is_instance_valid() {
        return None;
    }
    let instance = node.instance_id().to_i64();
    let mut nodes = map(table, "_by_instance");
    let mut keys = map(table, "_by_key");
    if nodes.contains_key(instance) || (!key.is_empty() && keys.contains_key(key)) {
        return None;
    }
    let mut serials = map(table, "_next_serial");
    let serial = serials.get(kind).map_or(1, |v| v.to::<i64>());
    if serial <= 0 || serial >= STRIDE || serial > table.get("serial_limit").to::<i64>() {
        return None;
    }
    let id = kind * STRIDE + serial;
    let mut class = crate::zz_tick::global("GSEntityHandle")?;
    let mut handle = class.call("new", &[]).try_to::<Obj>().ok()?;
    handle.set("id", &id.to_variant());
    handle.set("kind", &kind.to_variant());
    handle.set("node", &node.to_variant());
    handle.set("instance_id", &instance.to_variant());
    handle.set("owner_id", &owner.to_variant());
    handle.set("key", &key.to_variant());
    handle.set("spawned_at", &now.to_variant());
    handle.set("alive", &true.to_variant());
    serials.set(kind, serial + 1);
    map(table, "_by_id").set(id, &handle);
    nodes.set(instance, id);
    if !key.is_empty() {
        keys.set(key, id);
    }
    let opened_total = (table.get("_opened_total").to::<i64>() + 1).to_variant();
    table.set(
        "_opened_total",
        &opened_total,
    );
    table.emit_signal("opened", vslice![handle]);
    Some(handle)
}

pub(crate) fn open_npc(table: &mut Obj, node: &Obj, now: f64) -> Option<i64> {
    let empty = StringName::default();
    let handle = if !TABLE.extends(table) || TABLE.own(table) & 1 != 0 {
        let result = table
            .call("open", vslice![2i64, *node, empty, empty, now])
            .try_to::<Obj>()
            .ok()?;
        if !result.get("ok").booleanize() {
            return None;
        }
        result.get("value").try_to::<Obj>().ok()?
    } else {
        insert(table, 2, node, &empty, &empty, now, 8)?
    };
    handle.get("id").try_to().ok()
}

fn detach(table: &mut Obj, id: i64, reason: &StringName) -> Option<Obj> {
    let mut handle = handle(table, id)?;
    handle.set("alive", &false.to_variant());
    map(table, "_by_id").remove(id);
    map(table, "_by_instance").remove(&handle.get("instance_id"));
    let key = handle.get("key").to::<StringName>();
    if !key.is_empty() {
        map(table, "_by_key").remove(&key);
    }
    table.emit_signal("closed", vslice![handle, *reason]);
    Some(handle)
}

pub(crate) fn close(table: &mut Obj, id: i64, reason: StringName) {
    if !TABLE.extends(table) || TABLE.own(table) & 2 != 0 {
        table.call("close", vslice![id, reason]);
    } else {
        detach(table, id, &reason);
    }
}

pub(crate) fn id_for_node(table: &mut Obj, node: &Obj) -> i64 {
    if !TABLE.extends(table) || TABLE.own(table) & 4 != 0 {
        return table.call("id_for_node", vslice![*node]).to();
    }
    map(table, "_by_instance")
        .get(node.instance_id().to_i64())
        .map_or(0, |v| v.to())
}

pub(crate) fn id_for_key(table: &mut Obj, key: &StringName) -> i64 {
    if !TABLE.extends(table) || TABLE.own(table) & 16 != 0 {
        return table.call("id_for_key", vslice![*key]).to();
    }
    map(table, "_by_key").get(key).map_or(0, |v| v.to())
}

pub(crate) fn key_for_id(table: &mut Obj, id: i64) -> StringName {
    if !TABLE.extends(table) || TABLE.own(table) & 8 != 0 {
        return table.call("key_for_id", vslice![id]).to();
    }
    handle(table, id).map_or_else(StringName::default, |h| h.get("key").to())
}

#[derive(GodotClass)]
#[class(base=RefCounted,no_init)]
pub struct GSSimEntityTable {}

#[godot_api]
impl GSSimEntityTable {
    #[func]
    fn open(
        mut table: Obj,
        kind: i64,
        node: Option<Gd<Node>>,
        owner: StringName,
        key: StringName,
        now: f64,
        limit: i64,
    ) -> Option<Obj> {
        crate::calls::hit("GSSimEntityTable.open");
        insert(&mut table, kind, &node?.upcast(), &owner, &key, now, limit)
    }
    #[func]
    fn close(mut table: Obj, id: i64, reason: StringName) -> Option<Obj> {
        crate::calls::hit("GSSimEntityTable.close");
        detach(&mut table, id, &reason)
    }
    #[func]
    fn id_for_node(table: Obj, node: Option<Gd<Node>>) -> i64 {
        crate::calls::hit("GSSimEntityTable.id_for_node");
        node.and_then(|node| map(&table, "_by_instance").get(node.instance_id().to_i64()))
            .map_or(0, |v| v.to())
    }
    #[func]
    fn id_for_key(table: Obj, key: StringName) -> i64 {
        crate::calls::hit("GSSimEntityTable.id_for_key");
        map(&table, "_by_key").get(&key).map_or(0, |v| v.to())
    }
    #[func]
    fn key_for_id(table: Obj, id: i64) -> StringName {
        crate::calls::hit("GSSimEntityTable.key_for_id");
        handle(&table, id).map_or_else(StringName::default, |h| h.get("key").to())
    }
}
