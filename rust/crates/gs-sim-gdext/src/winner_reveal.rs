//! Winner reveal, podium, skip and cleanup.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{
    classes::{
        Camera3D, CanvasLayer, ColorRect, Control, CpuParticles2D, ICanvasLayer, InputEvent,
        InputMap, Label, SubViewport, Timer, sub_viewport::UpdateMode,
    },
    prelude::*,
};
type Obj = Gd<Object>;
static REVEAL: Stock = Stock::new(
    "gs_winner_reveal.gd",
    &[
        "advance",
        "is_active",
        "_pose",
        "_end",
        "skip",
        "_phase",
        "_pose_places",
        "_pose_confetti",
        "_frame_stage",
        "_fit_font",
        "_podium_centre",
        "_set_figure",
    ],
);
fn active(node: &mut Obj) -> bool {
    if REVEAL.own(node) & 2 != 0 {
        node.call("is_active", &[]).booleanize()
    } else {
        num(node, "_t") >= 0.
    }
}
fn finish(node: &mut Obj, skipped: bool) {
    let hooks = REVEAL.own(node);
    if hooks & 8 != 0 {
        node.call("_end", vslice![skipped]);
        return;
    }
    node.set("_t", &(-1.).to_variant());
    node.set("visible", &false.to_variant());
    for mut place in node
        .get("places")
        .to::<Array<VarDictionary>>()
        .iter_shared()
    {
        if hooks & 2048 != 0 {
            node.call("_set_figure", vslice![place, Variant::nil()]);
            continue;
        }
        if let Ok(mut figure) = place.at("figure").try_to::<Gd<Node3D>>() {
            figure.queue_free();
            place.set("figure", &Variant::nil());
        }
        if let Ok(mut stage) = place.at("stage").try_to::<Gd<SubViewport>>() {
            stage.set_update_mode(UpdateMode::DISABLED);
        }
    }
    if let Some(mut timer) = obj(node, "_cover_timer").and_then(|n| n.try_cast::<Timer>().ok()) {
        timer.stop();
    }
    if let Some(mut particles) =
        obj(node, "confetti").and_then(|n| n.try_cast::<CpuParticles2D>().ok())
    {
        particles.set_emitting(false);
    }
    node.emit_signal("finished", vslice![skipped]);
}
fn skip(node: &mut Obj) {
    if REVEAL.own(node) & 16 != 0 {
        node.call("skip", &[]);
    } else if active(node) {
        finish(node, true);
    }
}
fn ease(t: f32) -> f32 {
    let x = t - 1.;
    1. + 2.70158 * x * x * x + 1.70158 * x * x
}
fn alpha(widget: &mut Gd<Control>, a: f32) {
    let mut color = widget.get_modulate();
    color.a = a;
    widget.set_modulate(color);
}
/// The middle of the podium: the screen's, or left of a panel that covers its right side.
fn podium(node: &Obj, size: Vector2, step: f32) -> f32 {
    let cover = num(node, "_cover_left") as f32;
    let middle = size.x * 0.5;
    if cover < size.x {
        middle.min(cover - step - 12.)
    } else {
        middle
    }
}
fn fit(label: &Gd<Label>, base: i32, width: f32) -> i32 {
    let text = label.get_text();
    if text.is_empty() {
        return base;
    }
    let Some(font) = label.get_theme_font("font") else {
        return base;
    };
    let need = font.get_string_size_ex(&text).font_size(base).done().x;
    if need <= width || need <= 0. {
        return base;
    }
    ((base as f32 * 0.4) as i32).max((base as f32 * width / need).floor() as i32)
}
struct Pose<'a> {
    node: &'a mut Obj,
    hooks: u32,
    size: Vector2,
    unit: f32,
    col: f32,
    elapsed: f32,
    reduced: bool,
}
impl Pose<'_> {
    fn phase(&mut self, start: f32, span: f32) -> f32 {
        if self.hooks & 32 != 0 {
            return self.node.call("_phase", vslice![start, span]).to();
        }
        if self.reduced {
            1.
        } else {
            ((self.elapsed - start) / span).clamp(0., 1.)
        }
    }
    fn label(&mut self, label: &mut Gd<Label>, base: f32, width: f32, fit_width: bool) {
        let base = (base * self.unit) as i32;
        let font = if !fit_width {
            base
        } else if self.hooks & 512 != 0 {
            self.node
                .call("_fit_font", vslice![*label, base, width])
                .to()
        } else {
            fit(label, base, width)
        };
        label.add_theme_font_size_override("font_size", font);
    }
    fn places(&mut self, under: f32) {
        let (size, unit, col) = (self.size, self.unit, self.col);
        if self.hooks & 64 != 0 {
            self.node.call("_pose_places", vslice![size, unit, col]);
            return;
        }
        let gap = col * 0.12;
        let centre = if self.hooks & 1024 != 0 {
            self.node
                .call("_podium_centre", vslice![size, col + gap])
                .to()
        } else {
            podium(self.node, size, col + gap)
        };
        let colours = self.node.get("medal_colours").to::<Array<Color>>();
        let places = self.node.get("places").to::<Array<VarDictionary>>();
        for (i, place) in places.iter_shared().take(3).enumerate() {
            let start = [1.6, 1.4, 1.2][i];
            let height = size.y * [0.3, 0.22, 0.16][i];
            let x = centre + col * [-0.5, -1.5, 0.5][i] + gap * [0., -1., 1.][i];
            let rise = self.phase(start, 0.6);
            let h = if rise > 0. { height * ease(rise) } else { 0. };
            let mut column = place.at("column").to::<Gd<ColorRect>>();
            let mut color = colours.get(i).unwrap_or(Color::from_rgb(0.5, 0.5, 0.5));
            color.a = 0.92;
            column.set_color(color);
            column.set_size(Vector2::new(col, h.max(0.)));
            column.set_position(Vector2::new(x, size.y - h));
            let mut rank = place.at("rank").to::<Gd<Label>>();
            self.label(&mut rank, 54., col, false);
            rank.set_size(Vector2::new(col, 70. * unit));
            rank.set_position(Vector2::new(x, size.y - h + 8. * unit));
            alpha(&mut rank.upcast(), rise);
            let fade = self.phase(start + 0.45, 0.35);
            for (key, font, y) in [("name", 24., 62.), ("score", 17., 34.)] {
                let mut text = place.at(key).to::<Gd<Label>>();
                let width = col + gap * 2.;
                text.set_size(Vector2::new(width, 32. * unit));
                self.label(&mut text, font, width, true);
                text.set_position(Vector2::new(x - gap, size.y - height - y * unit));
                alpha(&mut text.upcast(), fade);
            }
            let mut pic = place.at("avatar").to::<Gd<Control>>();
            alpha(&mut pic, fade);
            if !place.at("figure").is_nil() {
                let headroom = size.y - height - under - 4. * unit;
                pic.set_size(Vector2::new(col, (col * 1.5).min(headroom)));
                let rect = pic.get_size();
                pic.set_position(Vector2::new(x, size.y - h - rect.y));
                let mut stage = place.at("stage").to::<Gd<SubViewport>>();
                let mut camera = place.at("camera").to::<Gd<Camera3D>>();
                if self.hooks & 256 != 0 {
                    self.node.call("_frame_stage", vslice![stage, camera, rect]);
                    continue;
                }
                let want = Vector2i::new((rect.x as i32).max(16), (rect.y as i32).max(16));
                if stage.get_size() != want {
                    stage.set_size(want);
                }
                let height = num(self.node, "figure_height") as f32;
                camera.set_size(height);
                camera.set("keep_aspect", &1i64.to_variant());
                let mid = Vector3::new(0., height * 0.5, 0.);
                camera.look_at_from_position(mid + Vector3::new(0., 0.25, -6.), mid);
            } else {
                let side = (col * 0.8).min(140. * unit);
                pic.set_size(Vector2::ONE * side);
                pic.set_position(Vector2::new(
                    x + (col - side) * 0.5,
                    size.y - height - 66. * unit - side,
                ));
            }
        }
    }
    fn confetti(&mut self) {
        let (size, unit, col) = (self.size, self.unit, self.col);
        if self.hooks & 128 != 0 {
            self.node.call("_pose_confetti", vslice![size, unit, col]);
            return;
        }
        if self.reduced || self.node.get("_burst").booleanize() || self.elapsed < 1.9 {
            return;
        }
        self.node.set("_burst", &true.to_variant());
        let Some(mut burst) = obj(self.node, "confetti") else {
            return;
        };
        burst.set(
            "position",
            &Vector2::new(size.x * 0.5, size.y * 0.55).to_variant(),
        );
        burst.set(
            "emission_rect_extents",
            &Vector2::new(col * 1.5, 4.).to_variant(),
        );
        burst.set("scale_amount_min", &(4. * unit).to_variant());
        burst.set("scale_amount_max", &(8. * unit).to_variant());
        burst.set("initial_velocity_min", &(260. * unit).to_variant());
        burst.set("initial_velocity_max", &(520. * unit).to_variant());
        burst.set("gravity", &Vector2::new(0., 520. * unit).to_variant());
        burst.cast::<CpuParticles2D>().restart();
    }
}
fn pose(node: &mut Obj) {
    let hooks = REVEAL.own(node);
    if hooks & 4 != 0 {
        node.call("_pose", &[]);
        return;
    }
    let Some(mut root) = obj(node, "root").and_then(|v| v.try_cast::<Control>().ok()) else {
        return;
    };
    let size = if root.is_inside_tree() {
        root.get_viewport_rect().size
    } else {
        Vector2::new(1280., 720.)
    };
    let unit = size.y / 720.;
    let elapsed = num(node, "_t") as f32;
    let reduced = node.get("reduced_motion").booleanize();
    let mut pose = Pose {
        node,
        hooks,
        size,
        unit,
        col: (size.x * 0.17).min(260. * unit),
        elapsed,
        reduced,
    };
    root.set_size(size);
    let mut backdrop = pose.node.get("backdrop").to::<Gd<ColorRect>>();
    backdrop.set_size(size);
    let mut tint = backdrop.get_color();
    tint.a = 0.78 * pose.phase(0., 0.35);
    backdrop.set_color(tint);
    let mut title = pose.node.get("title_label").to::<Gd<Label>>();
    let mut name = pose.node.get("name_label").to::<Gd<Label>>();
    let mut subtitle = pose.node.get("subtitle_label").to::<Gd<Label>>();
    pose.label(&mut title, 34., size.x, false);
    pose.label(&mut name, 64., size.x * 0.94, true);
    pose.label(&mut subtitle, 22., size.x, false);
    let fade = pose.phase(0.15, 0.55);
    title.set_size(Vector2::new(size.x, 50. * unit));
    title.set_position(Vector2::new(0., size.y * 0.1));
    let pivot_offset = title.get_size() * 0.5;
    title.set_pivot_offset(pivot_offset);
    title.set_scale(
        Vector2::ONE
            * if fade > 0. {
                2.4 - 1.4 * ease(fade)
            } else {
                1.
            },
    );
    alpha(&mut title.upcast(), fade);
    let fade = pose.phase(0.55, 0.7);
    name.set_size(Vector2::new(size.x, 84. * unit));
    let name_y = size.y * 0.1 + 48. * unit;
    name.set_position(Vector2::new(0., name_y));
    name.set_visible_ratio(fade);
    alpha(&mut name.upcast(), (fade * 2.).min(1.));
    let mut stripe = pose.node.get("stripe").to::<Gd<Control>>();
    let width = size.x * 0.36 * pose.phase(0.5, 0.6);
    stripe.set_size(Vector2::new(width, (4. * unit).max(3.)));
    stripe.set_position(Vector2::new((size.x - width) * 0.5, name_y + 86. * unit));
    subtitle.set_size(Vector2::new(size.x, 34. * unit));
    subtitle.set_position(Vector2::new(0., name_y + 98. * unit));
    let under = subtitle.get_position().y + subtitle.get_size().y;
    alpha(&mut subtitle.upcast(), pose.phase(1.1, 0.4));
    pose.places(under);
    let mut hint = pose.node.get("hint_label").to::<Gd<Control>>();
    let mut button = pose.node.get("skip_button").to::<Gd<Control>>();
    for widget in [&mut hint, &mut button] {
        widget.add_theme_font_size_override("font_size", (15. * unit) as i32);
    }
    hint.set_size(Vector2::new(size.x * 0.4, 32. * unit));
    let position = Vector2::new(
        size.x - 104. * unit - hint.get_size().x,
        size.y - 44. * unit,
    );
    hint.set_position(position);
    button.set_position(Vector2::new(size.x - 92. * unit, size.y - 44. * unit));
    button.set_size(Vector2::new(76. * unit, 32. * unit));
    pose.confetti();
}
fn advance(node: &mut Obj, delta: f64) {
    if !active(node) {
        return;
    }
    let elapsed = num(node, "_t") + delta;
    node.set("_t", &elapsed.to_variant());
    if elapsed >= num(node, "hold_seconds") {
        finish(node, false);
    } else {
        pose(node);
    }
}
#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimWinnerRevealNode {
    base: Base<CanvasLayer>,
}
#[godot_api]
impl ICanvasLayer for GSSimWinnerRevealNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Object>();
        if !node.get("auto_process").booleanize() {
            return;
        }
        let _free = self.base_mut();
        if REVEAL.own(&node) & 1 != 0 {
            node.call("advance", vslice![delta]);
        } else {
            advance(&mut node, delta);
        }
    }
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if !active(&mut node) || event.is_echo() || num(&node, "_t") < num(&node, "skip_grace") {
            return;
        }
        let actions = node.get("skip_actions").to::<PackedStringArray>();
        for key in actions.as_slice() {
            let key = StringName::from(key);
            if InputMap::singleton().has_action(&key) && event.is_action_pressed(&key) {
                if let Some(mut viewport) = node.clone().cast::<CanvasLayer>().get_viewport() {
                    viewport.set_input_as_handled();
                }
                skip(&mut node);
                return;
            }
        }
    }
}
#[godot_api]
impl GSSimWinnerRevealNode {
    /// The largest font size up to `base` at which the label's text fits in `width`.
    #[func]
    fn fit_font(label: Gd<Label>, base: i32, width: f32) -> i32 {
        crate::calls::hit("GSSimWinnerRevealNode.fit_font");
        fit(&label, base, width)
    }
    #[func(gd_self)]
    fn podium_centre(this: Gd<Self>, size: Vector2, step: f32) -> f32 {
        podium(&this.upcast(), size, step)
    }
    #[func(gd_self)]
    fn advance(this: Gd<Self>, delta: f64) {
        advance(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn skip(this: Gd<Self>) {
        let mut node = this.upcast();
        if active(&mut node) {
            finish(&mut node, true);
        }
    }
    #[func(gd_self)]
    fn _pose(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_pose");
        pose(&mut this.upcast());
    }
    #[func(gd_self)]
    fn is_active(this: Gd<Self>) -> bool {
        num(&this.upcast(), "_t") >= 0.
    }
}
