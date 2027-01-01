//! Trader tabs and cards. Keep the selection and scroll position across a
//! balance update. On a second click, buy only if the item is still available.
use super::{GSSimZzFrame, Obj, flag, int, obj, signature, state};
use godot::classes::{
    Button, Control, HBoxContainer, Label, Node, Script, TextureRect, VBoxContainer,
};
use godot::prelude::*;

const CATEGORIES: [(&str, &str); 5] = [
    ("weapons", "Weapons"),
    ("grenades", "Grenades"),
    ("ammo", "Ammo"),
    ("supplies", "Supplies"),
    ("entities", "Deployables"),
];

fn title(category: &GString) -> Option<&'static str> {
    CATEGORIES
        .iter()
        .find_map(|(id, title)| (category == &GString::from(*id)).then_some(*title))
}

fn text(item: &VarDictionary, key: &str) -> GString {
    item.get(key).map_or_else(GString::new, |v| v.stringify())
}

fn price(item: &VarDictionary) -> i64 {
    item.get("price")
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or_default()
}

fn script(menu: &Obj, key: &str) -> Option<Gd<Script>> {
    let mut current = menu.get_script()?;
    loop {
        if let Some(value) = current.get_script_constant_map().get(key) {
            return value.try_to().ok();
        }
        current = current.get_base_script()?;
    }
}

fn picture(menu: &Obj, rect: &mut Gd<TextureRect>, item: &VarDictionary) {
    let id = StringName::from(&text(item, "w"));
    if let Some(texture) = script(menu, "ZzWeaponPictures")
        .and_then(|s| crate::zz_client_fx::menus::pictures::texture(s, &id))
    {
        rect.set("texture", &texture.to_variant());
        rect.set("texture_filter", &4i64.to_variant());
        return;
    }
    let mut icons =
        script(menu, "ZzWeaponIcons").and_then(|s| s.get("shared").try_to::<Obj>().ok());
    let texture = icons
        .as_mut()
        .filter(|_| !id.is_empty())
        .and_then(|style| crate::icon_sheet::weapon(style, &id));
    let pixel = texture.is_some()
        && icons.is_some_and(|style| style.get("style").stringify() != "silhouette");
    rect.set("texture", &texture.to_variant());
    rect.set(
        "texture_filter",
        &(if pixel { 1i64 } else { 0 }).to_variant(),
    );
}

pub(super) fn warm(menu: &Obj, items: &Variant) {
    let Some(script) = script(menu, "ZzWeaponPictures") else {
        return;
    };
    for row in items.try_to::<VarArray>().unwrap_or_default().iter_shared() {
        if let Ok(item) = row.try_to::<VarDictionary>() {
            crate::zz_client_fx::menus::pictures::texture(
                script.clone(),
                &StringName::from(&text(&item, "w")),
            );
        }
    }
}

fn clear(container: &Obj) -> Gd<Node> {
    let mut node = container.clone().cast::<Node>();
    for mut child in node.get_children().iter_shared() {
        node.remove_child(&child);
        child.queue_free();
    }
    node
}

fn row_style(button: &mut Gd<Button>, menu: &Obj, key: &str, style: &str) {
    if let Some(style) = obj(menu, style) {
        button.add_theme_stylebox_override(key, &style.cast::<godot::classes::StyleBox>());
    }
}

fn label(look: &Obj, value: &GString, color: &str, size: i64) -> Gd<Label> {
    let mut label = Label::new_alloc();
    label.set_text(value);
    label.add_theme_color_override("font_color", look.get(color).to());
    if size != 0 {
        label.add_theme_font_size_override("font_size", size as i32);
    }
    label
}

fn card(menu: &Obj, look: &Obj, item: &VarDictionary, id: &GString) -> Gd<Button> {
    let why = state(menu, item);
    let cost = price(item);
    let pictured = !text(item, "w").is_empty();
    let mut row = Button::new_alloc();
    row.set_custom_minimum_size(Vector2::new(0., if pictured { 174. } else { 62. }));
    row.set("size_flags_horizontal", &3i64.to_variant());
    row.set("focus_mode", &2i64.to_variant());
    row_style(&mut row, menu, "hover", "_hover");
    row_style(&mut row, menu, "pressed", "_hover");
    let owner = menu.clone();
    let chosen = id.clone();
    row.connect(
        "pressed",
        &Callable::from_fn("trader_card", move |_| {
            if owner.is_instance_valid() {
                clicked(&mut owner.clone(), &chosen);
            }
            Ok(Variant::nil())
        }),
    );
    let mut inside = VBoxContainer::new_alloc();
    inside.set("alignment", &1i64.to_variant());
    inside.set("mouse_filter", &2i64.to_variant());
    inside.call("set_anchors_and_offsets_preset", vslice![15, 1, 6]);
    row.add_child(&inside);
    if pictured {
        let mut rect = TextureRect::new_alloc();
        rect.set_custom_minimum_size(Vector2::new(0., 116.));
        rect.set("expand_mode", &1i64.to_variant());
        rect.set("stretch_mode", &5i64.to_variant());
        rect.set("mouse_filter", &2i64.to_variant());
        picture(menu, &mut rect, item);
        inside.add_child(&rect);
    }
    let mut line = HBoxContainer::new_alloc();
    line.set("mouse_filter", &2i64.to_variant());
    inside.add_child(&line);
    let name = item
        .get("name")
        .map_or_else(|| id.clone(), |v| v.stringify());
    let mut named = label(look, &name, "text", 0);
    named.set("size_flags_horizontal", &3i64.to_variant());
    named.set("clip_text", &true.to_variant());
    line.add_child(&named);
    let color = if why.is_empty() && cost > int(menu, "money") {
        "danger"
    } else {
        "accent"
    };
    line.add_child(&label(
        look,
        &GString::from(&cost.to_string()),
        color,
        int(look, "font_size") + 3,
    ));
    if !why.is_empty() {
        inside.add_child(&label(look, &why, "text_dim", int(look, "font_size") - 2));
        row.set_modulate(Color::from_rgba(1., 1., 1., 0.55));
    }
    row
}

fn clicked(menu: &mut Obj, id: &GString) {
    if menu.get("selected").stringify() == *id && flag(menu, "visible") {
        let item = item(menu, id);
        if state(menu, &item).is_empty() && price(&item) <= int(menu, "money") {
            menu.emit_signal("buy_requested", vslice![*id]);
            return;
        }
    }
    select(menu, id);
}

fn item(menu: &Obj, id: &GString) -> VarDictionary {
    crate::zz_asks::list(menu, "items")
        .iter_shared()
        .filter_map(|v| v.try_to::<VarDictionary>().ok())
        .find(|it| text(it, "id") == *id)
        .unwrap_or_default()
}

fn set_label(menu: &Obj, key: &str, value: &GString) {
    if let Some(mut label) = obj(menu, key) {
        label.set("text", &value.to_variant());
    }
}

fn select(menu: &mut Obj, id: &GString) {
    menu.set("selected", &id.to_variant());
    let rows: VarDictionary = menu.get("_rows").to();
    for (key, row) in rows.iter_shared() {
        if let Ok(mut button) = row.try_to::<Gd<Button>>() {
            row_style(
                &mut button,
                menu,
                "normal",
                if key.stringify() == *id {
                    "_selected"
                } else {
                    "_normal"
                },
            );
        }
    }
    let (Some(mut rect), Some(mut buy), Some(look)) = (
        obj(menu, "_picture").and_then(|r| r.try_cast::<TextureRect>().ok()),
        obj(menu, "_buy"),
        obj(menu, "_look"),
    ) else {
        return;
    };
    let item = item(menu, id);
    if item.is_empty() {
        rect.set("texture", &Variant::nil());
        for key in ["_title", "_kind", "_body", "_price"] {
            set_label(menu, key, &GString::new());
        }
        buy.set("disabled", &true.to_variant());
        return;
    }
    picture(menu, &mut rect, &item);
    let visible = !rect.get("texture").is_nil();
    rect.set_visible(visible);
    let name = item
        .get("name")
        .map_or_else(|| id.clone(), |v| v.stringify());
    set_label(menu, "_title", &name);
    set_label(
        menu,
        "_kind",
        &GString::from(
            &title(&text(&item, "cat"))
                .unwrap_or_default()
                .to_uppercase(),
        ),
    );
    set_label(menu, "_body", &text(&item, "desc"));
    let cost = price(&item);
    set_label(menu, "_price", &GString::from(&format!("{cost} points")));
    let affordable = cost <= int(menu, "money");
    if let Some(mut label) = obj(menu, "_price") {
        label.call(
            "add_theme_color_override",
            vslice![
                "font_color",
                look.get(if affordable { "accent" } else { "danger" })
            ],
        );
    }
    let why = state(menu, &item);
    buy.set("disabled", &(!why.is_empty() || !affordable).to_variant());
    let caption = if !why.is_empty() {
        why
    } else if affordable {
        GString::from("Buy")
    } else {
        GString::from("Not enough points")
    };
    buy.set("text", &caption.to_variant());
}

fn tabs(menu: &Obj, look: &Obj, categories: &[GString], category: &GString) {
    let Some(tabs) = obj(menu, "_tabs") else {
        return;
    };
    let mut tabs = clear(&tabs);
    for name in categories {
        let mut button = Button::new_alloc();
        let caption = title(name)
            .map(GString::from)
            .unwrap_or_else(|| name.capitalize());
        button.set_text(&caption);
        button.add_theme_font_size_override("font_size", (int(look, "font_size") - 1) as i32);
        button.set("toggle_mode", &true.to_variant());
        button.set("button_pressed", &(name == category).to_variant());
        let owner = menu.clone();
        let name = name.clone();
        button.connect(
            "pressed",
            &Callable::from_fn("trader_tab", move |_| {
                if owner.is_instance_valid() {
                    let mut menu = owner.clone();
                    menu.set("category", &name.to_variant());
                    menu.set("selected", &GString::new().to_variant());
                    if let Some(mut scroll) = obj(&menu, "_scroll") {
                        scroll.set("scroll_vertical", &0i64.to_variant());
                    }
                    rebuild(&mut menu);
                }
                Ok(Variant::nil())
            }),
        );
        tabs.add_child(&button);
    }
}

pub(super) fn rebuild(menu: &mut Obj) {
    let (Some(look), Some(list), Some(mut scroll)) =
        (obj(menu, "_look"), obj(menu, "_list"), obj(menu, "_scroll"))
    else {
        return;
    };
    let items: Vec<VarDictionary> = crate::zz_asks::list(menu, "items")
        .iter_shared()
        .filter_map(|v| v.try_to().ok())
        .collect();
    let mut found = Vec::new();
    for item in &items {
        let category = text(item, "cat");
        if !found.contains(&category) {
            found.push(category);
        }
    }
    found.sort_by_key(|category| {
        CATEGORIES
            .iter()
            .position(|(key, _)| category == &GString::from(*key))
            .unwrap_or(CATEGORIES.len())
    });
    let mut category = menu.get("category").stringify();
    if !found.contains(&category) {
        category = found.first().cloned().unwrap_or_default();
        menu.set("category", &category.to_variant());
    }
    tabs(menu, &look, &found, &category);
    set_label(
        menu,
        "_money_label",
        &GString::from(&format!("{} points", int(menu, "money"))),
    );
    let position = scroll.get("scroll_vertical");
    let mut list = clear(&list);
    let mut rows: VarDictionary = menu.get("_rows").to();
    rows.clear();
    let mut first = GString::new();
    for item in items.iter().filter(|it| text(it, "cat") == category) {
        let id = text(item, "id");
        let button = card(menu, &look, item, &id);
        list.add_child(&button);
        rows.set(&id, &button);
        if first.is_empty() {
            first = id;
        }
    }
    let selected = menu.get("selected").stringify();
    select(
        menu,
        if !selected.is_empty() && rows.contains_key(&selected) {
            &selected
        } else {
            &first
        },
    );
    scroll.set_deferred("scroll_vertical", &position);
    let sig = signature(menu);
    menu.set("_signature", &sig.to_variant());
}

pub(super) fn focus(menu: &Obj) {
    let rows: VarDictionary = menu.get("_rows").to();
    let selected = menu.get("selected").stringify();
    if let Some(mut target) = rows
        .get(&selected)
        .and_then(|v| v.try_to::<Gd<Control>>().ok())
    {
        target.grab_focus();
    }
}
