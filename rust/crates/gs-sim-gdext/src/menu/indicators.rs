// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::net_glue::whole;
use crate::stock::Stock;
use godot::classes::{Control, IControl, ThemeDb};
use godot::global::HorizontalAlignment;
use godot::prelude::*;
use std::f32::consts::{PI, TAU};
type Obj = Gd<Object>;

fn advance(view: &mut Gd<Control>, delta: f64, speed: f64) {
    let angle = (view.get("_angle").to::<f64>() + delta * speed) % std::f64::consts::TAU;
    view.set("_angle", &angle.to_variant());
    view.queue_redraw();
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimStartSpinnerNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimStartSpinnerNode {
    fn process(&mut self, delta: f64) {
        let mut view = self.to_gd().upcast::<Control>();
        if view.is_visible_in_tree() {
            advance(&mut view, delta, std::f64::consts::TAU);
        }
    }
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let angle = view.get("_angle").to::<f32>();
        let centre = view.get_size() * 0.5;
        let colour = view
            .get_theme_color_ex("font_color")
            .theme_type("Label")
            .done();
        view.draw_arc_ex(centre, 11.2, angle, angle + TAU * 0.7, 32, colour)
            .width(3.)
            .antialiased(true)
            .done();
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimStartRadarNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimStartRadarNode {
    fn process(&mut self, delta: f64) {
        advance(&mut self.to_gd().upcast::<Control>(), delta, 3.2);
    }
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let centre = view.get_size() * 0.5;
        let radius = centre.x.min(centre.y) - 2.0;
        let angle = view.get("_angle").to::<f32>();
        let mut colour = view.get("tint").to::<Color>();
        colour.a = 0.3;
        for ring in 1..=3 {
            view.draw_arc_ex(centre, radius * ring as f32 / 3., 0., TAU, 64, colour)
                .width(1.5)
                .antialiased(true)
                .done();
        }
        for i in 0..24 {
            let dir = Vector2::from_angle(angle - i as f32 * 0.05);
            colour.a = 0.8 * (1.0 - i as f32 / 24.);
            view.draw_line_ex(centre, centre + dir * radius, colour)
                .width(2.)
                .antialiased(true)
                .done();
        }
        colour.a = 1.0 - (angle - 5.3).rem_euclid(TAU) / TAU;
        view.draw_circle(
            centre + Vector2::from_angle(5.3) * radius * 0.62,
            4.,
            colour,
        );
    }
}

static WHEEL: Stock = Stock::new("gs_emote_wheel.gd", &["slot_at", "slot_direction", "at"]);
fn item(wheel: &mut Obj, i: i64) -> StringName {
    if WHEEL.own(wheel) & 4 != 0 {
        return wheel.call("at", &[i.to_variant()]).to();
    }
    wheel
        .get("_equipped")
        .try_to::<Array<StringName>>()
        .ok()
        .and_then(|items| items.get(i as usize))
        .unwrap_or_default()
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimEmoteWheelNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimEmoteWheelNode {
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let owner = view.clone().upcast::<Object>();
        let Some(mut wheel) = obj(&owner, "_wheel") else {
            return;
        };
        let slots = whole(&wheel, "slots");
        let step = TAU / slots as f32;
        let centre = view.get_size() * 0.5;
        let radius = num(&owner, "radius") as f32;
        let font = ThemeDb::singleton().get_fallback_font();
        let hot = whole(&owner, "_hot");
        for i in 0..slots {
            let angle = step * i as f32 - PI * 0.5;
            let dir = if WHEEL.own(&wheel) & 2 != 0 {
                wheel.call("slot_direction", &[i.to_variant()]).to()
            } else {
                Vector2::from_angle(angle)
            };
            let col = owner
                .get(if i == hot {
                    "hot_colour"
                } else {
                    "ring_colour"
                })
                .to::<Color>();
            view.draw_arc_ex(
                centre,
                radius,
                angle - step * 0.5,
                angle + step * 0.5,
                12,
                col,
            )
            .width(14.)
            .done();
            let id = item(&mut wheel, i);
            if !id.is_empty()
                && let Some(font) = &font
            {
                let pos = centre + dir * radius * 0.65 - Vector2::new(20., 0.);
                view.draw_string_ex(font, pos, &GString::from(&id))
                    .alignment(HorizontalAlignment::CENTER)
                    .width(40.)
                    .font_size(12)
                    .done();
            }
        }
    }
}
#[godot_api]
impl GSSimEmoteWheelNode {
    #[func(gd_self)]
    fn point(this: Gd<Self>, offset: Vector2) -> i64 {
        let mut view = this.upcast::<Control>();
        let slot = obj(&view.clone().upcast(), "_wheel").map_or(-1, |mut wheel| {
            if WHEEL.own(&wheel) & 1 != 0 {
                return wheel.call("slot_at", &[offset.to_variant()]).to();
            }
            let slots = whole(&wheel, "slots");
            if slots <= 0 || f64::from(offset.length()) < num(&wheel, "deadzone") {
                return -1;
            }
            let angle = f64::from(offset.x)
                .atan2(-f64::from(offset.y))
                .rem_euclid(std::f64::consts::TAU);
            let step = std::f64::consts::TAU / slots as f64;
            ((angle / step + 0.5).floor() as i64) % slots
        });
        if view.get("_hot").to::<i64>() != slot {
            view.set("_hot", &slot.to_variant());
            view.queue_redraw();
        }
        slot
    }
    #[func(gd_self)]
    fn choose(this: Gd<Self>) -> StringName {
        let mut view = this.upcast::<Object>();
        let slot = whole(&view, "_hot");
        let Some(mut wheel) = obj(&view, "_wheel").filter(|_| slot >= 0) else {
            return StringName::default();
        };
        let id = item(&mut wheel, slot);
        view.emit_signal("slot_chosen", vslice![slot, id]);
        id
    }
}
