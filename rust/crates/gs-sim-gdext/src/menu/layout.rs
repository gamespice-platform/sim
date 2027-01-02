//! HUD layout editing. The target supplies the live geometry and movement hooks.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::{
    Control, IControl, InputEvent, InputEventMouseButton, InputEventMouseMotion, Json,
};
use godot::global::{HorizontalAlignment, MouseButton};
use godot::prelude::*;

type Obj = Gd<Object>;
static EDITOR: Stock = Stock::new("gs_menu_layout_editor.gd", &["piece_at", "_save"]);

fn rect(target: &mut Obj, id: &Variant) -> Rect2 {
    target
        .call("element_rect", std::slice::from_ref(id))
        .try_to()
        .unwrap_or_default()
}

fn at(editor: &mut Obj, target: &mut Obj, point: Vector2) -> StringName {
    if EDITOR.own(editor) & 1 != 0 {
        return editor.call("piece_at", &[point.to_variant()]).to();
    }
    let mut best = StringName::default();
    let mut area = f32::INFINITY;
    for (id, _) in crate::any_dict::element(&editor.get("pieces")).iter_shared() {
        let bounds = rect(target, &id).grow(6.0);
        let size = bounds.size.x * bounds.size.y;
        if bounds.contains_point(point) && size < area {
            best = id.to();
            area = size;
        }
    }
    best
}

fn save(editor: &mut Obj, target: &Obj) {
    if EDITOR.own(editor) & 2 != 0 {
        editor.call("_save", &[]);
        return;
    }
    let positions = crate::any_dict::element(&target.get("positions"));
    let mut out = VarDictionary::new();
    for (key, value) in positions.iter_shared() {
        let pos = value.to::<Vector2>();
        let snap = |v: f32| (f64::from(v) * 10000.0).round() / 10000.0;
        out.set(&key.stringify(), &varray![snap(pos.x), snap(pos.y)]);
    }
    let text = if out.is_empty() {
        GString::new()
    } else {
        Json::stringify(&out.to_variant())
    };
    editor.emit_signal("saved", &[text.to_variant()]);
}

fn input(mut view: Gd<Control>, event: Gd<InputEvent>) {
    let mut editor = view.clone().upcast::<Object>();
    let Some(mut target) = obj(&editor, "target") else {
        return;
    };
    let drag = editor.get("_dragging").to::<StringName>();
    if let Ok(click) = event.clone().try_cast::<InputEventMouseButton>() {
        let point = click.get_position();
        match click.get_button_index() {
            MouseButton::LEFT => {
                if click.is_pressed() {
                    let id = at(&mut editor, &mut target, point);
                    editor.set("_dragging", &id.to_variant());
                    if !id.is_empty() {
                        let delta = rect(&mut target, &id.to_variant()).center() - point;
                        editor.set("_grab_offset", &delta.to_variant());
                    }
                } else if !drag.is_empty() {
                    editor.set("_dragging", &StringName::default().to_variant());
                    save(&mut editor, &target);
                }
                view.accept_event();
            }
            MouseButton::RIGHT if click.is_pressed() => {
                let id = at(&mut editor, &mut target, point);
                if !id.is_empty() {
                    target.call("reset_element", &[id.to_variant()]);
                    save(&mut editor, &target);
                }
                view.accept_event();
            }
            _ => {}
        }
    } else if let Ok(motion) = event.try_cast::<InputEventMouseMotion>() {
        let point = motion.get_position();
        if !drag.is_empty() {
            let pos = point + editor.get("_grab_offset").to::<Vector2>();
            target.call("move_element", vslice![drag, pos]);
            view.accept_event();
        }
        let id = at(&mut editor, &mut target, point);
        editor.set("_hover", &id.to_variant());
    } else {
        return;
    }
    view.queue_redraw();
}

fn draw(mut view: Gd<Control>) {
    let editor = view.clone().upcast::<Object>();
    let Some(mut target) = obj(&editor, "target") else {
        return;
    };
    let size = view.get_size();
    view.draw_rect(
        Rect2::new(Vector2::ZERO, size),
        Color::from_rgba(0., 0., 0., 0.18),
    );
    let font = view.get_theme_default_font();
    let moved = crate::any_dict::element(&target.get("positions"));
    let drag = editor.get("_dragging");
    let hover = editor.get("_hover");
    let accent = obj(&editor, "kit")
        .and_then(|kit| obj(&kit, "palette"))
        .map_or(Color::WHITE, |p| p.get("accent").to());
    for (id, label) in crate::any_dict::element(&editor.get("pieces")).iter_shared() {
        let bounds = rect(&mut target, &id);
        if bounds.size == Vector2::ZERO {
            continue;
        }
        let live = id == drag || id == hover;
        let edge = if live {
            accent
        } else {
            Color::from_rgba(1., 1., 1., 0.75)
        };
        let mut fill = edge;
        fill.a = if live { 0.12 } else { 0.06 };
        view.draw_rect(bounds.grow(4.0), fill);
        view.draw_rect_ex(bounds.grow(4.0), edge)
            .filled(false)
            .width(2.0)
            .done();
        if let Some(font) = &font {
            let suffix = if moved.contains_key(&id) {
                "  (moved)"
            } else {
                ""
            };
            let text = GString::from(&format!("{}{suffix}", label.stringify()));
            let width = font.get_string_size_ex(&text).font_size(14).done().x;
            let mut pos = Vector2::new(bounds.end().x + 12., bounds.position.y + 16.);
            if pos.x + width > size.x - 4. {
                pos.x = bounds.position.x - width - 12.;
            }
            view.call(
                "draw_string_outline",
                vslice![
                    *font,
                    pos,
                    text,
                    HorizontalAlignment::LEFT,
                    -1.0f32,
                    14i64,
                    4i64,
                    Color::from_rgba(0., 0., 0., 0.8)
                ],
            );
            view.draw_string_ex(font, pos, &text)
                .font_size(14)
                .modulate(edge)
                .done();
        }
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimMenuLayoutNode {
    base: Base<Control>,
}

#[godot_api]
impl IControl for GSSimMenuLayoutNode {
    fn process(&mut self, _delta: f64) {
        let mut view = self.to_gd().upcast::<Control>();
        if view.is_visible() {
            view.queue_redraw();
        }
    }
    fn draw(&mut self) {
        let view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        draw(view);
    }
    fn gui_input(&mut self, event: Gd<InputEvent>) {
        let view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        input(view, event);
    }
}
#[godot_api]
impl GSSimMenuLayoutNode {
    #[func(gd_self)]
    fn piece_at(this: Gd<Self>, point: Vector2) -> StringName {
        let _entered = crate::stock::entered(&this, "piece_at");
        let mut editor = this.upcast::<Object>();
        let Some(mut target) = obj(&editor, "target") else {
            return StringName::default();
        };
        at(&mut editor, &mut target, point)
    }
}
