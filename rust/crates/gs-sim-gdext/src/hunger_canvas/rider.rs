// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{INode2D, Node2D, ThemeDb, Time};
use godot::global::HorizontalAlignment;
use godot::prelude::*;
use std::f32::consts::TAU;
type Obj = Gd<Object>;
static RIDER: Stock = Stock::new(
    "hungry_rider.gd",
    &["_draw_part", "_colour", "resize", "_dress", "wear"],
);

fn colour(step: &Obj, i: usize, fallback: Color) -> Color {
    step.get("colours")
        .try_to::<AnyArray>()
        .ok()
        .and_then(|a| a.get(i))
        .and_then(|v| v.try_to().ok())
        .unwrap_or(fallback)
}

fn part(view: &mut Gd<Node2D>, step: &Obj, unit: f32) {
    if RIDER.own(view) & 3 != 0 {
        view.call("_draw_part", vslice![*step, unit]);
        return;
    }
    let main = colour(step, 0, Color::from_rgb(0.95, 0.95, 0.98));
    let other = colour(step, 1, Color::from_rgb(0.15, 0.16, 0.20));
    let id =
        obj(step, "resolved").map_or_else(GString::new, |resolved| resolved.get("id").stringify());
    match step.get("slot").stringify().to_string().as_str() {
        "trail" => {
            for i in 0..3 {
                let mut col = main;
                col.a = 0.30 - 0.08 * i as f32;
                view.draw_circle(
                    Vector2::new(-unit * (0.7 + 0.45 * i as f32), 0.),
                    unit * (0.34 - 0.08 * i as f32),
                    col,
                );
            }
        }
        "body" => {
            if id == "rider_spike" {
                let points: PackedVector2Array = (0..10)
                    .map(|i| {
                        Vector2::from_angle(TAU * i as f32 / 10.)
                            * unit
                            * if i % 2 == 0 { 0.72 } else { 0.36 }
                    })
                    .collect();
                view.draw_colored_polygon(&points, main);
            } else {
                view.draw_circle(
                    Vector2::ZERO,
                    unit * if id == "rider_blob" { 0.62 } else { 0.52 },
                    main,
                );
            }
            for side in [-1., 1.] {
                view.draw_circle(
                    Vector2::new(side * unit * 0.2, -unit * 0.12),
                    unit * 0.15,
                    other,
                );
            }
        }
        "hat" => {
            let brim = unit * 0.62;
            view.draw_rect(
                Rect2::new(
                    Vector2::new(-brim, -unit * 0.62),
                    Vector2::new(brim * 2., unit * 0.12),
                ),
                main,
            );
            if id == "hat_crown" {
                let points = PackedVector2Array::from(
                    &[
                        Vector2::new(-brim, -unit * 0.62),
                        Vector2::new(-brim * 0.5, -unit * 1.05),
                        Vector2::new(0., -unit * 0.72),
                        Vector2::new(brim * 0.5, -unit * 1.05),
                        Vector2::new(brim, -unit * 0.62),
                    ][..],
                );
                view.draw_colored_polygon(&points, main);
            } else {
                view.draw_rect(
                    Rect2::new(
                        Vector2::new(-brim * 0.6, -unit * 0.95),
                        Vector2::new(brim * 1.2, unit * 0.36),
                    ),
                    main,
                );
            }
        }
        _ => {}
    }
}

pub(crate) fn resize(rider: &mut Gd<Node2D>, radius: f64) {
    if RIDER.own(rider) & 4 != 0 {
        rider.call("resize", &[radius.to_variant()]);
        return;
    }
    if (num(&rider.clone().upcast(), "scale_radius") - radius).abs() < 0.5 {
        return;
    }
    rider.set("scale_radius", &radius.to_variant());
    let steps = crate::any_dict::element(&rider.get("_step_of"));
    for (slot, node) in crate::any_dict::element(&rider.get("_built")).iter_shared() {
        let Ok(mut part) = node.try_to::<Obj>() else {
            continue;
        };
        let Some(step) = steps.get(&slot).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        if RIDER.own(rider) & 8 != 0 {
            rider.call("_dress", vslice![part, step]);
        } else if part.has_method("hungry_dress") {
            part.call("hungry_dress", vslice![step.get("colours"), radius]);
        }
    }
    rider.queue_redraw();
}

#[derive(GodotClass)]
#[class(base=Node2D,init)]
pub struct GSSimHungryRiderNode {
    base: Base<Node2D>,
}

#[godot_api]
impl INode2D for GSSimHungryRiderNode {
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Node2D>();
        let _free = self.base_mut();
        let radius = num(&view.clone().upcast(), "scale_radius") as f32;
        let name = view.get("action").stringify();
        if !name.is_empty()
            && let Some(font) = ThemeDb::singleton().get_fallback_font()
        {
            let label = GString::from(&name.to_string().replace('_', " "));
            view.draw_string_ex(&font, Vector2::new(-radius, -radius * 1.3), &label)
                .alignment(HorizontalAlignment::CENTER)
                .width(radius * 2.)
                .font_size(14)
                .done();
        }
        let Ok(steps) = view.get("_steps").try_to::<AnyArray>() else {
            return;
        };
        let built = crate::any_dict::element(&view.get("_built"));
        for hand in steps.iter_shared() {
            let Ok(step) = hand.try_to::<Obj>() else {
                continue;
            };
            if !built.contains_key(&step.get("slot")) {
                part(&mut view, &step, radius.max(4.));
            }
        }
    }
}
#[godot_api]
impl GSSimHungryRiderNode {
    #[func(gd_self)]
    fn resize(this: Gd<Self>, radius: f64) {
        let _entered = crate::stock::entered(&this, "resize");
        resize(&mut this.upcast(), radius);
    }
    #[func(gd_self)]
    fn play_action(this: Gd<Self>, id: StringName, repeat: bool, elapsed: f64) -> bool {
        let mut rider = this.upcast::<Node2D>();
        rider.set("action", &id.to_variant());
        rider.set(
            "_action_sec",
            &(if repeat { 5.0f64 } else { 1.4f64 }).to_variant(),
        );
        rider.set(
            "_action_at_msec",
            &(Time::singleton().get_ticks_msec() as i64 - (elapsed.max(0.) * 1000.) as i64)
                .to_variant(),
        );
        rider.queue_redraw();
        true
    }
    #[func(gd_self)]
    fn trail_units(this: Gd<Self>) -> f64 {
        num(&this.clone().upcast(), "scale_radius") * 2.0
    }
}
