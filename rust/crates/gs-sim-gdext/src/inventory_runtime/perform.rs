//! Carrying out a validated operation, and loading a saved document, straight on
//! the script document's dictionaries.
use super::grid::{
    Grid, Items, carries, count, entries, entry, first_fit, misfit, name, number,
};
use super::ops::{ADD, DROP, MERGE, MOVE, Op, SPLIT, USE};
use super::{Obj, fail, int, success};
use crate::any_dict;
use godot::builtin::AnyArray;
use godot::classes::Script;
use godot::prelude::*;

thread_local! {
    static CONTAINER: Option<Gd<Script>> =
        try_load::<Script>("res://addons/gs_inventory/core/gs_inv_container.gd").ok();
}

fn text(d: &VarDictionary, key: &str) -> GString {
    d.get(key).map_or_else(GString::new, |v| v.stringify())
}
fn whole(d: &VarDictionary, key: &str, default: i64) -> i64 {
    d.get(key).map_or(default, |v| int(&v))
}
fn table(d: &VarDictionary, key: &str) -> VarDictionary {
    d.get(key).map(|v| any_dict::element(&v)).unwrap_or_default()
}
fn link(parent: &StringName, uid: i64) -> Variant {
    vdict! {"parent" => &parent.clone(), "uid" => uid}.to_variant()
}

/// A container as its declaration describes it, empty.
pub(super) fn define(id: &StringName, d: &VarDictionary) -> Option<Obj> {
    let mut script = CONTAINER.with(Clone::clone)?;
    let mut bag = script.call("new", &[]).try_to::<Obj>().ok()?;
    bag.set("id", &id.to_variant());
    shape(&mut bag, d);
    Some(bag)
}
fn shape(bag: &mut Obj, d: &VarDictionary) {
    let slots = text(d, "kind").to_string() == "slots";
    bag.set("shape", &i64::from(slots).to_variant());
    let sizes: &[&str] = if slots { &["slots"] } else { &["width", "height"] };
    for key in sizes {
        bag.set(*key, &whole(d, key, 1).max(1).to_variant());
    }
    let cap = d.get("weight_cap").map_or(0., |v| {
        v.try_to::<f64>().unwrap_or_else(|_| int(&v) as f64)
    });
    bag.set("weight_cap", &cap.to_variant());
    let accepts = bag.get("accepts");
    if let Some(tags) = d.get("accepts").and_then(|v| v.try_to::<AnyArray>().ok()) {
        for tag in tags.iter_shared() {
            accepts.call(
                "append",
                &[StringName::from(&tag.stringify()).to_variant()],
            );
        }
    }
}

// --- Entries

fn add_entry(bag: &mut Obj, row: &VarDictionary) -> i64 {
    let uid = number(bag, "_next_uid");
    bag.set("_next_uid", &(uid + 1).to_variant());
    entries(bag).set(uid, &row.to_variant());
    uid
}
/// Ops name an entry by uid, so one that moves keeps its number unless the
/// destination already uses it.
fn add_keeping(bag: &mut Obj, uid: i64, row: &VarDictionary) -> i64 {
    if uid <= 0 || entries(bag).contains_key(uid) {
        return add_entry(bag, row);
    }
    entries(bag).set(uid, &row.to_variant());
    let next = number(bag, "_next_uid").max(uid + 1);
    bag.set("_next_uid", &next.to_variant());
    uid
}
fn new_row(
    item: &Variant,
    count: i64,
    at: Vector2i,
    rotated: bool,
    state: &VarDictionary,
) -> VarDictionary {
    let mut row = VarDictionary::new();
    row.set("item", item);
    row.set("count", count);
    row.set("cell", at);
    row.set("rotated", rotated);
    row.set("state", &state.duplicate_deep().to_variant());
    row
}

// --- Operations

/// Applies what [`super::ops::refusal`] has let through.
pub(super) fn perform(grid: &mut Grid, op: &Op, state: &VarDictionary) -> Variant {
    let done = match op.kind {
        ADD => add(grid, op, state),
        MOVE => shift(grid, op),
        SPLIT => split(grid, op),
        MERGE => merge(grid, op),
        DROP | USE => take(grid, op),
        _ => {
            return fail(
                "unsupported",
                "that operation is not implemented",
                "",
            );
        }
    };
    done.unwrap_or_else(|| fail("state", "what that names is gone", ""))
}

fn add(grid: &mut Grid, op: &Op, state: &VarDictionary) -> Option<Variant> {
    let item = grid.items.find(&op.item)?;
    let mut bag = grid.bag(&op.to)?;
    let id = item.get("id").stringify();
    let limit = number(&item, "stack_max");
    let mut left = op.count;
    if limit > 1 {
        for (_, record) in entries(&bag).iter_shared() {
            if left <= 0 {
                break;
            }
            let mut held = record.to::<VarDictionary>();
            let room = limit - count(&held);
            if room <= 0 || text(&held, "item") != id {
                continue;
            }
            let units = room.min(left);
            held.set("count", count(&held) + units);
            left -= units;
        }
    }
    // Only the first new stack takes the named cell. A local, never the op's own
    // field: the op is what is sent, kept for rollback and replayed.
    let mut named = (op.at.x >= 0 && op.at.y >= 0).then_some((op.at, op.rotated));
    let mut made = Vec::new();
    while left > 0 {
        let units = limit.max(1).min(left);
        let Some((at, rotated)) = named
            .take()
            .or_else(|| first_fit(&grid.items, &bag, &item))
        else {
            if made.is_empty() && left == op.count {
                return Some(fail("quota", "there is no room for that", ""));
            }
            // A pickup that half worked is a success carrying what did not fit.
            break;
        };
        if let Some(why) = misfit(&grid.items, &bag, &item, at, rotated, 0) {
            return Some(why);
        }
        let row = new_row(&id.to_variant(), units, at, rotated, state);
        made.push(add_entry(&mut bag, &row));
        left -= units;
    }
    if carries(&item) {
        let declared = grid
            .items
            .shape(&item.get("container_id").to::<StringName>());
        if !declared.is_empty() {
            let holder = bag.get("id").to::<StringName>();
            for uid in made {
                open(grid, &holder, uid, &declared);
            }
        }
    }
    Some(success(
        &vdict! {"added" => op.count - left, "left" => left}.to_variant(),
    ))
}

/// Creates the container an item is, unless that would be too deep.
fn open(grid: &mut Grid, parent: &StringName, uid: i64, declared: &VarDictionary) {
    if grid.max_depth > 0 && grid.chain(parent).len() > grid.max_depth {
        return;
    }
    let mut doc = grid.doc();
    let next = number(&doc, "_next_child");
    let child = StringName::from(&format!("{parent}#{next}"));
    let (Some(bag), Some(holder)) = (define(&child, declared), grid.bag(parent)) else {
        return;
    };
    doc.set("_next_child", &(next + 1).to_variant());
    grid.containers.set(&child, &bag.to_variant());
    grid.parents.set(&child, &link(parent, uid));
    entry(&holder, uid).set("child", &GString::from(&child).to_variant());
}

fn shift(grid: &mut Grid, op: &Op) -> Option<Variant> {
    let from = grid.bag(&op.from)?;
    let mut row = entry(&from, op.uid).duplicate_deep();
    row.set("cell", op.at);
    row.set("rotated", op.rotated);
    let uid = if op.from == op.to {
        entries(&from).set(op.uid, &row.to_variant());
        op.uid
    } else {
        let mut to = grid.bag(&op.to)?;
        entries(&from).remove(op.uid);
        add_keeping(&mut to, op.uid, &row)
    };
    // The child's parent record moves with it, or the depth and cycle tests answer
    // about where the bag used to be.
    let child = name(&row, "child");
    if !child.is_empty() && grid.parents.contains_key(&child) {
        grid.parents.set(&child, &link(&op.to, uid));
    }
    Some(success(&uid.to_variant()))
}

fn split(grid: &Grid, op: &Op) -> Option<Variant> {
    let mut to = grid.bag(&op.to)?;
    let mut held = entry(&grid.bag(&op.from)?, op.uid);
    held.set("count", count(&held) - op.count);
    let item = text(&held, "item").to_variant();
    let row = new_row(&item, op.count, op.at, op.rotated, &table(&held, "state"));
    Some(success(&add_entry(&mut to, &row).to_variant()))
}

fn merge(grid: &Grid, op: &Op) -> Option<Variant> {
    let from = grid.bag(&op.from)?;
    let mut source = entry(&from, op.uid);
    let mut onto = entry(&grid.bag(&op.to)?, op.onto);
    let item = grid.items.item(&source)?;
    let units = (number(&item, "stack_max") - count(&onto)).min(count(&source));
    onto.set("count", count(&onto) + units);
    // A partial merge leaves the remainder where it was rather than refusing.
    let left = count(&source) - units;
    if left <= 0 {
        entries(&from).remove(op.uid);
    } else {
        source.set("count", left);
    }
    Some(success(
        &vdict! {"merged" => units, "left" => left}.to_variant(),
    ))
}

fn take(grid: &mut Grid, op: &Op) -> Option<Variant> {
    let from = grid.bag(&op.from)?;
    let mut held = entry(&from, op.uid);
    let have = count(&held);
    let units = if op.count <= 0 { have } else { op.count };
    if units >= have {
        let child = name(&held, "child");
        if !child.is_empty() {
            remove_subtree(grid, &child);
        }
        entries(&from).remove(op.uid);
    } else {
        held.set("count", have - units);
    }
    Some(success(&units.to_variant()))
}

/// Removes a container and everything inside it. What goes is collected before
/// anything is erased.
fn remove_subtree(grid: &mut Grid, id: &StringName) {
    let mut gone = vec![id.clone()];
    let mut next = 0;
    while next < gone.len() {
        for (key, record) in grid.parents.iter_shared() {
            let child = StringName::from(&key.stringify());
            if name(&any_dict::element(&record), "parent") == gone[next] && !gone.contains(&child) {
                gone.push(child);
            }
        }
        next += 1;
    }
    for id in &gone {
        grid.containers.remove(id);
        grid.parents.remove(id);
    }
}

// --- Loading

/// Replaces a document with a saved one: `GSInvDoc.adopt` itself.
pub(super) fn restore(doc: &mut Obj, d: &VarDictionary, catalogue: Option<&Obj>) -> Variant {
    let depth = whole(d, "max_depth", 3);
    if depth < 0 {
        return fail(
            "invalid",
            &format!("max_depth {depth} is negative"),
            "use 0 for unlimited",
        );
    }
    let items = Items::of(catalogue);
    let mut containers = doc.get("containers").to::<VarDictionary>();
    let mut parents = doc.get("parents").to::<VarDictionary>();
    containers.clear();
    parents.clear();
    doc.set("_catalogue", &catalogue.cloned().to_variant());
    doc.set("max_depth", &depth.to_variant());
    doc.set("_next_child", &whole(d, "next_child", 1).to_variant());
    let saved = table(d, "containers");
    let links = table(d, "parents");
    for (key, record) in saved.iter_shared() {
        let key = key.stringify();
        let id = StringName::from(&key);
        let record = any_dict::element(&record);
        // The sizes come from the catalogue, never the save: a stored width is a
        // copy of a declaration that goes stale when a bag is made bigger.
        let mut declared = declaration(&key, &saved, &links, &items);
        if declared.is_empty() {
            declared.set("kind", &text(&record, "shape").to_variant());
        }
        let Some(mut bag) = define(&id, &declared) else {
            continue;
        };
        fill(&mut bag, &record);
        containers.set(&id, &bag.to_variant());
    }
    for (key, record) in links.iter_shared() {
        let record = any_dict::element(&record);
        let id = StringName::from(&key.stringify());
        parents.set(
            &id,
            &link(&name(&record, "parent"), whole(&record, "uid", 0)),
        );
    }
    success(&Variant::nil())
}

/// A nested container is named after the bag it is in, so its own size is that of
/// the item holding it, found through the parent.
fn declaration(
    key: &GString,
    saved: &VarDictionary,
    links: &VarDictionary,
    items: &Items,
) -> VarDictionary {
    let at = |d: &VarDictionary, key: &GString| {
        d.get(key)
            .map(|v| any_dict::element(&v))
            .unwrap_or_default()
    };
    let link = at(links, key);
    let holder = at(saved, &text(&link, "parent"));
    let uid = GString::from(&whole(&link, "uid", 0).to_string());
    let held = at(&table(&holder, "entries"), &uid);
    if let Some(item) = items.item(&held).filter(carries) {
        return items.shape(&item.get("container_id").to::<StringName>());
    }
    let id = key.to_string();
    items.shape(&StringName::from(id.split('#').next().unwrap_or_default()))
}

fn fill(bag: &mut Obj, d: &VarDictionary) {
    let mut held = entries(bag);
    held.clear();
    for (key, record) in table(d, "entries").iter_shared() {
        let mut row = any_dict::element(&record).duplicate_deep();
        match row.get("cell") {
            None => row.set("cell", Vector2i::ZERO),
            Some(value) => {
                if let Some(at) = pair(&value) {
                    row.set("cell", at);
                }
            }
        }
        held.set(int(&key.stringify().to_variant()), &row.to_variant());
    }
    let next = whole(d, "next_uid", 1).max(1);
    bag.set("_next_uid", &next.to_variant());
}

/// A cell as JSON and the wire carry it: two numbers.
pub(super) fn pair(value: &Variant) -> Option<Vector2i> {
    let cell = any_dict::array(value.try_to::<AnyArray>().ok()?);
    Some(Vector2i::new(
        int(&cell.get(0)?) as i32,
        int(&cell.get(1)?) as i32,
    ))
}
