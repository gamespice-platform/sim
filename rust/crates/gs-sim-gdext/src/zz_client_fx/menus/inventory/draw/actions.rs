//! The inventory's input signals. Never replace a row partway through
//! a drag. Recheck the current fitting before sending an attachment.
use super::{Item, ORDER, Obj, carried, fit, named, obj, refresh, text};
use godot::classes::{Button, ConfigFile, Control, InputEventMouseButton, Label, PopupMenu};
use godot::prelude::*;

fn refresh_now(menu: &mut Obj) {
    menu.set("_signature", &0i64.to_variant());
    refresh(menu);
}

pub(super) fn fitting(menu: &Obj, row: &Item) -> Option<Obj> {
    let callback = menu.get("fitting_fn").to::<Callable>();
    if callback
        .method_name()
        .is_some_and(|name| name == "_fitting_of")
        && let Some(mut client) = callback.object()
    {
        return fit(&mut client, &row.id, row.code);
    }
    callback.call(vslice![row.id, row.code]).try_to().ok()
}

pub(super) fn options(row: Option<&Item>, held: &StringName) -> Vec<(i64, String)> {
    let Some(row) = row else { return Vec::new() };
    let mut out = Vec::new();
    if row.slot == 0 {
        for key in 5..=9 {
            if row.key != key {
                out.push((key, format!("Key {key}")));
            }
        }
        if row.key > 0 {
            out.push((2, "Take off key".into()));
        }
        if row.count > 0 {
            out.push((1, "Drop".into()));
        }
    } else {
        if row.id != *held {
            out.push((0, "Equip".into()));
        }
        if row.slot != 1 {
            out.push((1, "Drop".into()));
        }
    }
    out
}

pub(super) fn act(menu: &mut Obj, action: i64, id: &StringName) {
    match action {
        0 => {
            menu.emit_signal("equip_requested", vslice![*id]);
        }
        1 => {
            menu.emit_signal("drop_requested", vslice![*id]);
        }
        _ => {
            menu.emit_signal(
                "assign_requested",
                vslice![*id, if action == 2 { 0 } else { action }],
            );
        }
    }
    refresh_now(menu);
}

pub(super) fn fit_item(
    menu: &mut Obj,
    id: &StringName,
    mount: &StringName,
    attachment: &StringName,
) {
    let state = menu.get("_state").to::<VarDictionary>();
    if let Some(row) = carried(menu, &state).iter().find(|row| row.id == *id)
        && let Some(fit) = fitting(menu, row)
        && text(crate::zz_asks::dict(&fit, "_fitted").get(mount)) != *attachment
    {
        menu.emit_signal("fit_requested", vslice![*id, *mount, *attachment]);
    }
    refresh_now(menu);
}

fn select(menu: &mut Obj, id: &StringName) {
    menu.set("_selected", &id.to_variant());
    refresh_now(menu);
}

fn popup(menu: &mut Obj, id: &StringName) {
    let Some(mut popup) = obj(menu, "_popup").and_then(|v| v.try_cast::<PopupMenu>().ok()) else {
        return;
    };
    let Ok(mut control) = menu.clone().try_cast::<Control>() else {
        return;
    };
    control.accept_event();
    select(menu, id);
    menu.set("_popup_for", &id.to_variant());
    popup.clear();
    let state = menu.get("_state").to::<VarDictionary>();
    let rows = carried(menu, &state);
    let row = rows.iter().find(|item| item.id == *id);
    let options = options(row, &text(state.get("held")));
    if options.is_empty() {
        return;
    }
    for (action, title) in options {
        popup
            .add_item_ex(&GString::from(&title))
            .id(action as i32)
            .done();
    }
    let at = control.get_screen_transform() * control.get_local_mouse_position();
    popup.set_position(Vector2i::new(at.x as i32, at.y as i32));
    popup.reset_size();
    popup.popup();
}

fn can_drop(id: &StringName, on: &str) -> bool {
    if on == "pack" {
        return named(id).is_some();
    }
    if let Some(target) = on.strip_prefix("row:") {
        return id.to_string() != target;
    }
    let Some(slot) = on.strip_prefix("slot:").and_then(|n| n.parse::<i64>().ok()) else {
        return false;
    };
    if named(id).is_some() {
        (5..=9).contains(&slot)
    } else {
        (1..=4).contains(&slot)
    }
}

fn reorder(menu: &Obj, items: &[Item], id: &StringName, target: &str) {
    let mut ids: Vec<GString> = items
        .iter()
        .filter(|row| row.count > 0)
        .map(|row| GString::from(&row.id))
        .collect();
    let to = ids
        .iter()
        .position(|name| name == &GString::from(target))
        .unwrap_or(0);
    let name = GString::from(id);
    ids.retain(|old| old != &name);
    ids.insert(to.min(ids.len()), name);
    let mut order = menu.get("_order").to::<Array<GString>>();
    order.clear();
    for id in &ids {
        order.push(id);
    }
    let mut file = ConfigFile::new_gd();
    file.set_value(
        "inventory",
        "order",
        &PackedStringArray::from(ids).to_variant(),
    );
    file.save(ORDER);
}

fn drop_item(menu: &mut Obj, id: &StringName, on: &str) {
    let state = menu.get("_state").to::<VarDictionary>();
    let items = carried(menu, &state);
    menu.set("_selected", &id.to_variant());
    if on == "pack" {
        menu.emit_signal("assign_requested", vslice![*id, 0]);
    } else if let Some(target) = on.strip_prefix("row:") {
        reorder(menu, &items, id, target);
    } else if let Some(key) = on.strip_prefix("slot:").and_then(|n| n.parse::<i64>().ok()) {
        if named(id).is_some() || !items.iter().any(|item| item.id == *id && item.key == key) {
            menu.emit_signal("assign_requested", vslice![*id, key]);
        } else {
            menu.emit_signal("equip_requested", vslice![*id]);
        }
    }
    menu.set("_signature", &0i64.to_variant());
    if let Some(mut preview) = obj(menu, "_preview") {
        preview.call_deferred("refresh_menu", vslice![*menu]);
    }
}

fn dragged(data: &Variant) -> Option<StringName> {
    data.try_to::<VarDictionary>()
        .ok()?
        .get("zz_inv")?
        .try_to_relaxed()
        .ok()
}

pub(super) fn drag(menu: &Obj, control: &mut Gd<Control>, id: &StringName, on: &str) {
    let owner = menu.clone();
    let item = id.clone();
    let source = Callable::from_fn("inventory_drag", move |_| {
        if item.is_empty() || !owner.is_instance_valid() {
            return Ok(Variant::nil());
        }
        let Ok(mut control) = owner.clone().try_cast::<Control>() else {
            return Ok(Variant::nil());
        };
        let state = owner.get("_state").to::<VarDictionary>();
        let rows = carried(&owner, &state);
        let Some(row) = rows.iter().find(|row| row.id == item) else {
            return Ok(Variant::nil());
        };
        let mut label = Label::new_alloc();
        label.set_text(&row.title(&owner));
        if let Some(look) = obj(&owner, "_look") {
            label.add_theme_color_override("font_color", look.get("accent").to());
        }
        control.set_drag_preview(&label);
        Ok(vdict! {"zz_inv"=>&item}.to_variant())
    });
    let target = on.to_owned();
    let can = Callable::from_fn("inventory_can_drop", move |args| {
        let result = args
            .get(1)
            .and_then(|data| dragged(data))
            .is_some_and(|id| can_drop(&id, &target));
        Ok(result.to_variant())
    });
    let owner = menu.clone();
    let target = on.to_owned();
    let drop = Callable::from_fn("inventory_drop", move |args| {
        if owner.is_instance_valid()
            && let Some(id) = args.get(1).and_then(|data| dragged(data))
            && can_drop(&id, &target)
        {
            drop_item(&mut owner.clone(), &id, &target);
        }
        Ok(Variant::nil())
    });
    control.set_drag_forwarding(&source, &can, &drop);
}

pub(super) fn wire(menu: &Obj, button: &mut Gd<Button>, id: &StringName, target: &str) {
    drag(menu, &mut button.clone().upcast(), id, target);
    if id.is_empty() {
        return;
    }
    let owner = menu.clone();
    let chosen = id.clone();
    button.connect(
        "pressed",
        &Callable::from_fn("inventory_select", move |_| {
            if owner.is_instance_valid() {
                select(&mut owner.clone(), &chosen);
            }
            Ok(Variant::nil())
        }),
    );
    let owner = menu.clone();
    let chosen = id.clone();
    button.connect(
        "gui_input",
        &Callable::from_fn("inventory_popup", move |args| {
            if owner.is_instance_valid()
                && let Some(event) = args
                    .first()
                    .and_then(|v| v.try_to::<Gd<InputEventMouseButton>>().ok())
                && event.is_pressed()
                && event.get_button_index() == godot::global::MouseButton::RIGHT
            {
                popup(&mut owner.clone(), &chosen);
            }
            Ok(Variant::nil())
        }),
    );
}
