//! Shared menu visibility, keyboard paging and the browser lock cooldown.
use super::{GSSimMenuNode, Obj, Stock, any, capture, flag, modal, obj, opened, scoreboard, whole};
use godot::classes::{Button, Input, InputMap, Label, Node, Os, Time, input::MouseMode};
use godot::global::Key;
use godot::prelude::*;

static MENU: Stock = Stock::new(
    "gs_menu.gd",
    &[
        "open",
        "open_help",
        "_on_opened",
        "_on_closed",
        "_notify",
        "_refresh_help_hint",
        "_refresh_leave",
    ],
);
static SCREEN: Stock = Stock::new("gs_menu_screen.gd", &["open", "close"]);
static HELP: Stock = Stock::new("gs_menu_help.gd", &["open", "close"]);
static PICKER: Stock = Stock::new(
    "gs_menu_picker.gd",
    &["key", "close", "pick", "at_row", "turn", "pages"],
);

fn notify(menu: &mut Obj) {
    if MENU.own(menu) & 16 != 0 {
        menu.call("_notify", &[]);
        return;
    }
    let now = any(menu);
    if MENU.own(menu) & 32 != 0 {
        menu.call("_refresh_help_hint", &[]);
    } else {
        let button = obj(menu, "menu_button");
        if let Some(mut button) = button.clone() {
            button.set("visible", &(!now).to_variant());
        }
        if let Some(mut hint) = obj(menu, "help_hint")
            && let Some(mut help) = obj(menu, "help")
        {
            let key = help.call("help_key_shown", &[]).stringify();
            if !key.is_empty()
                && let Ok(root) = hint.clone().try_cast::<Node>()
                && let Some(label) = root.find_child_ex("Key").owned(false).done()
                && let Some(mut label) = label
                    .get_child(0)
                    .and_then(|node| node.try_cast::<Label>().ok())
            {
                label.set_text(&key);
            }
            hint.set(
                "visible",
                &(!key.is_empty() && !now && button.is_none()).to_variant(),
            );
        }
    }
    if flag(menu, "_was_open") != now {
        menu.set("_was_open", &now.to_variant());
        menu.emit_signal("overlays_changed", vslice![now]);
    }
}

fn on_opened(menu: &mut Obj) {
    if MENU.own(menu) & 4 != 0 {
        menu.call("_on_opened", &[]);
        return;
    }
    menu.set(
        "_opened_msec",
        &(Time::singleton().get_ticks_msec() as i64).to_variant(),
    );
    menu.set("_lock_seen", &false.to_variant());
    menu.set("_capture_at_msec", &0i64.to_variant());
    if flag(menu, "manage_pointer") {
        menu.set("_was_captured", &false.to_variant());
        Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
    }
    notify(menu);
}

fn on_closed(menu: &mut Obj) {
    if any(menu) {
        return;
    }
    if flag(menu, "manage_pointer") && !modal(menu, false) {
        let now = Time::singleton().get_ticks_msec() as i64;
        let since = whole(menu, "_opened_msec").max(whole(menu, "_lock_lost_msec"));
        if Os::singleton().has_feature("web") && since > 0 && now < since + 1300 {
            menu.set("_capture_at_msec", &(since + 1300).to_variant());
        } else {
            capture(menu);
        }
    }
    notify(menu);
}

pub(super) fn show(menu: &mut Obj, page: &StringName) {
    if !MENU.extends(menu) || MENU.own(menu) & 1 != 0 {
        menu.call("open", vslice![*page]);
        return;
    }
    let Some(mut screen) = obj(menu, "screen") else {
        return;
    };
    if flag(menu, "leave_on_its_own") || MENU.own(menu) & 64 != 0 {
        menu.call("_refresh_leave", &[]);
    }
    for key in ["help", "picker", "layout_editor"] {
        if let Some(mut panel) = obj(menu, key).filter(|panel| opened(panel.clone())) {
            panel.set("visible", &false.to_variant());
        }
    }
    if let Some(mut board) = obj(menu, "scoreboard") {
        scoreboard::close(&mut board);
    }
    if !SCREEN.extends(&screen) || SCREEN.own(&screen) & 1 != 0 {
        screen.call("open", vslice![*page]);
    } else {
        if !flag(&screen, "_built") {
            screen.call("_ensure_built", &[]);
        }
        if !page.is_empty() {
            screen.set("_page", &page.to_variant());
        }
        screen.call("_rebuild_sidebar", &[]);
        let page = screen.get("_page");
        screen.call("_show_page", &[page]);
        screen.set("visible", &true.to_variant());
        if let Ok(mut resume) = screen.get("_resume").try_to::<Gd<Button>>() {
            resume.grab_focus();
        }
    }
    on_opened(menu);
}

pub(super) fn help(menu: &mut Obj) {
    if !MENU.extends(menu) || MENU.own(menu) & 2 != 0 {
        menu.call("open_help", &[]);
        return;
    }
    let Some(mut help) = obj(menu, "help") else {
        return;
    };
    if !HELP.extends(&help) || HELP.own(&help) & 1 != 0 {
        help.call("open", &[]);
    } else {
        if !flag(&help, "_built") {
            help.call("_ensure_built", &[]);
        }
        help.call("_rebuild", &[]);
        help.set("visible", &true.to_variant());
    }
    on_opened(menu);
}

pub(super) fn close(panel: &mut Obj) {
    if [&SCREEN, &HELP, &PICKER]
        .iter()
        .any(|stock| stock.extends(panel) && stock.own(panel) & 2 == 0)
    {
        if flag(panel, "visible") {
            panel.set("visible", &false.to_variant());
            panel.emit_signal("closed", &[]);
        }
    } else {
        panel.call("close", &[]);
    }
}

pub(super) fn picker(panel: &mut Obj, key: Key) {
    if !PICKER.extends(panel) || PICKER.own(panel) != 0 {
        panel.call("key", vslice![key]);
        return;
    }
    if key == Key::S && !panel.get("sort_label").stringify().is_empty() {
        panel.emit_signal("sort_clicked", &[]);
        return;
    }
    let code = key.ord();
    let digit = if (48..=57).contains(&code) {
        code - 48
    } else if (Key::KP_0.ord()..=Key::KP_9.ord()).contains(&code) {
        code - Key::KP_0.ord()
    } else {
        return;
    };
    let items = panel.get("items").to::<VarArray>();
    let page = whole(panel, "page");
    match digit {
        0 => close(panel),
        8 | 9 => {
            let total = items.len().div_ceil(7).max(1) as i64;
            let dest = (page + if digit == 8 { -1 } else { 1 }).clamp(0, total - 1);
            panel.set("page", &dest.to_variant());
            panel.call("_rebuild", &[]);
        }
        _ => {
            let Some(item) = items
                .get((page * 7 + i64::from(digit) - 1) as usize)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
            else {
                return;
            };
            let closes = flag(panel, "pick_closes");
            let id = item
                .get("id")
                .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
            panel.emit_signal("chosen", vslice![id]);
            if closes {
                close(panel);
            }
        }
    }
}

pub(crate) fn settings(settings: &mut Obj) {
    static SETTINGS: Stock = Stock::new("gs_menu_settings.gd", &["open"]);
    if !SETTINGS.extends(settings) || SETTINGS.own(settings) != 0 {
        settings.call("open", &[]);
        return;
    }
    if let Some(mut menu) = obj(settings, "menu")
        && !crate::input_gates::open(menu.clone())
    {
        show(&mut menu, &StringName::default());
    }
}

#[godot_api(secondary)]
impl GSSimMenuNode {
    #[func(gd_self)]
    fn _on_closed(this: Gd<Self>) {
        on_closed(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _on_opened(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_on_opened");
        on_opened(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _notify(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_notify");
        notify(&mut this.upcast());
    }
    #[func(gd_self)]
    fn open_menu(this: Gd<Self>, page: StringName) {
        let _entered = crate::stock::entered(&this, "open");
        show(&mut this.upcast(), &page);
    }
}
