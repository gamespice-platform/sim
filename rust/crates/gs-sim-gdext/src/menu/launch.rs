//! Frame callbacks of the native session, server watchdog, launch cover and start pages.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::input::MouseMode;
use godot::classes::{
    Button, CanvasLayer, ColorRect, Control, FileAccess, ICanvasLayer, IColorRect, IControl, INode,
    IScrollContainer, Input, InputEvent, InputEventMouseButton, Node, ScrollContainer, Time,
};
use godot::global::MouseButton;
use godot::prelude::*;

type Obj = Gd<Object>;
type Event = Gd<InputEvent>;

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimNativeSessionNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimNativeSessionNode {
    fn process(&mut self, _delta: f64) {
        let session = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if let Ok(mut leave) = session.get("_leave").try_to::<Gd<Button>>() {
            let shown = Input::singleton().get_mouse_mode() == MouseMode::VISIBLE;
            if shown != leave.is_visible() {
                leave.set_visible(shown);
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimNativeHostNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimNativeHostNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        let mut host = node.clone().upcast::<Object>();
        let elapsed = crate::game_frame::num(&host, "_since_check") + delta;
        let beat = host.get("_beat").stringify();
        if elapsed < 2.0 || beat.is_empty() {
            host.set("_since_check", &elapsed.to_variant());
            return;
        }
        host.set("_since_check", &0.0f64.to_variant());
        let age = Time::singleton().get_unix_time_from_system()
            - FileAccess::get_modified_time(&beat) as f64;
        if age > 30.0
            && let Some(mut tree) = node.get_tree_or_null()
        {
            godot_print!("The hosting game stopped answering; the server is stopping.");
            tree.quit();
        }
    }
}

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimNativeCoverNode {
    base: Base<CanvasLayer>,
}
#[godot_api]
impl ICanvasLayer for GSSimNativeCoverNode {
    fn process(&mut self, _delta: f64) {
        let mut layer = self.to_gd().upcast::<CanvasLayer>();
        let _free = self.base_mut();
        let mut cover = layer.clone().upcast::<Object>();
        if Time::singleton().get_ticks_msec() as i64 > whole(&cover, "_until") {
            layer.queue_free();
            return;
        }
        if flag(&cover, "_held") {
            return;
        }
        let Some(scene) = layer
            .get_tree_or_null()
            .and_then(|tree| tree.get_current_scene())
        else {
            return;
        };
        if scene.to_variant() == cover.get("_from") || !scene.is_node_ready() {
            return;
        }
        let frames = whole(&cover, "_frames") + 1;
        cover.set("_frames", &frames.to_variant());
        if frames > 2 {
            layer.queue_free();
        }
    }
}

#[derive(GodotClass)]
#[class(base=ScrollContainer,init)]
pub struct GSSimStartScrollNode {
    base: Base<ScrollContainer>,
}
#[godot_api]
impl IScrollContainer for GSSimStartScrollNode {
    fn process(&mut self, _delta: f64) {
        let mut scroll = self.to_gd().upcast::<ScrollContainer>();
        let _free = self.base_mut();
        if !scroll.is_visible_in_tree() || scroll.get_size().y <= 1.0 {
            return;
        }
        scroll.set_v_scroll(0);
        let frames = scroll.get("_frames").to::<i64>() + 1;
        scroll.set("_frames", &frames.to_variant());
        if frames >= 3 {
            scroll.set_follow_focus(true);
            scroll.set_process(false);
        }
    }
}

static OVERLAY: Stock = Stock::new("gs_start_overlay.gd", &["close", "_release"]);
fn close(panel: Gd<ColorRect>) {
    let mut owner = panel.clone().upcast::<Object>();
    if OVERLAY.own(&owner) & 1 != 0 {
        owner.call("close", &[]);
        return;
    }
    shut(panel);
}
/// The stock `close`; a menu that overrides only `_release` is still asked for it.
fn shut(mut panel: Gd<ColorRect>) {
    let mut owner = panel.clone().upcast::<Object>();
    if !panel.is_visible() {
        return;
    }
    panel.set_visible(false);
    if OVERLAY.own(&owner) & 2 != 0 {
        owner.call("_release", &[]);
    } else if let Ok(mut behind) = owner.get("_behind").try_to::<godot::builtin::AnyArray>() {
        for item in behind.iter_shared() {
            if let Ok(mut control) = item.try_to::<Gd<Control>>() {
                control.set("focus_behavior_recursive", &0i64.to_variant());
            }
        }
        behind.clear();
    }
    if let Ok(mut held) = owner.get("_held").try_to::<Gd<Control>>()
        && held.is_visible_in_tree()
    {
        held.grab_focus();
    }
    owner.set("_held", &Variant::nil());
    owner.emit_signal("closed", &[]);
}

#[derive(GodotClass)]
#[class(base=ColorRect,init)]
pub struct GSSimStartOverlayNode {
    base: Base<ColorRect>,
}
#[godot_api]
impl IColorRect for GSSimStartOverlayNode {
    fn input(&mut self, event: Event) {
        let panel = self.to_gd().upcast::<ColorRect>();
        let _free = self.base_mut();
        if panel.is_visible_in_tree() && event.is_action_pressed("ui_cancel") {
            if let Some(mut viewport) = panel.get_viewport() {
                viewport.set_input_as_handled();
            }
            close(panel);
        }
    }
    fn gui_input(&mut self, event: Event) {
        let mut panel = self.to_gd().upcast::<ColorRect>();
        let _free = self.base_mut();
        if let Ok(click) = event.try_cast::<InputEventMouseButton>()
            && click.is_pressed()
            && matches!(
                click.get_button_index(),
                MouseButton::LEFT | MouseButton::RIGHT
            )
        {
            panel.accept_event();
            close(panel);
        }
    }
}

#[godot_api]
impl GSSimStartOverlayNode {
    #[func(gd_self)]
    fn close(this: Gd<Self>) {
        shut(this.upcast());
    }
}

static MENU: Stock = Stock::new("gs_start_menu.gd", &["go_back", "_cancel", "_view"]);
fn back(menu: &mut Obj) {
    let id = menu.get("_current").stringify();
    if id.is_empty() {
        return;
    }
    let current = if MENU.own(menu) & 4 != 0 {
        menu.call("_view", &[id.to_variant()])
    } else {
        crate::any_dict::element(&menu.get("_pages"))
            .get(&id)
            .and_then(|page| crate::any_dict::element(&page).get("page"))
            .unwrap_or_default()
    };
    if let Ok(mut page) = current.try_to::<Obj>()
        && page.has_method("on_back")
        && page.call("on_back", &[]).booleanize()
    {
        return;
    }
    let mut history = menu.get("_back").to::<PackedStringArray>();
    let mut target = GString::new();
    if !history.is_empty() {
        target = history[history.len() - 1].clone();
        history.resize(history.len() - 1);
        menu.set("_back", &history.to_variant());
    }
    menu.call(
        "_show",
        &[
            target.to_variant(),
            VarDictionary::new().to_variant(),
            false.to_variant(),
        ],
    );
}

fn cancel(control: Gd<Control>, event: Event) {
    let mut menu = control.clone().upcast::<Object>();
    let hooks = MENU.own(&menu);
    if hooks & 2 != 0 {
        menu.call("_cancel", &[event.to_variant()]);
        return;
    }
    if control.is_visible_in_tree()
        && !menu.get("_current").stringify().is_empty()
        && event.is_action_pressed("ui_cancel")
    {
        if let Some(mut viewport) = control.get_viewport() {
            viewport.set_input_as_handled();
        }
        if hooks & 1 != 0 {
            menu.call("go_back", &[]);
        } else {
            back(&mut menu);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimStartMenuNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimStartMenuNode {
    fn unhandled_key_input(&mut self, event: Event) {
        let control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        cancel(control, event);
    }
    fn unhandled_input(&mut self, event: Event) {
        if event.is_class("InputEventKey") {
            return;
        }
        let control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        cancel(control, event);
    }
}
#[godot_api]
impl GSSimStartMenuNode {
    #[func(gd_self)]
    fn go_back(this: Gd<Self>) {
        back(&mut this.upcast());
    }
}
