//! The inventory: validation, application, prediction and rewinding of its ops, the
//! document's geometry and weight, and the grid's drag preview. The state stays in the
//! script objects; nothing is held here between calls.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::gs_net::moderation;
use crate::stock::Stock;
use godot::classes::{Button, Control, IButton, IControl};
use godot::prelude::*;

mod api;
mod grid;
mod history;
mod ops;
mod perform;

use grid::{cell, count, entries, is_slots, name};
pub(crate) use history::{adopt, apply, confirm, operation, rollback};
pub(crate) use ops::validate;

type Obj = Gd<Object>;
static PANEL: Stock = Stock::new("gs_inv_panel.gd", &["may_drop", "do_drop", "note_pickup"]);

fn success(value: &Variant) -> Variant {
    moderation::success(value.clone()).to_variant()
}
fn fail(code: &str, message: &str, detail: &str) -> Variant {
    moderation::fail(code, message, detail).to_variant()
}
fn ok(result: &Variant) -> bool {
    result
        .try_to::<Obj>()
        .is_ok_and(|result| result.get("ok").booleanize())
}
/// `int()` as the scripts have it: JSON gives whole numbers back as floats.
fn int(value: &Variant) -> i64 {
    match value.get_type() {
        VariantType::INT => value.to(),
        VariantType::FLOAT => value.to::<f64>() as i64,
        VariantType::BOOL => i64::from(value.booleanize()),
        VariantType::STRING | VariantType::STRING_NAME => value.stringify().to_int(),
        _ => 0,
    }
}

/// A manager's whole document as plain data.
pub(crate) fn document(manager: &mut Obj) -> VarDictionary {
    static MANAGER: Stock = Stock::new("gs_inv_manager.gd", &["to_dictionary"]);
    if MANAGER.own(manager) != 0 {
        return manager.call("to_dictionary", &[]).to();
    }
    manager
        .get("doc")
        .try_to::<Obj>()
        .map(|mut doc| record(&mut doc))
        .unwrap_or_default()
}
/// The document as plain data, through a game's own `to_dictionary` where it has one.
fn record(doc: &mut Obj) -> VarDictionary {
    static DOC: Stock = Stock::new("gs_inv_doc.gd", &["to_dictionary"]);
    if DOC.own(doc) != 0 {
        return doc.call("to_dictionary", &[]).to();
    }
    snapshot(doc)
}
/// `GSInvDoc.to_dictionary` itself. A cell goes out as two numbers: a `Vector2i` does
/// not survive JSON.
fn snapshot(doc: &Obj) -> VarDictionary {
    let mut bags = VarDictionary::new();
    for (id, held) in doc.get("containers").to::<VarDictionary>().iter_shared() {
        let Ok(bag) = held.try_to::<Obj>() else {
            continue;
        };
        let mut rows = VarDictionary::new();
        for (uid, value) in entries(&bag).iter_shared() {
            let mut row = value.to::<VarDictionary>().duplicate_deep();
            let at = cell(&row);
            row.set("cell", &varray![at.x, at.y]);
            rows.set(&uid.stringify(), &row);
        }
        let shape = if is_slots(&bag) { "slots" } else { "grid" };
        bags.set(
            &id.stringify(),
            &vdict! {
                "id" => &bag.get("id").stringify(), "shape" => shape,
                "entries" => &rows, "next_uid" => &bag.get("_next_uid")
            },
        );
    }
    let mut parents = VarDictionary::new();
    for (id, value) in doc.get("parents").to::<VarDictionary>().iter_shared() {
        let row = value.to::<VarDictionary>();
        let parent = row
            .get("parent")
            .map_or_else(GString::new, |v| v.stringify());
        let uid = row.get("uid").map_or(0, |v| int(&v));
        parents.set(&id.stringify(), &vdict! {"parent" => &parent, "uid" => uid});
    }
    vdict! {
        "containers" => &bags, "parents" => &parents,
        "max_depth" => &doc.get("max_depth"), "next_child" => &doc.get("_next_child")
    }
}

pub(crate) fn count_of(manager: &Obj, item: &StringName) -> i64 {
    static DOC: Stock = Stock::new("gs_inv_doc.gd", &["count_of"]);
    let Ok(mut doc) = manager.get("doc").try_to::<Obj>() else {
        return 0;
    };
    if DOC.own(&doc) != 0 {
        return doc.call("count_of", vslice![*item]).to();
    }
    doc_count(&doc, item)
}
fn doc_count(doc: &Obj, item: &StringName) -> i64 {
    static BAG: Stock = Stock::new("gs_inv_container.gd", &["count_of"]);
    doc.get("containers")
        .to::<VarDictionary>()
        .iter_shared()
        .filter_map(|(_, held)| held.try_to::<Obj>().ok())
        .map(|mut bag| {
            if BAG.own(&bag) != 0 {
                bag.call("count_of", vslice![*item]).to()
            } else {
                bag_count(&bag, item)
            }
        })
        .sum()
}
fn bag_count(bag: &Obj, item: &StringName) -> i64 {
    entries(bag)
        .iter_shared()
        .filter_map(|(_, entry)| entry.try_to::<VarDictionary>().ok())
        .filter(|row| name(row, "item") == *item)
        .map(|row| count(&row))
        .sum()
}

/// Whether a drop would be accepted; `None` when a game's own script has to say.
fn legal(panel: &Obj, data: &VarDictionary, at: Vector2i) -> Option<bool> {
    if !PANEL.extends(panel) || PANEL.own(panel) & 1 != 0 {
        return None;
    }
    let Ok(manager) = panel.get("manager").try_to::<Obj>() else {
        return Some(false);
    };
    let Some(uid) = data.get("uid") else {
        return Some(false);
    };
    let op = ops::Op {
        kind: ops::MOVE,
        from: name(data, "from"),
        uid: int(&uid),
        to: panel.get("container_id").to(),
        at,
        rotated: data.get("rotated").is_some_and(|v| v.booleanize()),
        onto: 0,
        count: 1,
        item: StringName::default(),
    };
    ops::may_move(&manager, &op)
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
        vdict!{"uid"=>uid,"from"=>&from.stringify(),"item"=>&item.get("id").stringify(),"rotated"=>false}.to_variant()
    }
}
