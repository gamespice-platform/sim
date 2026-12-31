//! The inventory grid's drag preview. The final drop goes through the
//! authoritative operation path, including the game's veto and history.
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Button, Control, IButton, IControl};
use godot::prelude::*;

type Obj = Gd<Object>;
static PANEL: Stock = Stock::new("gs_inv_panel.gd", &["may_drop", "do_drop", "note_pickup"]);
static MANAGER: Stock = Stock::new(
    "gs_inv_manager.gd",
    &[
        "validate",
        "_validate_move",
        "_validate_weight",
        "_container",
        "_entry",
    ],
);
static CATALOGUE: Stock = Stock::new("gs_inv_catalogue.gd", &["find", "_ensure_index"]);
static DOCUMENT: Stock = Stock::new(
    "gs_inv_doc.gd",
    &[
        "can_nest",
        "get_container",
        "overloaded_by",
        "depth_of",
        "height_of",
        "_parent_of",
        "is_within",
        "weight_of",
    ],
);
static CONTAINER: Stock = Stock::new(
    "gs_inv_container.gd",
    &[
        "fits",
        "occupied_cells",
        "cells_of",
        "total_weight",
        "within_weight",
    ],
);
static ITEM: Stock = Stock::new("gs_inv_item.gd", &["has_tag", "fits_slot_tag", "footprint"]);

fn stock(rule: &Stock, node: &Obj) -> bool {
    rule.extends(node) && rule.own(node) == 0
}
fn name(row: &VarDictionary, key: &str) -> StringName {
    row.get(key).map_or_else(StringName::default, |value| {
        StringName::from(&value.stringify())
    })
}
fn cell(row: &VarDictionary) -> Vector2i {
    row.get("cell").map_or(Vector2i::ZERO, |v| v.to())
}
fn count(row: &VarDictionary) -> i64 {
    row.get("count").map_or(1, |v| v.to())
}
fn footprint(item: &Obj, rotated: bool) -> Vector2i {
    let size = item.get("size").to::<Vector2i>();
    if rotated && item.get("rotatable").booleanize() {
        Vector2i::new(size.y, size.x)
    } else {
        size
    }
}
fn carries(item: &Obj) -> bool {
    item.get("kind").to::<i64>() == 2
}

struct Grid {
    catalog: VarDictionary,
    containers: VarDictionary,
    parents: VarDictionary,
    max_depth: usize,
}

impl Grid {
    fn open(manager: &Obj) -> Option<Self> {
        let doc = manager.get("doc").try_to::<Obj>().ok()?;
        let catalogue = manager.get("catalogue").try_to::<Obj>().ok()?;
        if !stock(&DOCUMENT, &doc) || !stock(&CATALOGUE, &catalogue) {
            return None;
        }
        let mut catalog = catalogue.get("_by_id").to::<VarDictionary>();
        let items = catalogue.get("items").to::<AnyArray>();
        if catalog.len() != items.len() {
            catalog.clear();
            for value in items.iter_shared() {
                if let Ok(item) = value.try_to::<Obj>() {
                    catalog.set(&item.get("id"), &item);
                }
            }
        }
        Some(Self {
            catalog,
            containers: doc.get("containers").to(),
            parents: doc.get("parents").to(),
            max_depth: doc.get("max_depth").to::<i64>().max(0) as usize,
        })
    }

    fn bag(&self, id: &StringName) -> Option<Obj> {
        self.containers.get(id)?.try_to().ok()
    }
    fn item(&self, row: &VarDictionary) -> Option<Obj> {
        self.catalog.get(name(row, "item"))?.try_to().ok()
    }

    fn parent(&self, id: &StringName) -> Option<StringName> {
        let record = self.parents.get(id)?.try_to::<VarDictionary>().ok()?;
        Some(name(&record, "parent"))
    }

    fn chain(&self, id: &StringName) -> Vec<StringName> {
        let mut path = vec![id.clone()];
        while path.len() <= self.parents.len() + 1 {
            let Some(next) = self.parent(path.last().unwrap()) else {
                break;
            };
            path.push(next);
        }
        path
    }

    fn nests(&self, child: &StringName, to: &StringName) -> bool {
        let above = self.chain(to);
        if above.contains(child) {
            return false;
        }
        if self.max_depth == 0 {
            return true;
        }
        let deepest = self
            .parents
            .keys_array()
            .iter_shared()
            .filter_map(|v| {
                let id = v.try_to::<StringName>().ok()?;
                self.chain(&id).iter().position(|parent| parent == child)
            })
            .max()
            .unwrap_or(0);
        above.len() + deepest <= self.max_depth
    }

    fn weight(&self, id: &StringName, limit: usize) -> Option<f64> {
        let Some(bag) = self.bag(id) else {
            return Some(0.);
        };
        if limit == 0 || !stock(&CONTAINER, &bag) {
            return None;
        }
        let mut weight = 0.;
        for (_, value) in bag.get("entries").to::<VarDictionary>().iter_shared() {
            let row = value.try_to::<VarDictionary>().ok()?;
            let Some(item) = self.item(&row) else {
                continue;
            };
            weight += item.get("weight").to::<f64>() * count(&row) as f64;
            if carries(&item) {
                weight += self.weight(&name(&row, "child"), limit - 1)?;
            }
        }
        Some(weight)
    }

    fn fits(
        &self,
        bag: &Obj,
        item: &Obj,
        at: Vector2i,
        rotated: bool,
        ignore: i64,
    ) -> Option<bool> {
        let accepts = bag.get("accepts").to::<Array<StringName>>();
        if !accepts.is_empty() {
            let tags = item.get("tags").to::<Array<StringName>>();
            let slots = item.get("slot_tags").to::<Array<StringName>>();
            if !accepts
                .iter_shared()
                .any(|tag| tags.contains(&tag) || slots.contains(&tag))
            {
                return Some(false);
            }
        }
        let entries = bag.get("entries").to::<VarDictionary>();
        if bag.get("shape").to::<i64>() == 1 {
            if at.x < 0 || at.x >= bag.get("slots").to::<i32>() {
                return Some(false);
            }
            return Some(
                !entries
                    .iter_shared()
                    .any(|(key, row)| key.to::<i64>() != ignore && cell(&row.to()).x == at.x),
            );
        }
        let size = footprint(item, rotated);
        if at.x < 0
            || at.y < 0
            || i64::from(at.x) + i64::from(size.x) > bag.get("width").to::<i64>()
            || i64::from(at.y) + i64::from(size.y) > bag.get("height").to::<i64>()
        {
            return Some(false);
        }
        let region = Rect2i::new(at, size);
        for (uid, record) in entries.iter_shared() {
            if uid.to::<i64>() == ignore {
                continue;
            }
            let row = record.try_to::<VarDictionary>().ok()?;
            let Some(other) = self.item(&row) else {
                continue;
            };
            if !stock(&ITEM, &other) {
                return None;
            }
            let rotated = row.get("rotated").is_some_and(|v| v.booleanize());
            if region.intersects(Rect2i::new(cell(&row), footprint(&other, rotated))) {
                return Some(false);
            }
        }
        Some(true)
    }

    fn may_move(
        &self,
        from: &StringName,
        to: &StringName,
        uid: i64,
        at: Vector2i,
        rotated: bool,
    ) -> Option<bool> {
        let (Some(source), Some(target)) = (self.bag(from), self.bag(to)) else {
            return Some(false);
        };
        if !stock(&CONTAINER, &target) || !stock(&CONTAINER, &source) {
            return None;
        }
        let Some(row) = source
            .get("entries")
            .to::<VarDictionary>()
            .get(uid)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            return Some(false);
        };
        let Some(item) = self.item(&row) else {
            return Some(false);
        };
        if !stock(&ITEM, &item) {
            return None;
        }
        let child = name(&row, "child");
        if carries(&item) && !child.is_empty() && !self.nests(&child, to) {
            return Some(false);
        }
        let same = from == to;
        if !self.fits(&target, &item, at, rotated, if same { uid } else { 0 })? {
            return Some(false);
        }
        if same {
            return Some(true);
        }
        let limit = self.containers.len() + 1;
        let mut added = item.get("weight").to::<f64>() * count(&row) as f64;
        if carries(&item) {
            added += self.weight(&child, limit)?;
        }
        let held = self.chain(from);
        for id in self.chain(to) {
            if held.contains(&id) {
                break;
            }
            let Some(bag) = self.bag(&id) else { break };
            if !stock(&CONTAINER, &bag) {
                return None;
            }
            let cap = bag.get("weight_cap").to::<f64>();
            if cap > 0. && self.weight(&id, limit)? + added > cap + 0.0001 {
                return Some(false);
            }
        }
        Some(true)
    }
}

pub(crate) fn document(manager: &mut Obj) -> VarDictionary {
    static MANAGER: Stock = Stock::new("gs_inv_manager.gd", &["to_dictionary"]);
    static DOC: Stock = Stock::new("gs_inv_doc.gd", &["to_dictionary"]);
    static BAG: Stock = Stock::new("gs_inv_container.gd", &["to_dictionary"]);
    if !stock(&MANAGER, manager) {
        return manager.call("to_dictionary", &[]).to();
    }
    let Ok(mut doc) = manager.get("doc").try_to::<Obj>() else {
        return VarDictionary::new();
    };
    if !stock(&DOC, &doc) {
        return doc.call("to_dictionary", &[]).to();
    }
    let mut bags = VarDictionary::new();
    for (id, record) in doc.get("containers").to::<VarDictionary>().iter_shared() {
        let Ok(mut bag) = record.try_to::<Obj>() else {
            continue;
        };
        if !stock(&BAG, &bag) {
            bags.set(&id.stringify(), bag.call("to_dictionary", &[]));
            continue;
        }
        let mut entries = VarDictionary::new();
        for (uid, value) in bag.get("entries").to::<VarDictionary>().iter_shared() {
            let mut row = value.to::<VarDictionary>().duplicate_deep();
            let at = cell(&row);
            row.set("cell", varray![at.x, at.y]);
            entries.set(&uid.stringify(), row);
        }
        let shape = if bag.get("shape").to::<i64>() == 1 {
            "slots"
        } else {
            "grid"
        };
        bags.set(&id.stringify(),vdict!{"id"=>bag.get("id").stringify(),"shape"=>shape,"entries"=>entries,"next_uid"=>bag.get("_next_uid")});
    }
    let mut parents = VarDictionary::new();
    for (id, value) in doc.get("parents").to::<VarDictionary>().iter_shared() {
        let row = value.to::<VarDictionary>();
        let parent = row
            .get("parent")
            .map_or_else(GString::new, |v| v.stringify());
        let uid = row.get("uid").map_or(0, |v| v.to::<i64>());
        parents.set(&id.stringify(), vdict! {"parent"=>parent,"uid"=>uid});
    }
    vdict! {"containers"=>bags,"parents"=>parents,"max_depth"=>doc.get("max_depth"),"next_child"=>doc.get("_next_child")}
}

pub(crate) fn count_of(manager: &Obj, item: &StringName) -> i64 {
    static DOC: Stock = Stock::new("gs_inv_doc.gd", &["count_of"]);
    static BAG: Stock = Stock::new("gs_inv_container.gd", &["count_of"]);
    let Ok(mut doc) = manager.get("doc").try_to::<Obj>() else {
        return 0;
    };
    if !stock(&DOC, &doc) {
        return doc.call("count_of", vslice![item]).to();
    }
    let mut total = 0;
    for (_, record) in doc.get("containers").to::<VarDictionary>().iter_shared() {
        let Ok(mut bag) = record.try_to::<Obj>() else {
            continue;
        };
        if !stock(&BAG, &bag) {
            total += bag.call("count_of", vslice![item]).to::<i64>();
            continue;
        }
        for (_, entry) in bag.get("entries").to::<VarDictionary>().iter_shared() {
            let row = entry.to::<VarDictionary>();
            if name(&row, "item") == *item {
                total += count(&row);
            }
        }
    }
    total
}

fn legal(panel: &Obj, data: &VarDictionary, at: Vector2i) -> Option<bool> {
    if !stock(&PANEL, panel) || PANEL.own(panel) & 1 != 0 {
        return None;
    }
    let Ok(manager) = panel.get("manager").try_to::<Obj>() else {
        return Some(false);
    };
    if !stock(&MANAGER, &manager) {
        return None;
    }
    let Some(uid) = data.get("uid").and_then(|v| v.try_to::<i64>().ok()) else {
        return Some(false);
    };
    let from = name(data, "from");
    let to = panel.get("container_id").to::<StringName>();
    let rotated = data.get("rotated").is_some_and(|v| v.booleanize());
    Grid::open(&manager)?.may_move(&from, &to, uid, at, rotated)
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimInventoryCell {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimInventoryCell {
    fn can_drop_data(&self, _position: Vector2, data: Variant) -> bool {
        let Ok(payload) = data.try_to::<VarDictionary>() else {
            return false;
        };
        let view = self.to_gd();
        let Ok(mut panel) = view.get("panel").try_to::<Obj>() else {
            return false;
        };
        let at = view.get("cell").to::<Vector2i>();
        legal(&panel, &payload, at)
            .unwrap_or_else(|| panel.call("may_drop", vslice![payload, at]).booleanize())
    }

    fn drop_data(&mut self, _position: Vector2, data: Variant) {
        let view = self.to_gd();
        let _free = self.base_mut();
        if data.get_type() == VariantType::DICTIONARY
            && let Ok(mut panel) = view.get("panel").try_to::<Obj>()
        {
            panel.call("do_drop", &[data, view.get("cell")]);
        }
    }

    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let rect = Rect2::new(Vector2::ZERO, view.get_size());
        view.draw_rect(rect, Color::from_rgba(1., 1., 1., 0.04));
        view.draw_rect_ex(rect, Color::from_rgba(1., 1., 1., 0.1))
            .filled(false)
            .width(1.)
            .done();
    }
}

#[derive(GodotClass)]
#[class(base=Button,init)]
pub struct GSSimInventoryItem {
    base: Base<Button>,
}
#[godot_api]
impl IButton for GSSimInventoryItem {
    fn get_drag_data(&mut self, _position: Vector2) -> Variant {
        let mut view = self.to_gd().upcast::<Button>();
        let _free = self.base_mut();
        let (Ok(mut panel), Ok(item)) = (
            view.get("panel").try_to::<Obj>(),
            view.get("item").try_to::<Obj>(),
        ) else {
            return Variant::nil();
        };
        let uid = view.get("uid").to::<i64>();
        let from = panel.get("container_id");
        if !PANEL.extends(&panel) || PANEL.own(&panel) & 4 != 0 {
            panel.call("note_pickup", vslice![uid]);
        } else {
            panel.set("_dragging_uid", &uid.to_variant());
            panel.emit_signal("picked_up", vslice![from, uid]);
        }
        let mut preview = Button::new_alloc();
        preview.set_text(&view.get_text());
        if let Some(icon) = view.get_button_icon() {
            preview.set_button_icon(&icon);
        }
        preview.set_size(view.get_size());
        preview.set_modulate(Color::from_rgba(1., 1., 1., 0.7));
        view.set_drag_preview(&preview);
        vdict!{"uid"=>uid,"from"=>from.stringify(),"item"=>item.get("id").stringify(),"rotated"=>false}.to_variant()
    }
}
