// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Stock, num, obj};
use godot::classes::{Control, IControl, Input, InputEvent, InputEventKey, LineEdit};
use godot::global::MouseButton;
use godot::prelude::*;

static PLAYLOT: Stock = Stock::new("playlot_browser.gd", &[]);
static PROFILE: Stock = Stock::new("playlot_profile_screen.gd", &[]);
static HUNGRY: Stock = Stock::new("hungry_browser.gd", &[]);
static BROWSER: Stock = Stock::new("gs_browser.gd", &["refresh_known", "is_refreshing"]);

fn refresh(screen: &mut Obj, delta: f64) {
    let Some(mut browser) = obj(screen, "browser") else {
        return;
    };
    let since = num(screen, "_since_refresh") + delta;
    screen.set("_since_refresh", &since.to_variant());
    if since < 8.0 {
        return;
    }
    let stock = BROWSER.extends(&browser) && BROWSER.own(&browser) == 0;
    let active = if stock {
        browser.get("_refreshing").booleanize()
    } else {
        browser.call("is_refreshing", &[]).booleanize()
    };
    if active {
        return;
    }
    screen.set("_since_refresh", &0.0f64.to_variant());
    #[cfg(feature = "net_core")]
    if stock {
        crate::gs_net::browser::refresh_known(&mut browser);
        return;
    }
    browser.call("refresh_known", &[]);
}

pub(super) fn process(screen: &mut Obj, delta: f64) {
    if PLAYLOT.extends(screen) && screen.get("visible").booleanize() {
        refresh(screen, delta);
    } else if PROFILE.extends(screen)
        && screen.get("_resync").booleanize()
        && crate::any_dict::element(&screen.get("_pending")).is_empty()
        && !Input::singleton().is_mouse_button_pressed(MouseButton::LEFT)
    {
        screen.set("_resync", &false.to_variant());
        screen.call("_sync_form", &[]);
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimBrowserScreenNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimBrowserScreenNode {
    fn process(&mut self, delta: f64) {
        if self.base().is_visible() {
            let mut screen = self.to_gd().upcast::<Object>();
            let _free = self.base_mut();
            if HUNGRY.extends(&screen) {
                refresh(&mut screen, delta);
            }
        }
    }
}

pub(super) fn search(control: Gd<Control>, event: Gd<InputEvent>) {
    static SPAWN: Stock = Stock::new("playlot_spawn_menu_base.gd", &[]);
    let owner = control.clone().upcast::<Object>();
    if !SPAWN.extends(&owner) || !owner.get("is_top").booleanize() {
        return;
    }
    let Ok(key) = event.try_cast::<InputEventKey>() else {
        return;
    };
    if !key.is_pressed() || key.is_echo() || key.get_physical_keycode() != godot::global::Key::SLASH
    {
        return;
    }
    if let Ok(mut search) = owner.get("_search_box").try_to::<Gd<LineEdit>>() {
        search.grab_focus();
        search.select_all();
    }
    if let Some(mut vp) = control.get_viewport() {
        vp.set_input_as_handled();
    }
}
