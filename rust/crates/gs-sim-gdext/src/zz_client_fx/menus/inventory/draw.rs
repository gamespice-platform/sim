//! A snapshot of the carried rows drives the weight bar, numbered keys,
//! drag targets, context menu and fitted preview.
use super::{GSSimZzInventoryPreviewNode, Obj, catalogue, fit, int, obj, refresh, rows, weapons};
use godot::classes::{
    Button, ConfigFile, Control, HBoxContainer, HFlowContainer, Label, Node, PopupMenu,
    ProgressBar, Script, StyleBoxFlat, TextureRect, VBoxContainer,
};
use godot::prelude::*;
mod actions;

const ORDER: &str = "user://zz_inventory.cfg";
const TITLES: [&str; 9] = [
    "Melee", "Sidearm", "Primary", "Grenades", "Item", "Item", "Item", "Item", "Item",
];

fn named(id: &StringName) -> Option<&'static str> {
    match id.to_string().as_str() {
        "medkit" => Some("Med kit"),
        "pills" => Some("Pills"),
        _ => None,
    }
}

fn text(value: Option<Variant>) -> StringName {
    value.map_or_else(StringName::default, |v| StringName::from(&v.stringify()))
}
fn table(state: &VarDictionary, key: &str) -> VarDictionary {
    state
        .get(key)
        .map_or_else(VarDictionary::new, |v| crate::any_dict::element(&v))
}
fn number(value: Option<Variant>) -> f64 {
    value.map_or(0., |v| crate::game_frame::float(&v))
}
fn field(state: &VarDictionary, key: &str) -> f64 {
    number(state.get(key))
}

struct Item {
    id: StringName,
    slot: i64,
    key: i64,
    kg: f64,
    count: i64,
    code: i64,
}

impl Item {
    fn title(&self, menu: &Obj) -> GString {
        if let Some(name) = named(&self.id) {
            return GString::from(name);
        }
        let label = constant(menu, "ZzWeapons")
            .and_then(|s| crate::zz_asks::dict(&s.clone().upcast(), "_by_id").get(&self.id))
            .and_then(|v| v.try_to::<Obj>().ok())
            .map(|def| def.get("display_name").stringify());
        label
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| GString::from(&self.id).capitalize())
    }
}

fn carried(menu: &Obj, state: &VarDictionary) -> Vec<Item> {
    let assigned = table(state, "assigned");
    let moved = table(state, "moved");
    let mut items = Vec::new();
    for row in rows(&state.get("guns").unwrap_or_default()) {
        let row = rows(&row);
        if row.len() < 4 {
            continue;
        }
        let id = StringName::from(&row[0].stringify());
        let slot = row[1].to::<i64>();
        let key = moved.get(&id).map_or(
            match slot {
                4 => 3,
                5 => 4,
                n => n,
            },
            |v| v.to(),
        );
        items.push(Item {
            id,
            slot,
            key,
            kg: crate::game_frame::float(&row[2]),
            count: 1,
            code: row[3].to(),
        });
    }
    let counts = table(state, "counts");
    let weights = table(state, "iw");
    for name in ["medkit", "pills"] {
        let count = counts.get(name).map_or(0, |v| v.to::<i64>());
        let id = StringName::from(name);
        let key = assigned
            .iter_shared()
            .find_map(|(i, value)| (value.stringify() == name).then(|| i.to::<i64>()))
            .unwrap_or_default();
        if count > 0 || key > 0 {
            items.push(Item {
                id,
                slot: 0,
                key,
                kg: field(&weights, name) * count as f64,
                count,
                code: 0,
            });
        }
    }
    let order = menu.get("_order").to::<Array<GString>>();
    items.sort_by_key(|item| {
        order
            .iter_shared()
            .position(|name| name == GString::from(&item.id))
            .unwrap_or(usize::MAX)
    });
    items
}

fn constant(menu: &Obj, name: &str) -> Option<Gd<Script>> {
    let mut script = menu.get_script()?;
    loop {
        if let Some(value) = script.get_script_constant_map().get(name) {
            return value.try_to().ok();
        }
        script = script.get_base_script()?;
    }
}

fn clear(menu: &Obj, key: &str) -> Option<Gd<Node>> {
    let mut node = obj(menu, key)?.try_cast::<Node>().ok()?;
    for mut child in node.get_children().iter_shared() {
        node.remove_child(&child);
        child.queue_free();
    }
    Some(node)
}

fn label(look: &Obj, title: &str, colour: &str, size: i32) -> Gd<Label> {
    let mut label = Label::new_alloc();
    label.set_text(&GString::from(title));
    label.add_theme_color_override("font_color", look.get(colour).to());
    label.add_theme_font_size_override("font_size", size);
    label
}

fn button(look: &Obj, key: &str, title: &str, selected: bool) -> Gd<Button> {
    let mut button = Button::new_alloc();
    button.set_text(&GString::from(title));
    button.add_theme_font_size_override("font_size", int(look, "font_size") as i32 - 1);
    button.set_meta("key", &key.to_variant());
    button.set("toggle_mode", &true.to_variant());
    button.set_pressed_no_signal(selected);
    button.set("focus_mode", &2i64.to_variant());
    button
}

fn fill(bar: &mut Gd<ProgressBar>, look: &Obj, colour: Color, background: bool) {
    let mut box_ = StyleBoxFlat::new_gd();
    box_.set_bg_color(colour);
    box_.set_corner_radius_all(int(look, "radius_chip") as i32);
    bar.add_theme_stylebox_override(if background { "background" } else { "fill" }, &box_);
}

fn total(menu: &Obj, look: &Obj, state: &VarDictionary, kg: f64) {
    let Some(mut bar) = obj(menu, "_load").and_then(|b| b.try_cast::<ProgressBar>().ok()) else {
        return;
    };
    let limit = field(state, "l");
    let mut text = format!("{kg:.2} kg");
    let visible = state.get("on").is_some_and(|v| v.booleanize()) && limit > 0.;
    bar.set_visible(visible);
    if visible {
        let counted = field(state, "w");
        text.push_str(&format!("   load {counted:.1} / {limit:.1} kg"));
        bar.set_max(limit);
        bar.set_value(counted);
        fill(
            &mut bar,
            look,
            look.get(if counted > limit { "danger" } else { "good" })
                .to(),
            false,
        );
    }
    if let Some(mut title) = obj(menu, "_total") {
        title.set("text", &text.to_variant());
    }
}

fn slots(menu: &Obj, look: &Obj, items: &[Item], selected: &StringName, held: &StringName) {
    let Some(mut list) = clear(menu, "_slots") else {
        return;
    };
    for (i, title) in TITLES.iter().enumerate() {
        let key = i as i64 + 1;
        let there: Vec<_> = items.iter().filter(|item| item.key == key).collect();
        let item = there
            .iter()
            .find(|item| item.id == *held)
            .or_else(|| there.first())
            .copied();
        let mut text = title.to_string();
        let mut id = StringName::default();
        if let Some(item) = item {
            id = item.id.clone();
            text = item.title(menu).to_string();
            if item.slot == 0 {
                text.push_str(&format!(" x{}", item.count));
            } else if there.len() > 1 {
                text.push_str(&format!(" +{}", there.len() - 1));
            }
        }
        let target = format!("slot:{key}");
        let mut tile = button(
            look,
            &target,
            &format!("{key}  {text}"),
            !id.is_empty() && id == *selected,
        );
        tile.set("alignment", &0i64.to_variant());
        tile.set("clip_text", &true.to_variant());
        tile.set_custom_minimum_size(Vector2::new(0., 44.));
        if id.is_empty() {
            tile.set("toggle_mode", &false.to_variant());
            tile.add_theme_color_override("font_color", look.get("text_faint").to());
        }
        actions::wire(menu, &mut tile, &id, &target);
        list.add_child(&tile);
    }
}

fn picture(menu: &Obj, id: &StringName) -> Variant {
    if named(id).is_some() {
        return Variant::nil();
    }
    if let Some(image) = constant(menu, "ZzWeaponPictures")
        .and_then(|script| super::super::pictures::texture(script, id))
    {
        return image.to_variant();
    }
    let Some(mut icons) =
        constant(menu, "ZzWeaponIcons").and_then(|s| s.get("shared").try_to::<Obj>().ok())
    else {
        return Variant::nil();
    };
    icons.call("menu_texture", vslice![*id])
}

fn pack(
    menu: &Obj,
    look: &Obj,
    items: &[Item],
    selected: &StringName,
    held: &StringName,
    total: f64,
) {
    let Some(mut list) = clear(menu, "_pack") else {
        return;
    };
    let size = int(look, "font_size") as i32;
    for item in items.iter().filter(|item| item.count > 0) {
        let id = &item.id;
        let target = format!("row:{id}");
        let mut row = button(look, &target, "", id == selected);
        row.set_custom_minimum_size(Vector2::new(0., 66.));
        actions::wire(menu, &mut row, id, &target);
        list.add_child(&row);
        let mut line = HBoxContainer::new_alloc();
        line.call("set_anchors_and_offsets_preset", vslice![15, 1, 8]);
        line.add_theme_constant_override("separation", 10);
        line.set("mouse_filter", &2i64.to_variant());
        row.add_child(&line);
        let mut rect = TextureRect::new_alloc();
        rect.set("texture", &picture(menu, id));
        rect.set_custom_minimum_size(Vector2::new(92., 48.));
        rect.set("expand_mode", &1i64.to_variant());
        rect.set("stretch_mode", &5i64.to_variant());
        rect.set("texture_filter", &4i64.to_variant());
        rect.set("mouse_filter", &2i64.to_variant());
        line.add_child(&rect);
        let mut words = VBoxContainer::new_alloc();
        words.set("size_flags_horizontal", &3i64.to_variant());
        words.set("mouse_filter", &2i64.to_variant());
        line.add_child(&words);
        let mut title = item.title(menu).to_string();
        if item.slot == 0 {
            title.push_str(&format!(" x{}", item.count));
        }
        if item.key > 0 {
            title = format!("[{}] {title}", item.key);
        }
        if id == held {
            title.push_str("  (in hand)");
        }
        let mut name = label(
            look,
            &title,
            if id == held { "accent" } else { "text" },
            size,
        );
        name.set("clip_text", &true.to_variant());
        words.add_child(&name);
        let mut weighed = HBoxContainer::new_alloc();
        weighed.add_theme_constant_override("separation", 8);
        weighed.set("mouse_filter", &2i64.to_variant());
        words.add_child(&weighed);
        let share = if total > 0. {
            item.kg / total * 100.
        } else {
            0.
        };
        let mut bar = ProgressBar::new_alloc();
        bar.set_custom_minimum_size(Vector2::new(0., 10.));
        bar.set("show_percentage", &false.to_variant());
        bar.set("mouse_filter", &2i64.to_variant());
        bar.set("size_flags_horizontal", &3i64.to_variant());
        bar.set("size_flags_vertical", &4i64.to_variant());
        fill(&mut bar, look, Color::from_rgba(0., 0., 0., 0.45), true);
        fill(&mut bar, look, look.get("accent").to(), false);
        bar.set_value(share);
        weighed.add_child(&bar);
        weighed.add_child(&label(
            look,
            &format!("{}%   {:.2} kg", share.round() as i64, item.kg),
            "text_dim",
            size - 2,
        ));
    }
}

fn chosen(menu: &mut Obj, look: &Obj, items: &[Item], selected: &StringName, held: &StringName) {
    let item = items.iter().find(|row| row.id == *selected);
    let name = item.map_or_else(|| GString::from("Nothing carried"), |item| item.title(menu));
    if let Some(mut title) = obj(menu, "_title") {
        title.set("text", &name.to_variant());
    }
    let weapon = item.filter(|row| row.slot > 0);
    let shown = weapon.or_else(|| items.iter().find(|row| row.id == *held && row.slot > 0));
    let fitting = shown.and_then(|row| actions::fitting(menu, row));
    if let Some(mut preview) = obj(menu, "_preview") {
        let avatar = menu.get("avatar_fn").to::<Callable>();
        let who = rows(&avatar.call(&[]));
        if who.len() == 3 {
            let id = shown.map_or_else(StringName::default, |row| row.id.clone());
            #[cfg(feature = "world_hold")]
            super::super::show(
                &mut preview,
                id,
                fitting.clone(),
                who[0].stringify(),
                who[1].to(),
                who[2].to(),
            );
            #[cfg(not(feature = "world_hold"))]
            preview.call("show_weapon", vslice![id, fitting, who[0], who[1], who[2]]);
        }
    }
    let Some(mut controls) = clear(menu, "_actions") else {
        return;
    };
    let Some(mut mounts) = clear(menu, "_fits") else {
        return;
    };
    for (action, text) in actions::options(item, held) {
        let mut button = button(look, &format!("act:{action}"), &text, false);
        let owner = menu.clone();
        let id = selected.clone();
        button.connect(
            "pressed",
            &Callable::from_fn("inventory_action", move |_| {
                if owner.is_instance_valid() {
                    actions::act(&mut owner.clone(), action, &id);
                }
                Ok(Variant::nil())
            }),
        );
        controls.add_child(&button);
    }
    let (Some(row), Some(fitting)) = (weapon, fitting) else {
        return;
    };
    let Some(client) = menu.get("state_fn").to::<Callable>().object() else {
        return;
    };
    let Some(weapons) = weapons(&client) else {
        return;
    };
    let Some(def) = crate::zz_asks::dict(&weapons, "_by_id")
        .get(&row.id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    let Some(mut cat) = catalogue(&weapons) else {
        return;
    };
    let choices = crate::gs_weapon::fitting::choices(&mut cat, &def);
    let mut choices: Vec<_> = choices
        .iter_shared()
        .filter_map(|(mount, ids)| {
            let ids = rows(&ids);
            (!ids.is_empty()).then(|| (mount.to::<StringName>(), ids))
        })
        .collect();
    choices.sort_by_key(|(mount, _)| mount.to_string());
    let size = int(look, "font_size") as i32;
    if choices.is_empty() {
        mounts.add_child(&label(
            look,
            "Nothing fits this weapon.",
            "text_faint",
            size,
        ));
    }
    let fitted = crate::zz_asks::dict(&fitting, "_fitted");
    let attachments = crate::zz_asks::dict(&cat, "_by_id");
    for (mount, ids) in choices {
        mounts.add_child(&label(
            look,
            &GString::from(&mount).capitalize().to_string(),
            "text_dim",
            size - 2,
        ));
        let mut line = HFlowContainer::new_alloc();
        mounts.add_child(&line);
        let current = text(fitted.get(&mount));
        for id in std::iter::once(StringName::default())
            .chain(ids.iter().map(|v| StringName::from(&v.stringify())))
        {
            let att = attachments.get(&id).and_then(|v| v.try_to::<Obj>().ok());
            let caption = att.as_ref().map_or_else(
                || "None".to_owned(),
                |att| {
                    let display = att.get("display_name").stringify();
                    if display.is_empty() {
                        id.to_string()
                    } else {
                        display.to_string()
                    }
                },
            );
            let mut button = button(look, &format!("fit:{mount}:{id}"), &caption, id == current);
            if let Some(att) = att {
                let tooltip = menu.call(
                    "_stats",
                    vslice![cat, def, fitting, mount, id, att.get("description")],
                );
                button.set("tooltip_text", &tooltip);
            }
            let owner = menu.clone();
            let chosen = selected.clone();
            let mount = mount.clone();
            button.connect(
                "pressed",
                &Callable::from_fn("inventory_fit", move |_| {
                    if owner.is_instance_valid() {
                        actions::fit_item(&mut owner.clone(), &chosen, &mount, &id);
                    }
                    Ok(Variant::nil())
                }),
            );
            line.add_child(&button);
        }
    }
}

pub(super) fn rebuild(menu: &mut Obj, state: &VarDictionary) {
    let Some(look) = obj(menu, "_look") else {
        return;
    };
    let Some(control) = menu.clone().try_cast::<Control>().ok() else {
        return;
    };
    let keep = control
        .get_viewport()
        .and_then(|v| v.gui_get_focus_owner())
        .filter(|c| c.has_meta("key"))
        .map(|c| c.get_meta("key"));
    let items = carried(menu, state);
    let held = text(state.get("held"));
    let mut selected = menu.get("_selected").to::<StringName>();
    let has = |key: &StringName| items.iter().any(|item| item.id == *key && item.count > 0);
    if !has(&selected) {
        selected = if has(&held) {
            held.clone()
        } else {
            items
                .iter()
                .find(|row| row.count > 0)
                .map_or_else(StringName::default, |row| row.id.clone())
        };
        menu.set("_selected", &selected.to_variant());
    }
    let kg = items.iter().map(|row| row.kg).sum();
    total(menu, &look, state, kg);
    slots(menu, &look, &items, &selected, &held);
    pack(menu, &look, &items, &selected, &held, kg);
    chosen(menu, &look, &items, &selected, &held);
    if let Some(keep) = keep {
        for child in control
            .find_children_ex("*")
            .type_("Button")
            .owned(false)
            .done()
            .iter_shared()
        {
            if child.has_meta("key")
                && child.get_meta("key") == keep
                && let Ok(mut button) = child.try_cast::<Button>()
            {
                button.grab_focus();
                break;
            }
        }
    }
}

#[godot_api(secondary)]
impl GSSimZzInventoryPreviewNode {
    #[func]
    pub(super) fn load_order(menu: Obj) {
        let mut file = ConfigFile::new_gd();
        if file.load(ORDER) != godot::global::Error::OK {
            return;
        }
        let order = file
            .get_value("inventory", "order")
            .try_to::<PackedStringArray>()
            .unwrap_or_default();
        let mut stored = menu.get("_order").to::<Array<GString>>();
        stored.clear();
        for id in order.as_slice() {
            stored.push(id);
        }
    }
    #[func]
    fn popup_action(action: i64, mut menu: Obj) {
        let id = menu.get("_popup_for").to::<StringName>();
        actions::act(&mut menu, action, &id);
    }
    #[func]
    fn pack_drag(menu: Obj, mut target: Gd<Control>) {
        actions::drag(&menu, &mut target, &StringName::default(), "pack");
    }
}
