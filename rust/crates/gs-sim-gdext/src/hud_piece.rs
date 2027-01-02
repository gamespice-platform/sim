//! The common HUD cover check with a native path for animated down markers.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod animation;
pub(crate) mod ink;
mod labels;
pub(crate) mod marker;
mod paint;
pub(crate) mod pips;
mod slots;
pub(crate) mod touch;
mod vitals;
use godot::classes::{Control, Engine, IControl};
use godot::prelude::*;

const COVER: &str = "gs_hud_cover";

fn covered(piece: &mut Gd<Control>) -> bool {
    let Some(tree) = piece.get_tree_or_null() else {
        return false;
    };
    if !tree.has_group(COVER) {
        return false;
    }
    let mut mine = None;
    let mut inverse = Transform2D::IDENTITY;
    for node in tree.get_nodes_in_group(COVER).iter_shared() {
        let Ok(other) = node.try_cast::<Control>() else {
            continue;
        };
        if &other == piece || !other.is_visible_in_tree() || piece.is_ancestor_of(&other) {
            continue;
        }
        if mine.is_none() {
            inverse = piece.get_global_transform_with_canvas().affine_inverse();
            let footprint = paint::paint(piece, false)
                .unwrap_or_else(|| piece.call("footprint", &[]).try_to().unwrap_or_default());
            if !footprint.has_area() {
                return false;
            }
            mine = Some(footprint);
        }
        let rect = inverse
            * (other.get_global_transform_with_canvas()
                * Rect2::new(Vector2::ZERO, other.get_size()));
        if rect.has_area() && mine.is_some_and(|shape| shape.intersects(rect)) {
            return true;
        }
    }
    false
}

fn refresh(piece: &mut Gd<Control>) {
    static STOCK: crate::stock::Stock =
        crate::stock::Stock::new("gs_hud_piece.gd", &["refresh_cover"]);
    if STOCK.own(piece) != 0 {
        piece.call("refresh_cover", &[]);
        return;
    }
    // A piece that does not declare a cover mode is never covered.
    let Ok(mode) = piece.get("cover_mode").try_to::<i64>() else {
        return;
    };
    let hidden = mode != 0 && covered(piece);
    if piece.get("covered").booleanize() != hidden {
        piece.set("covered", &hidden.to_variant())
    }
    let alpha = if !hidden {
        1.0
    } else if mode == 1 {
        piece.get("cover_alpha").to::<f64>() as f32
    } else {
        0.0
    };
    let mut tint = piece.get_self_modulate();
    if tint.a != alpha {
        tint.a = alpha;
        piece.set_self_modulate(tint);
    }
}

fn downs(piece: &mut Gd<Control>, delta: f64) {
    let total = piece.get("_total").to::<i64>().max(0) as usize;
    let left = piece.get("_left").to::<i64>().max(0) as usize;
    let mut fill = piece.get("_fill").to::<Array<f64>>();
    while fill.len() < total {
        fill.push(1.0)
    }
    if fill.len() > total {
        fill.resize(total, 0.0)
    }
    let step = 1.0 - (-12.0 * delta).exp();
    let mut moving = false;
    for i in 0..total {
        let goal = if i < left { 1.0 } else { 0.0 };
        let old = fill.at(i);
        if (old - goal).abs() > 0.01 {
            fill.set(i, old + (goal - old) * step);
            moving = true;
        }
    }
    if moving {
        piece.queue_redraw()
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimHudPiece {
    base: Base<Control>,
}

#[godot_api]
impl IControl for GSSimHudPiece {
    fn input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let mut widget = self.to_gd().upcast::<Control>();
        if crate::gs_mobile::controls::stock(&widget, 1) {
            let _free = self.base_mut();
            crate::gs_mobile::controls::input(&mut widget, event);
            return;
        }
        let Ok(touch) = event.try_cast::<godot::classes::InputEventScreenTouch>() else {
            return;
        };
        if touch::BUTTONS.extends(&widget) {
            let _free = self.base_mut();
            touch::input(&mut widget, touch);
        }
    }
    fn draw(&mut self) {
        let mut piece = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if crate::gs_mobile::controls::stock(&piece, 2) {
            crate::gs_mobile::controls::draw(&mut piece);
        } else if pips::DOWNS.extends(&piece) {
            pips::draw(&mut piece);
        } else {
            paint::paint(&mut piece, true);
        }
    }
    fn process(&mut self, delta: f64) {
        let mut piece = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let editor = Engine::singleton().is_editor_hint();
        if !editor {
            refresh(&mut piece)
        }
        animation::frame(&mut piece, delta, editor);
        if !editor && crate::gs_mobile::controls::stock(&piece, 4) {
            crate::gs_mobile::controls::process(&mut piece, delta);
        }
        if pips::DOWNS.extends(&piece) {
            downs(&mut piece, delta)
        }
    }
}

#[godot_api]
impl GSSimHudPiece {
    #[func(gd_self)]
    fn _advance_vitals(this: Gd<Self>, delta: f64) {
        animation::vitals(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _advance_damage(this: Gd<Self>, delta: f64) {
        animation::damage(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _advance_marker(this: Gd<Self>, delta: f64) {
        animation::hit(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn refresh_cover(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "refresh_cover");
        refresh(&mut this.upcast())
    }
}
