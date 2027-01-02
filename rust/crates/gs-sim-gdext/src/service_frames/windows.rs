//! Console and profiler input, pointer capture, scroll restoration and slide animation.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::{
    CanvasLayer, Control, ICanvasLayer, IControl, Input, InputEvent, InputEventKey,
    InputEventMouseMotion, InputMap, Os, input::MouseMode,
};
use godot::global::Key;
use godot::prelude::*;

type Obj = Gd<Object>;

fn handled(node: &Gd<Node>) {
    if let Some(mut viewport) = node.get_viewport() {
        viewport.set_input_as_handled();
    }
}

fn show(node: &mut Gd<Node>, opening: bool, toggle: bool) {
    static CONSOLE: Stock = Stock::new(
        "gs_console_controller.gd",
        &["toggle", "open", "close", "_apply_pause"],
    );
    let own = CONSOLE.own(node);
    if toggle && own & 1 != 0 {
        node.call("toggle", &[]);
        return;
    }
    if own & (if opening { 2 } else { 4 }) != 0 {
        node.call(if opening { "open" } else { "close" }, &[]);
        return;
    }
    node.set("_open", &opening.to_variant());
    if own & 8 != 0 {
        node.call("_apply_pause", vslice![opening]);
    } else if obj(&node.clone().upcast(), "config").is_some_and(|c| !flag(&c, "runs_while_open"))
        && let Some(mut tree) = node.get_tree_or_null()
    {
        if opening && !tree.is_paused() {
            tree.set_pause(true);
            node.set("_paused_by_us", &true.to_variant());
        } else if !opening && node.get("_paused_by_us").booleanize() {
            tree.set_pause(false);
            node.set("_paused_by_us", &false.to_variant());
        }
    }
    node.emit_signal("visibility_changed", vslice![opening]);
}

fn console(node: &mut Gd<Node>, event: Gd<InputEvent>) {
    if !node.get("enabled").booleanize() {
        return;
    }
    let Some(config) = obj(&node.clone().upcast(), "config") else {
        return;
    };
    let action = config.get("open_action").to::<StringName>();
    let open = node.get("_open").booleanize();
    if action != StringName::default()
        && InputMap::singleton().has_action(&action)
        && event.is_action_pressed(&action)
    {
        show(node, !open, true);
        handled(node);
        return;
    }
    let Ok(key) = event.try_cast::<InputEventKey>() else {
        return;
    };
    if !key.is_pressed() || key.is_echo() {
        return;
    }
    let physical = key.get_physical_keycode();
    let alternate = whole(&config, "alternate_physical_key");
    if physical.ord() as i64 == whole(&config, "open_physical_key")
        || alternate != 0 && physical.ord() as i64 == alternate
    {
        show(node, !open, true);
        handled(node);
    } else if open && flag(&config, "escape_closes") && physical == Key::ESCAPE {
        show(node, false, false);
        handled(node);
    }
}

fn panel(control: &mut Gd<Control>, delta: f64) {
    static PANEL: Stock = Stock::new("gs_console_panel.gd", &["_cfg", "_height", "_layout"]);
    let root_obj = &control.clone().upcast::<Object>();
    let own = PANEL.own(root_obj);
    let cfg = if own & 1 != 0 {
        control.call("_cfg", &[]).try_to::<Obj>().ok()
    } else {
        crate::game_frame::obj(root_obj, "controller")
            .and_then(|c| crate::game_frame::obj(&c, "config"))
    };
    let snap = whole(&control.clone().upcast(), "_snap");
    if snap > 0
        && let Some(mut bar) = crate::game_frame::obj(&control.clone().upcast(), "_bar")
    {
        let follow = control.get("_follow").booleanize();
        let restore = num(&control.clone().upcast(), "_restore_to");
        let max = num(&bar, "max_value");
        if follow {
            bar.set("value", &max.to_variant());
        } else if restore >= 0.0 {
            bar.set("value", &restore.min(max).to_variant());
        }
        control.set("_snap", &(snap - 1).to_variant());
        if snap == 1 {
            control.set("_restore_to", &(-1.0).to_variant());
            if follow {
                let value = num(&bar, "max_value").to_variant();
                bar.set("value", &value);
            }
        }
    }
    let y = num(&control.clone().upcast(), "_current_y");
    let target = num(&control.clone().upcast(), "_target_y");
    let moving = (y - target).abs() >= (0.00001 * y.abs()).max(0.00001);
    if moving {
        let fraction = cfg
            .as_ref()
            .map_or(0.45, |c| num(c, "height_fraction"))
            .clamp(0.15, 0.95);
        let height = if own & 2 != 0 {
            control.call("_height", &[]).to::<f64>()
        } else {
            f64::from(control.get_size().y) * fraction
        };
        let time = cfg
            .as_ref()
            .map_or(0.12, |c| num(c, "slide_seconds"))
            .max(0.001);
        let step = height * delta / time;
        let next = if (target - y).abs() <= step {
            target
        } else {
            y + step * (target - y).signum()
        };
        control.set("_current_y", &next.to_variant());
        if own & 4 != 0 {
            control.call("_layout", &[]);
        } else if let Some(mut root) = obj(&control.clone().upcast(), "_root") {
            root.set("offset_top", &next.to_variant());
            root.set("offset_bottom", &(next + height).to_variant());
        }
        control.set_visible(true);
    } else if !control.is_visible() || target < 0.0 {
        control.set_visible(target >= 0.0);
    }
    if !moving && whole(&control.clone().upcast(), "_snap") == 0 {
        control.set_process(false);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimConsoleControllerNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimConsoleControllerNode {
    fn input(&mut self, event: Gd<InputEvent>) {
        let mut node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        console(&mut node, event);
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimConsolePanelNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimConsolePanelNode {
    fn process(&mut self, delta: f64) {
        let mut control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        panel(&mut control, delta);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimProfilerNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimProfilerNode {
    fn input(&mut self, event: Gd<InputEvent>) {
        let mut node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if event
            .is_action_pressed_ex("profiler_menu")
            .exact_match(true)
            .done()
        {
            handled(&node);
            node.call("toggle_menu", &[]);
        } else if event
            .is_action_pressed_ex("profiler_capture")
            .exact_match(true)
            .done()
        {
            handled(&node);
            let result = node.call("toggle_capture", &[]);
            if let Ok(res) = result.try_to::<Obj>()
                && !flag(&res, "ok")
                && let Some(error) = obj(&res, "error")
            {
                godot_warn!("Capture: {}", error.get("message").stringify());
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimProfilerTicksNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimProfilerTicksNode {
    fn physics_process(&mut self, _delta: f64) {
        if let Ok(mut stamps) = self
            .base()
            .get("_stamps")
            .try_to::<Gd<crate::tick_stamps::GSSimTickStamps>>()
        {
            stamps.bind_mut().end();
        }
    }
}

fn window(node: &mut Gd<CanvasLayer>, event: Gd<InputEvent>) {
    if !node.get("_open").booleanize() {
        return;
    }
    static WIN: Stock = Stock::new("gs_profiler_window.gd", &["_apply_opacity", "close_menu"]);
    if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>()
        && let Some(mut frame) =
            obj(&node.clone().upcast(), "_frame").and_then(|v| v.try_cast::<Control>().ok())
    {
        let over = frame
            .get_global_rect()
            .contains_point(motion.get_position());
        if over != node.get("_hovered").booleanize() {
            node.set("_hovered", &over.to_variant());
            if WIN.own(node) & 1 != 0 {
                node.call("_apply_opacity", &[]);
            } else if let Some(cfg) =
                obj(&node.clone().upcast(), "profiler").and_then(|p| obj(&p, "config"))
            {
                let alpha = num(&cfg, "window_opacity");
                let mut color = frame.get_modulate();
                color.a = if over && alpha < 0.25 {
                    1.0
                } else {
                    alpha as f32
                };
                frame.set_modulate(color);
            }
        }
    }
    if event.is_action_pressed("ui_cancel") {
        handled(&node.clone().upcast());
        if WIN.own(node) & 2 != 0 {
            node.call("close_menu", &[]);
            return;
        }
        node.set("_open", &false.to_variant());
        if Os::singleton().get_name() != "Web" {
            Input::singleton()
                .set_mouse_mode(MouseMode::from_ord(node.get("_mouse_before").to::<i32>()));
        }
        node.emit_signal("pointer_mode_changed", vslice![false]);
        node.queue_free();
    }
}

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimProfilerWindowNode {
    base: Base<CanvasLayer>,
}
#[godot_api]
impl ICanvasLayer for GSSimProfilerWindowNode {
    fn input(&mut self, event: Gd<InputEvent>) {
        let mut node = self.to_gd().upcast::<CanvasLayer>();
        let _free = self.base_mut();
        window(&mut node, event);
    }
}

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimProfilerCatalogNode {
    base: Base<CanvasLayer>,
}
#[godot_api]
impl ICanvasLayer for GSSimProfilerCatalogNode {
    fn unhandled_key_input(&mut self, event: Gd<InputEvent>) {
        if event.is_action_pressed("ui_cancel") {
            let mut node = self.to_gd().upcast::<Node>();
            let _free = self.base_mut();
            node.queue_free();
            handled(&node);
        }
    }
}
