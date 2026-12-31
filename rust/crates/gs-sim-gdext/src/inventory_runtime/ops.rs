//! Validation: the same fit, nesting and weight rules drive drag highlighting,
//! the server's preflight and the application of an accepted operation.
use super::grid::{Grid, carries, count, entries, entry, first_fit, misfit, name, number};
use super::{Obj, fail, success};
use crate::stock::Stock;
use godot::prelude::*;

static MANAGER: Stock = Stock::new("gs_inv_manager.gd", &["validate"]);

pub(super) const MOVE: i64 = 0;
pub(super) const SPLIT: i64 = 1;
pub(super) const MERGE: i64 = 2;
pub(super) const DROP: i64 = 5;
pub(super) const USE: i64 = 6;
pub(super) const ADD: i64 = 7;

/// An op's fields, read once.
pub(super) struct Op {
    pub(super) kind: i64,
    pub(super) from: StringName,
    pub(super) uid: i64,
    pub(super) to: StringName,
    pub(super) at: Vector2i,
    pub(super) rotated: bool,
    pub(super) onto: i64,
    pub(super) count: i64,
    pub(super) item: StringName,
}

impl Op {
    pub(super) fn read(op: &Obj) -> Self {
        Self {
            kind: number(op, "kind"),
            from: op.get("from_container").to(),
            uid: number(op, "from_uid"),
            to: op.get("to_container").to(),
            at: op.get("to_cell").to(),
            rotated: op.get("to_rotated").booleanize(),
            onto: number(op, "to_uid"),
            count: number(op, "count"),
            item: op.get("item").to(),
        }
    }
}

fn row(bag: Option<&Obj>, uid: i64) -> VarDictionary {
    bag.map_or_else(VarDictionary::new, |bag| entry(bag, uid))
}

/// Why an operation is refused; `None` when it may go ahead.
pub(super) fn refusal(grid: &Grid, op: &Op) -> Option<Variant> {
    match op.kind {
        ADD => add(grid, op),
        MOVE => shift(grid, op),
        SPLIT => split(grid, op),
        MERGE => merge(grid, op),
        DROP | USE => take(grid, op),
        _ => Some(fail(
            "unsupported",
            "that operation is not implemented",
            "",
        )),
    }
}

/// Asks exactly what applying an ADD will look for: top-ups, then the named
/// cell, then the first free place.
fn add(grid: &Grid, op: &Op) -> Option<Variant> {
    let Op { item: id, to, .. } = op;
    let Some(item) = grid.items.find(id) else {
        return Some(fail("invalid", &format!("no such item '{id}'"), ""));
    };
    let Some(bag) = grid.bag(to) else {
        return Some(fail("invalid", &format!("no such container '{to}'"), ""));
    };
    if op.count < 1 {
        return Some(fail(
            "invalid",
            &format!("adding {} of something", op.count),
            "",
        ));
    }
    let added = item.get("weight").to::<f64>() * op.count as f64;
    if grid.overloaded(added, to, &StringName::default()).is_some() {
        return Some(fail("quota", &format!("'{id}' is too heavy for that"), ""));
    }
    let limit = number(&item, "stack_max");
    let mut topup = 0;
    if limit > 1 {
        for (_, record) in entries(&bag).iter_shared() {
            let held = record.to::<VarDictionary>();
            if name(&held, "item") == *id {
                topup += (limit - count(&held)).max(0);
            }
        }
    }
    if topup >= op.count {
        return None;
    }
    if op.at.x >= 0 && op.at.y >= 0 {
        return misfit(&grid.items, &bag, &item, op.at, op.rotated, 0);
    }
    if topup == 0 && first_fit(&grid.items, &bag, &item).is_none() {
        return Some(fail(
            "quota",
            &format!("there is no room in '{to}' for '{id}'"),
            "",
        ));
    }
    None
}

fn shift(grid: &Grid, op: &Op) -> Option<Variant> {
    let (Some(source), Some(target)) = (grid.bag(&op.from), grid.bag(&op.to)) else {
        return Some(fail("invalid", "no such container", ""));
    };
    let held = entry(&source, op.uid);
    if held.is_empty() {
        return Some(fail("state", "there is nothing there to move", ""));
    }
    let Some(item) = grid.items.item(&held) else {
        return Some(fail("invalid", "that item is not in the catalogue", ""));
    };
    let child = name(&held, "child");
    let bag = carries(&item) && !child.is_empty();
    if bag && let Some(why) = grid.unnestable(&child, &op.to) {
        return Some(why);
    }
    // Moving inside one container must not collide with itself.
    let ignore = if op.from == op.to { op.uid } else { 0 };
    if let Some(why) = misfit(&grid.items, &target, &item, op.at, op.rotated, ignore) {
        return Some(why);
    }
    let mut added = item.get("weight").to::<f64>() * count(&held) as f64;
    if bag {
        added += grid.weight(&child);
    }
    heavy(grid, added, op)
}

fn split(grid: &Grid, op: &Op) -> Option<Variant> {
    let held = row(grid.bag(&op.from).as_ref(), op.uid);
    if held.is_empty() {
        return Some(fail("state", "there is nothing there to split", ""));
    }
    let have = count(&held);
    if op.count < 1 || op.count >= have {
        return Some(fail(
            "invalid",
            &format!("splitting {} off a stack of {have}", op.count),
            "a split that takes the whole stack is a move, and the two are not the same op",
        ));
    }
    let Some(item) = stacking(grid, &held) else {
        return Some(fail("invalid", "that does not stack", ""));
    };
    let Some(target) = grid.bag(&op.to) else {
        return Some(fail("invalid", "no such container", ""));
    };
    if let Some(why) = misfit(&grid.items, &target, &item, op.at, op.rotated, 0) {
        return Some(why);
    }
    heavy(grid, item.get("weight").to::<f64>() * op.count as f64, op)
}

fn merge(grid: &Grid, op: &Op) -> Option<Variant> {
    let from = row(grid.bag(&op.from).as_ref(), op.uid);
    let onto = row(grid.bag(&op.to).as_ref(), op.onto);
    if from.is_empty() || onto.is_empty() {
        return Some(fail("state", "one of those is not there", ""));
    }
    if op.from == op.to && op.uid == op.onto {
        return Some(fail("invalid", "merging a stack with itself", ""));
    }
    if name(&from, "item") != name(&onto, "item") {
        return Some(fail("invalid", "those are different items", ""));
    }
    let Some(item) = stacking(grid, &from) else {
        return Some(fail("invalid", "that does not stack", ""));
    };
    let room = number(&item, "stack_max") - count(&onto);
    if room <= 0 {
        return Some(fail("quota", "that stack is already full", ""));
    }
    let units = room.min(count(&from));
    heavy(grid, item.get("weight").to::<f64>() * units as f64, op)
}

fn take(grid: &Grid, op: &Op) -> Option<Variant> {
    let held = row(grid.bag(&op.from).as_ref(), op.uid);
    if held.is_empty() {
        return Some(fail("state", "there is nothing there", ""));
    }
    let have = count(&held);
    (op.count > have).then(|| fail("invalid", &format!("there are only {have} of those"), ""))
}

fn stacking(grid: &Grid, held: &VarDictionary) -> Option<Obj> {
    grid.items
        .item(held)
        .filter(|item| number(item, "stack_max") > 1)
}

fn heavy(grid: &Grid, added: f64, op: &Op) -> Option<Variant> {
    grid.overloaded(added, &op.to, &op.from)
        .map(|id| fail("quota", "that is too heavy", &format!("for '{id}'")))
}

/// `GSInvManager.validate` itself.
pub(super) fn decide(manager: &Obj, op: &Obj) -> Variant {
    let Some(grid) = Grid::open(manager) else {
        return fail("state", "the inventory is not set up", "");
    };
    refusal(&grid, &Op::read(op)).unwrap_or_else(|| success(&Variant::nil()))
}

/// Validates an op, through a game's own `validate` where it has one.
pub(crate) fn validate(manager: &mut Obj, op: &Obj) -> Variant {
    if MANAGER.own(manager) != 0 {
        return manager.call("validate", vslice![*op]);
    }
    decide(manager, op)
}

/// Whether a dragged entry may be let go over a cell.
pub(super) fn may_move(manager: &Obj, op: &Op) -> Option<bool> {
    if MANAGER.own(manager) != 0 {
        return None;
    }
    Some(Grid::open(manager).is_some_and(|grid| refusal(&grid, op).is_none()))
}
