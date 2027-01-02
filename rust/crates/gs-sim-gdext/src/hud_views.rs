//! Drawing and animation for the standalone GameSpice HUD views.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::{Camera3D, Control, IControl, ThemeDb, Time};
use godot::global::HorizontalAlignment;
use godot::prelude::*;
type Obj = Gd<Object>;
type View = Gd<Control>;
fn now() -> f64 {
    Time::singleton().get_ticks_msec() as f64 / 1000.
}
fn tint(view: &View, name: &str) -> Color {
    view.get(name).to()
}
fn eased(dt: f64, life: f64) -> f64 {
    if life <= 0. {
        1.
    } else {
        1. - 0.5f64.powf(dt.max(0.) / life)
    }
}
fn config(view: &View) -> Option<Obj> {
    obj(&view.clone().upcast(), "config")
}
fn child(view: &View, name: &str) -> Option<Obj> {
    obj(&view.clone().upcast(), name)
}
fn step(view: &mut View, done: bool) {
    view.queue_redraw();
    if done {
        view.set_process(false);
    }
}
static SPREAD: Stock = Stock::new("gs_hud_spread.gd", &["step", "settled", "gap"]);
static MARK: Stock = Stock::new("gs_hud_hit_marker.gd", &["alpha", "active"]);
fn alpha(marker: &mut Obj, time: f64) -> f64 {
    if MARK.own(marker) & 1 != 0 {
        return marker.call("alpha", vslice![time]).to();
    }
    let life = num(marker, "_life");
    if life <= 0. {
        return 0.;
    }
    (1. - (time - num(marker, "_born")) / life).clamp(0., 1.)
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimHudCrosshairViewNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimHudCrosshairViewNode {
    fn process(&mut self, delta: f64) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let (Some(cfg), Some(mut spread), Some(mut marker)) = (
            config(&view),
            child(&view, "spread"),
            child(&view, "marker"),
        ) else {
            return;
        };
        let floor = view.get("floor_value").to::<f64>();
        let target = floor.clamp(0., 1.);
        let hooks = SPREAD.own(&spread);
        if hooks & 1 != 0 {
            spread.call("step", vslice![cfg, delta, floor]);
        } else {
            let value = num(&spread, "value");
            let recovered = value + (target - value) * eased(delta, num(&cfg, "crosshair_recover"));
            let value = if recovered - target < 0.001 {
                target
            } else {
                recovered
            };
            spread.set("value", &value.to_variant());
        }
        let settled = if hooks & 2 != 0 {
            spread.call("settled", vslice![floor]).booleanize()
        } else {
            (num(&spread, "value") - target).abs() < 0.00001
        };
        let active = settled
            && if MARK.own(&marker) & 2 != 0 {
                marker.call("active", vslice![now()]).booleanize()
            } else {
                alpha(&mut marker, now()) > 0.
            };
        step(&mut view, settled && !active);
    }
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let (Some(cfg), Some(mut spread), Some(mut marker)) = (
            config(&view),
            child(&view, "spread"),
            child(&view, "marker"),
        ) else {
            return;
        };
        if !flag(&cfg, "enabled") {
            return;
        }
        let centre = view.get_size() * 0.5;
        let gap = if SPREAD.own(&spread) & 4 != 0 {
            spread.call("gap", vslice![cfg]).to::<f64>()
        } else {
            num(&cfg, "crosshair_gap") + num(&cfg, "crosshair_spread_px") * num(&spread, "value")
        } as f32;
        let length = view.get("tick_length").to::<f32>();
        let colour = tint(&view, "colour");
        for dir in [Vector2::UP, Vector2::DOWN, Vector2::LEFT, Vector2::RIGHT] {
            view.draw_line_ex(centre + dir * gap, centre + dir * (gap + length), colour)
                .width(2.)
                .done();
        }
        let a = alpha(&mut marker, now());
        if a <= 0. {
            return;
        }
        let kill = flag(&marker, "kill");
        let mut colour = tint(
            &view,
            if kill {
                "kill_colour"
            } else if flag(&marker, "headshot") {
                "headshot_colour"
            } else {
                "hit_colour"
            },
        );
        colour.a = a as f32;
        let reach = if kill { 14. } else { 10. };
        for dir in [
            Vector2::ONE,
            Vector2::new(1., -1.),
            Vector2::new(-1., 1.),
            -Vector2::ONE,
        ] {
            view.draw_line_ex(centre + dir * 5., centre + dir * reach, colour)
                .width(2.)
                .done();
        }
    }
}
static METER: Stock = Stock::new(
    "gs_hud_meter.gd",
    &[
        "step",
        "settled",
        "trail_fraction",
        "shown_fraction",
        "low",
        "fraction",
    ],
);
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimHudMeterViewNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimHudMeterViewNode {
    fn process(&mut self, delta: f64) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let (Some(cfg), Some(mut meter)) = (config(&view), child(&view, "meter")) else {
            return;
        };
        let hooks = METER.own(&meter);
        let time = now();
        let value = num(&meter, "value");
        if hooks & 1 != 0 {
            meter.call("step", vslice![cfg, delta, time]);
        } else {
            let k = eased(delta, num(&cfg, "meter_half_life"));
            let tolerance = num(&meter, "max_value") * 0.0005;
            for key in ["shown", "trail"] {
                let current = num(&meter, key);
                if key == "trail"
                    && (current <= value
                        || num(&cfg, "meter_trail_delay") > 0. && time < num(&meter, "_hold_until"))
                {
                    continue;
                }
                let next = current + (value - current) * k;
                meter.set(
                    key,
                    &(if (next - value).abs() < tolerance {
                        value
                    } else {
                        next
                    })
                    .to_variant(),
                );
            }
        }
        let settled = if hooks & 2 != 0 {
            meter.call("settled", &[]).booleanize()
        } else {
            num(&meter, "shown") == value && num(&meter, "trail") == value
        };
        step(&mut view, settled);
    }
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let (Some(cfg), Some(mut meter)) = (config(&view), child(&view, "meter")) else {
            return;
        };
        if !flag(&cfg, "enabled") {
            return;
        }
        let size = view.get_size();
        let hooks = METER.own(&meter);
        let max = num(&meter, "max_value");
        let low = if hooks & 16 != 0 {
            meter.call("low", vslice![cfg]).booleanize()
        } else if max <= 0. {
            false
        } else {
            let fraction = if hooks & 32 != 0 {
                meter.call("fraction", &[]).to()
            } else {
                num(&meter, "value") / max
            };
            num(&cfg, "meter_low") > 0. && fraction < num(&cfg, "meter_low")
        };
        let back_colour = tint(&view, "back_colour");
        view.draw_rect(Rect2::new(Vector2::ZERO, size), back_colour);
        for (key, method, mask, col) in [
            ("trail", "trail_fraction", 4, "trail_colour"),
            (
                "shown",
                "shown_fraction",
                8,
                if low { "low_colour" } else { "fill_colour" },
            ),
        ] {
            let frac = if hooks & mask != 0 {
                meter.call(method, &[]).to::<f64>()
            } else if max <= 0. {
                0.
            } else {
                num(&meter, key) / max
            };
            let draw_rect_now = tint(&view, col);
            view.draw_rect(
                Rect2::new(Vector2::ZERO, Vector2::new(size.x * frac as f32, size.y)),
                draw_rect_now,
            );
        }
    }
}
static FEED: Stock = Stock::new("gs_hud_feed.gd", &["expire", "size", "line", "alpha"]);
static NUMBERS: Stock = Stock::new("gs_hud_numbers.gd", &["expire", "size", "at", "progress"]);
static NUMBER: Stock = Stock::new("gs_hud_number.gd", &["label"]);
fn expire(view: &mut View, feed: bool) {
    let Some(mut list) = child(view, if feed { "feed" } else { "numbers" }) else {
        return;
    };
    let hooks = if feed {
        FEED.own(&list)
    } else {
        NUMBERS.own(&list)
    };
    let mut rows = list
        .get(if feed { "_lines" } else { "_live" })
        .to::<godot::builtin::AnyArray>();
    let time = now();
    if hooks & 1 != 0 {
        list.call("expire", vslice![time]);
    } else if let Some(cfg) = obj(&list, "_cfg") {
        let ttl = num(&cfg, if feed { "feed_ttl" } else { "number_ttl" });
        if !feed || ttl > 0. {
            let pool = list.get("_pool");
            let mut kept = 0;
            for i in 0..rows.len() {
                let row = rows.at(i);
                if time - num(&row.to(), "born") >= ttl {
                    pool.call("append", vslice![row]);
                } else {
                    if i != kept {
                        rows.to_variant().call("set", vslice![kept as i64, row]);
                    }
                    kept += 1;
                }
            }
            rows.shrink(kept);
        }
    }
    let empty = if hooks & 2 != 0 {
        list.call("size", &[]).to::<i64>() == 0
    } else {
        rows.is_empty()
    };
    step(view, empty);
}
fn label(number: &mut Obj) -> GString {
    if NUMBER.own(number) != 0 {
        return number.call("label", &[]).to();
    }
    let value = num(number, "amount").round() as i64;
    if value != whole(number, "_label_amount") {
        number.set("_label_amount", &value.to_variant());
        number.set("_label", &value.to_string().to_variant());
    }
    number.get("_label").to()
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimHudNumbersViewNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimHudNumbersViewNode {
    fn process(&mut self, _delta: f64) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        expire(&mut view, false);
    }
    fn draw(&mut self) {
        let view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let Some(mut numbers) = child(&view, "numbers") else {
            return;
        };
        if !config(&view).is_some_and(|cfg| flag(&cfg, "enabled")) {
            return;
        }
        let Some(cam) = view
            .get("camera")
            .try_to::<Gd<Camera3D>>()
            .ok()
            .or_else(|| view.get_viewport()?.get_camera_3d())
        else {
            return;
        };
        let Some(font) = ThemeDb::singleton().get_fallback_font() else {
            return;
        };
        let time = now();
        let hooks = NUMBERS.own(&numbers);
        let rows = numbers.get("_live").to::<godot::builtin::AnyArray>();
        let len = if hooks & 2 != 0 {
            numbers.call("size", &[]).to::<i64>() as usize
        } else {
            rows.len()
        };
        let ttl = obj(&numbers, "_cfg").map_or(0., |cfg| num(&cfg, "number_ttl"));
        let rise = view.get("rise_px").to::<f32>();
        for i in 0..len {
            let mut number = if hooks & 4 != 0 {
                numbers.call("at", vslice![i as i64]).to::<Obj>()
            } else {
                rows.at(i).to()
            };
            let point = number.get("at").to::<Vector3>();
            if cam.is_position_behind(point) {
                continue;
            }
            let p = if hooks & 8 != 0 {
                numbers.call("progress", vslice![number, time]).to::<f64>()
            } else {
                ((time - num(&number, "born")) / ttl).clamp(0., 1.)
            } as f32;
            let position = cam.unproject_position(point)
                + Vector2::new(num(&number, "drift") as f32, -rise * p);
            let head = flag(&number, "headshot");
            let mut col = tint(&view, if head { "headshot_colour" } else { "colour" });
            col.a = 1. - p;
            let size = view
                .get(if head { "headshot_size" } else { "font_size" })
                .to::<i32>();
            view.draw_string_ex(&font, position, &label(&mut number))
                .alignment(HorizontalAlignment::CENTER)
                .font_size(size)
                .modulate(col)
                .done();
        }
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimHudFeedViewNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimHudFeedViewNode {
    fn process(&mut self, _delta: f64) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        expire(&mut view, true);
    }
    fn draw(&mut self) {
        let view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let Some(mut feed) = child(&view, "feed") else {
            return;
        };
        if !config(&view).is_some_and(|cfg| flag(&cfg, "enabled")) {
            return;
        }
        let Some(font) = ThemeDb::singleton().get_fallback_font() else {
            return;
        };
        let Some(cfg) = obj(&feed, "_cfg") else {
            return;
        };
        let ttl = num(&cfg, "feed_ttl");
        let fade = num(&cfg, "feed_fade");
        let time = now();
        let hooks = FEED.own(&feed);
        let lines = feed.get("_lines").to::<godot::builtin::AnyArray>();
        let count = if hooks & 2 != 0 {
            feed.call("size", &[]).to::<i64>() as usize
        } else {
            lines.len()
        };
        let size = view.get_size();
        let mut y = size.y;
        let font_size = view.get("font_size").to::<i32>();
        let gap = view.get("gap").to::<f32>();
        let mut widths = Vec::new();
        for i in (0..count).rev() {
            let line = if hooks & 4 != 0 {
                feed.call("line", vslice![i as i64]).to::<Obj>()
            } else {
                lines.at(i).to()
            };
            let texts = line.get("texts").to::<PackedStringArray>();
            let colours = line.get("colours").to::<PackedColorArray>();
            let a = if hooks & 8 != 0 {
                feed.call("alpha", vslice![i as i64, time]).to::<f64>()
            } else if ttl <= 0. || fade <= 0. {
                1.
            } else {
                ((ttl - (time - num(&line, "born"))) / fade).clamp(0., 1.)
            } as f32;
            widths.clear();
            for text in texts.as_slice() {
                widths.push(font.get_string_size_ex(text).font_size(font_size).done().x + gap);
            }
            let mut x = size.x - widths.iter().sum::<f32>();
            for ((text, colour), width) in
                texts.as_slice().iter().zip(colours.as_slice()).zip(&widths)
            {
                let mut col = *colour;
                col.a *= a;
                view.draw_string_ex(&font, Vector2::new(x, y - 4.), text)
                    .font_size(font_size)
                    .modulate(col)
                    .done();
                x += *width;
            }
            y -= view.get("line_height").to::<f32>();
        }
    }
}
static BLIPS: Stock = Stock::new("gs_hud_blip_set.gd", &["visible", "_alpha"]);
static MAP: Stock = Stock::new("gs_hud_minimap_view.gd", &["layout"]);
fn blips(set: &mut Obj, team: i64, time: f64) -> VarArray {
    let hooks = BLIPS.own(set);
    if hooks & 1 != 0 {
        return set.call("visible", vslice![team, time]).to();
    }
    let ttl = num(set, "_ttl");
    let fade = num(set, "_fade");
    let data = set
        .get("_blips")
        .to::<Dictionary<StringName, VarDictionary>>();
    let mut ids = data.keys_array().iter_shared().collect::<Vec<_>>();
    ids.sort_by_cached_key(ToString::to_string);
    let mut out = VarArray::new();
    for id in ids {
        let b = data.at(&id);
        let owner = b.at("team").to::<i64>();
        let age = time - crate::game_frame::float(&b.at("seen"));
        let own = owner == team;
        if !own && ttl > 0. && age > ttl {
            continue;
        }
        let alpha = if hooks & 2 != 0 {
            set.call("_alpha", vslice![age, own]).to::<f64>()
        } else if own || ttl <= 0. || fade <= 0. {
            1.
        } else {
            ((ttl - age) / fade).clamp(0., 1.)
        };
        out.push(
            &vdict! {"id" => &id,"team" => owner,"pos" => &b.at("pos"),"alpha" => alpha}
                .to_variant(),
        );
    }
    out
}
fn layout(view: &View, cfg: &Obj) -> VarArray {
    let mut out = VarArray::new();
    if !flag(cfg, "enabled") {
        return out;
    }
    let Some(mut set) = child(view, "blips") else {
        return out;
    };
    let origin = view.get("viewer_pos").to::<Vector3>();
    let yaw = view.get("viewer_yaw").to::<f32>();
    let team = view.get("viewer_team").to::<i64>();
    let range = num(cfg, "minimap_range") as f32;
    let radius = num(cfg, "minimap_radius") as f32;
    let rotate = flag(cfg, "minimap_rotate");
    let pin = flag(cfg, "edge_pin");
    for row in blips(&mut set, team, view.get("now").to()).iter_shared() {
        let data = row.to::<VarDictionary>();
        let delta = data.at("pos").to::<Vector3>() - origin;
        let mut flat = Vector2::new(delta.x, delta.z);
        if rotate {
            flat = flat.rotated(yaw);
        }
        let pinned = flat.length() > range;
        if pinned && !pin {
            continue;
        }
        let pos = if pinned {
            flat.normalized_or_zero() * radius
        } else {
            flat / range * radius
        };
        out.push(&vdict!{"pos" => pos,"own" => data.at("team").to::<i64>()==team,"alpha" => &data.at("alpha"),"pinned" => pinned}.to_variant());
    }
    out
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimHudMinimapViewNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimHudMinimapViewNode {
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let Some(cfg) = config(&view).filter(|c| flag(c, "enabled")) else {
            return;
        };
        let centre = view.get_size() * 0.5;
        let minimap_radius = tint(&view, "ring_color");
        view.draw_arc_ex(
            centre,
            num(&cfg, "minimap_radius") as f32,
            0.,
            std::f32::consts::TAU,
            48,
            minimap_radius,
        )
        .width(1.5)
        .done();
        let rows = if MAP.own(&view) != 0 {
            view.call("layout", &[]).to()
        } else {
            layout(&view, &cfg)
        };
        for row in rows.iter_shared() {
            let data = row.to::<VarDictionary>();
            let mut colour = tint(
                &view,
                if data.at("own").booleanize() {
                    "own_color"
                } else {
                    "other_color"
                },
            );
            colour.a = data.at("alpha").to();
            view.draw_circle(centre + data.at("pos").to::<Vector2>(), 3., colour);
        }
    }
}
#[godot_api]
impl GSSimHudMinimapViewNode {
    #[func(gd_self)]
    fn layout(this: Gd<Self>) -> VarArray {
        let view = this.upcast();
        config(&view).map_or_else(VarArray::new, |cfg| layout(&view, &cfg))
    }
}
