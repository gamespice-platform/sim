//! What fits where, what weighs what and what is inside what, over the script
//! document's own dictionaries. Occupancy is computed, never stored.
use super::{Obj, fail, int};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

static CATALOGUE: Stock = Stock::new("gs_inv_catalogue.gd", &["find"]);
static DOCUMENT: Stock = Stock::new("gs_inv_doc.gd", &["can_nest", "weight_of"]);
static CONTAINER: Stock = Stock::new("gs_inv_container.gd", &["total_weight", "first_fit"]);
static ITEM: Stock = Stock::new("gs_inv_item.gd", &["footprint"]);

pub(super) const CONTAINER_KIND: i64 = 2;

pub(super) fn name(row: &VarDictionary, key: &str) -> StringName {
    row.get(key).map_or_else(StringName::default, |value| {
        StringName::from(&value.stringify())
    })
}
pub(super) fn cell(row: &VarDictionary) -> Vector2i {
    row.get("cell")
        .and_then(|v| v.try_to().ok())
        .unwrap_or(Vector2i::ZERO)
}
pub(super) fn count(row: &VarDictionary) -> i64 {
    row.get("count").map_or(1, |v| int(&v))
}
pub(super) fn turned(row: &VarDictionary) -> bool {
    row.get("rotated").is_some_and(|v| v.booleanize())
}
pub(super) fn number(of: &Obj, field: &str) -> i64 {
    int(&of.get(field))
}
pub(super) fn entries(bag: &Obj) -> VarDictionary {
    bag.get("entries").to()
}
/// The live entry, shared with the script. An unknown uid gives an empty one.
pub(super) fn entry(bag: &Obj, uid: i64) -> VarDictionary {
    entries(bag)
        .get(uid)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
pub(super) fn is_slots(bag: &Obj) -> bool {
    number(bag, "shape") == 1
}
pub(super) fn carries(item: &Obj) -> bool {
    number(item, "kind") == CONTAINER_KIND
}
/// `GSInvItem.footprint` itself; [`footprint`] honours an override of it.
pub(super) fn plain_footprint(item: &Obj, rotated: bool) -> Vector2i {
    let size = item.get("size").to::<Vector2i>();
    if rotated && item.get("rotatable").booleanize() {
        Vector2i::new(size.y, size.x)
    } else {
        size
    }
}
pub(super) fn footprint(item: &Obj, rotated: bool) -> Vector2i {
    if ITEM.own(item) != 0 {
        return item.clone().call("footprint", vslice![rotated]).to();
    }
    plain_footprint(item, rotated)
}

/// The catalogue's items by id, over the script's own index.
pub(super) struct Items {
    catalogue: Option<Obj>,
    by_id: VarDictionary,
    custom: bool,
}

impl Items {
    pub(super) fn of(catalogue: Option<&Obj>) -> Self {
        let Some(catalogue) = catalogue else {
            return Self {
                catalogue: None,
                by_id: VarDictionary::new(),
                custom: false,
            };
        };
        let mut by_id = catalogue.get("_by_id").to::<VarDictionary>();
        let items = catalogue.get("items").to::<AnyArray>();
        if by_id.len() != items.len() {
            by_id.clear();
            for value in items.iter_shared() {
                if let Ok(item) = value.try_to::<Obj>() {
                    by_id.set(&item.get("id"), &value);
                }
            }
        }
        Self {
            catalogue: Some(catalogue.clone()),
            by_id,
            custom: CATALOGUE.own(catalogue) != 0,
        }
    }
    /// The index lookup alone, which is what the script's own `find` is.
    pub(super) fn indexed(&self, id: &StringName) -> Option<Obj> {
        self.by_id.get(id)?.try_to().ok()
    }
    pub(super) fn find(&self, id: &StringName) -> Option<Obj> {
        if self.custom
            && let Some(mut catalogue) = self.catalogue.clone()
        {
            return catalogue.call("find", vslice![*id]).try_to().ok();
        }
        self.indexed(id)
    }
    pub(super) fn item(&self, row: &VarDictionary) -> Option<Obj> {
        self.find(&name(row, "item"))
    }
    /// A copy of a container's declared shape; empty when it is not declared.
    pub(super) fn shape(&self, id: &StringName) -> VarDictionary {
        self.catalogue
            .as_ref()
            .and_then(|catalogue| catalogue.get("containers").to::<VarDictionary>().get(id))
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .map_or_else(VarDictionary::new, |d| d.duplicate_deep())
    }
}

/// One container's bounds and what is already in it, gathered once.
struct Held {
    slots: bool,
    width: i64,
    height: i64,
    rects: Vec<Rect2i>,
}

impl Held {
    fn of(bag: &Obj, items: &Items, ignore: i64) -> Self {
        let slots = is_slots(bag);
        let mut rects = Vec::new();
        for (uid, record) in entries(bag).iter_shared() {
            if ignore != 0 && int(&uid) == ignore {
                continue;
            }
            let Ok(row) = record.try_to::<VarDictionary>() else {
                continue;
            };
            let at = cell(&row);
            if slots {
                rects.push(Rect2i::new(Vector2i::new(at.x, 0), Vector2i::ONE));
            } else if let Some(item) = items.item(&row) {
                rects.push(Rect2i::new(at, footprint(&item, turned(&row))));
            }
        }
        Self {
            slots,
            width: number(bag, if slots { "slots" } else { "width" }),
            height: if slots { 1 } else { number(bag, "height") },
            rects,
        }
    }
    fn inside(&self, at: Vector2i, size: Vector2i) -> bool {
        at.x >= 0
            && at.y >= 0
            && i64::from(at.x) + i64::from(size.x) <= self.width
            && i64::from(at.y) + i64::from(size.y) <= self.height
    }
    /// The first taken cell of an area inside the bounds, row by row.
    fn taken(&self, at: Vector2i, size: Vector2i) -> Option<Vector2i> {
        self.rects
            .iter()
            .filter_map(|held| {
                let from = Vector2i::new(held.position.x.max(at.x), held.position.y.max(at.y));
                let inside = from.x < (held.position.x + held.size.x).min(at.x + size.x)
                    && from.y < (held.position.y + held.size.y).min(at.y + size.y);
                inside.then_some(from)
            })
            .min_by_key(|point| (point.y, point.x))
    }
}

fn accepted(bag: &Obj, item: &Obj) -> bool {
    let accepts = bag.get("accepts").to::<Array<StringName>>();
    if accepts.is_empty() {
        return true;
    }
    let tags = item.get("tags").to::<Array<StringName>>();
    let slots = item.get("slot_tags").to::<Array<StringName>>();
    accepts
        .iter_shared()
        .any(|tag| tags.contains(&tag) || slots.contains(&tag))
}

/// Why an item may not go there; `None` when it may.
pub(super) fn misfit(
    items: &Items,
    bag: &Obj,
    item: &Obj,
    at: Vector2i,
    rotated: bool,
    ignore: i64,
) -> Option<Variant> {
    let id = bag.get("id").stringify();
    let label = item.get("id").stringify();
    if !accepted(bag, item) {
        return Some(fail(
            "forbidden",
            &format!("'{label}' does not belong in '{id}'"),
            "",
        ));
    }
    let held = Held::of(bag, items, ignore);
    if held.slots {
        let at = Vector2i::new(at.x, 0);
        if !held.inside(at, Vector2i::ONE) {
            return Some(fail(
                "invalid",
                &format!("slot {} is outside '{id}'", at.x),
                "",
            ));
        }
        return held
            .taken(at, Vector2i::ONE)
            .map(|_| fail("state", &format!("slot {} is taken", at.x), ""));
    }
    let size = footprint(item, rotated);
    if !held.inside(at, size) {
        return Some(fail(
            "invalid",
            &format!("'{label}' does not fit inside '{id}' at {},{}", at.x, at.y),
            "",
        ));
    }
    held.taken(at, size).map(|point| {
        fail(
            "state",
            &format!("something is already at {},{}", point.x, point.y),
            "",
        )
    })
}

/// The first free place, reading order, upright before turned.
pub(super) fn plain_first_fit(items: &Items, bag: &Obj, item: &Obj) -> Option<(Vector2i, bool)> {
    if !accepted(bag, item) {
        return None;
    }
    let held = Held::of(bag, items, 0);
    let (upright, turn) = if held.slots {
        (Vector2i::ONE, None)
    } else {
        let size = item.get("size").to::<Vector2i>();
        let turns = item.get("rotatable").booleanize() && size.x != size.y;
        (
            footprint(item, false),
            turns.then(|| footprint(item, true)),
        )
    };
    let free = |at, size| held.inside(at, size) && held.taken(at, size).is_none();
    for y in 0..held.height as i32 {
        for x in 0..held.width as i32 {
            let at = Vector2i::new(x, y);
            if free(at, upright) {
                return Some((at, false));
            }
            if turn.is_some_and(|size| free(at, size)) {
                return Some((at, true));
            }
        }
    }
    None
}

pub(super) fn first_fit(items: &Items, bag: &Obj, item: &Obj) -> Option<(Vector2i, bool)> {
    if CONTAINER.own(bag) & 2 != 0 {
        let spot = bag
            .clone()
            .call("first_fit", vslice![*item, items.catalogue])
            .to::<VarDictionary>();
        return spot
            .get("ok")
            .is_some_and(|v| v.booleanize())
            .then(|| (cell(&spot), turned(&spot)));
    }
    plain_first_fit(items, bag, item)
}

/// Every cell one entry covers.
pub(super) fn cells(items: &Items, bag: &Obj, row: &VarDictionary) -> Vec<Vector2i> {
    let at = cell(row);
    if is_slots(bag) {
        return vec![at];
    }
    let Some(item) = items.item(row) else {
        return Vec::new();
    };
    let size = footprint(&item, turned(row));
    (0..size.y)
        .flat_map(|y| (0..size.x).map(move |x| at + Vector2i::new(x, y)))
        .collect()
}

pub(super) struct Grid {
    pub(super) items: Items,
    doc: Obj,
    pub(super) containers: VarDictionary,
    pub(super) parents: VarDictionary,
    pub(super) max_depth: usize,
}

impl Grid {
    pub(super) fn open(manager: &Obj) -> Option<Self> {
        let doc = manager.get("doc").try_to::<Obj>().ok()?;
        let catalogue = manager.get("catalogue").try_to::<Obj>().ok()?;
        Some(Self::of(&doc, Some(&catalogue)))
    }
    pub(super) fn of(doc: &Obj, catalogue: Option<&Obj>) -> Self {
        Self {
            items: Items::of(catalogue),
            doc: doc.clone(),
            containers: doc.get("containers").to(),
            parents: doc.get("parents").to(),
            max_depth: number(doc, "max_depth").max(0) as usize,
        }
    }
    pub(super) fn doc(&self) -> Obj {
        self.doc.clone()
    }
    pub(super) fn bag(&self, id: &StringName) -> Option<Obj> {
        self.containers.get(id)?.try_to().ok()
    }
    fn parent(&self, id: &StringName) -> Option<StringName> {
        let record = self.parents.get(id)?.try_to::<VarDictionary>().ok()?;
        Some(name(&record, "parent"))
    }
    /// The container itself, then every one around it, innermost first.
    pub(super) fn chain(&self, id: &StringName) -> Vec<StringName> {
        let mut path = vec![id.clone()];
        let mut at = id.clone();
        while path.len() <= self.parents.len() + 1 {
            let Some(next) = self.parent(&at) else { break };
            path.push(next.clone());
            at = next;
        }
        path
    }
    fn height(&self, id: &StringName) -> usize {
        self.parents
            .keys_array()
            .iter_shared()
            .filter_map(|key| {
                let other = StringName::from(&key.stringify());
                self.chain(&other).iter().position(|above| above == id)
            })
            .max()
            .unwrap_or(0)
    }
    /// Why `child` may not go inside `into`, as `GSInvDoc.can_nest` answers it.
    pub(super) fn plain_unnestable(
        &self,
        child: &StringName,
        into: &StringName,
    ) -> Option<Variant> {
        if child == into {
            return Some(fail(
                "forbidden",
                "a container cannot be put inside itself",
                "",
            ));
        }
        let above = self.chain(into);
        // The outermost container is no entry's child, so no move can carry it and it
        // is not counted as a loop.
        if above[..above.len() - 1].contains(child) {
            return Some(fail(
                "forbidden",
                &format!("'{into}' is already inside '{child}'"),
                "putting it in would make a loop, and every traversal of a loop is a hang",
            ));
        }
        if self.max_depth == 0 {
            return None;
        }
        let deepest = above.len() + self.height(child);
        (deepest > self.max_depth).then(|| {
            fail(
                "forbidden",
                &format!("that would be {deepest} containers deep"),
                "",
            )
        })
    }
    pub(super) fn unnestable(&self, child: &StringName, into: &StringName) -> Option<Variant> {
        if DOCUMENT.own(&self.doc) & 1 != 0 {
            let answer = self.doc().call("can_nest", vslice![*child, *into]);
            return (!super::ok(&answer)).then_some(answer);
        }
        self.plain_unnestable(child, into)
    }

    /// One container's contents with the bags inside it, as `total_weight` has it.
    pub(super) fn mass(&self, bag: &Obj) -> f64 {
        self.mass_within(bag, self.containers.len() + 1)
    }
    fn mass_within(&self, bag: &Obj, limit: usize) -> f64 {
        let mut sum = 0.;
        for (_, value) in entries(bag).iter_shared() {
            let Ok(row) = value.try_to::<VarDictionary>() else {
                continue;
            };
            let Some(item) = self.items.item(&row) else {
                continue;
            };
            sum += item.get("weight").to::<f64>() * count(&row) as f64;
            if limit > 0 && carries(&item) {
                sum += self.weight_within(&name(&row, "child"), limit - 1);
            }
        }
        sum
    }
    fn weight_within(&self, id: &StringName, limit: usize) -> f64 {
        if DOCUMENT.own(&self.doc) & 2 != 0 {
            return self.doc().call("weight_of", vslice![*id]).to();
        }
        self.bag(id).map_or(0., |bag| self.bag_weight(bag, limit))
    }
    fn bag_weight(&self, mut bag: Obj, limit: usize) -> f64 {
        if CONTAINER.own(&bag) & 1 != 0 {
            let catalogue = self.items.catalogue.clone();
            return bag
                .call("total_weight", vslice![catalogue, self.doc])
                .to();
        }
        self.mass_within(&bag, limit)
    }
    pub(super) fn weight(&self, id: &StringName) -> f64 {
        self.weight_within(id, self.containers.len() + 1)
    }
    /// `GSInvDoc.weight_of` itself; [`Grid::weight`] honours an override of it.
    pub(super) fn plain_weight(&self, id: &StringName) -> f64 {
        self.bag(id)
            .map_or(0., |bag| self.bag_weight(bag, self.containers.len() + 1))
    }
    /// The first container around `into` that `added` would overload, leaving out
    /// those that already hold `from`.
    pub(super) fn overloaded(&self, added: f64, into: &StringName, from: &StringName) -> Option<StringName> {
        let held = self.chain(from);
        for id in self.chain(into) {
            if held.contains(&id) {
                break;
            }
            let bag = self.bag(&id)?;
            let cap = bag.get("weight_cap").to::<f64>();
            if cap > 0. && self.weight(&id) + added > cap + 0.0001 {
                return Some(id);
            }
        }
        None
    }
}

/// `total_weight` with no document: a nested bag's contents are not counted.
pub(super) fn shallow_mass(items: &Items, bag: &Obj) -> f64 {
    entries(bag)
        .iter_shared()
        .filter_map(|(_, value)| {
            let row = value.try_to::<VarDictionary>().ok()?;
            let item = items.item(&row)?;
            Some(item.get("weight").to::<f64>() * count(&row) as f64)
        })
        .sum()
}
