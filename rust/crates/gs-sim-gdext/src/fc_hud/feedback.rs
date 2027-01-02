//! Kill feed, medals and score popups. Rows age in place, with redraws only
//! while a feed entry is fading or leaving.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::hud_widgets::GSSimHudNode;
use godot::classes::{Engine, IControl, INode, Label, Node, Time};
static MEDAL: Stock = Stock::new("fc_hud_medal_row.gd", &["advance"]);
static POPUPS: Stock = Stock::new("fc_hud_base.gd", &["popup"]);
static POPUP: Stock = Stock::new("fc_hud_kill_tag.gd", &["step"]);
static DELAY: Stock = Stock::new("fc_respawn_delay.gd", &["remaining", "countdown_text"]);
static VITALS: Stock = Stock::new("gs_vitals.gd", &["show_streak"]);
fn age(rows: &Variant, delta: f64, life: f64, fade: f64) -> bool {
    let mut changed = false;
    for i in (0..crate::net_glue::len(rows)).rev() {
        let mut value = rows.call("get", vslice![i]).to::<VarDictionary>();
        let elapsed = value
            .get("age")
            .map_or(0., |age| crate::game_frame::float(&age))
            + delta;
        value.set("age", elapsed);
        if elapsed >= life {
            rows.call("remove_at", vslice![i]);
            changed = true;
        } else if elapsed > life - fade {
            changed = true;
        }
    }
    changed
}
pub(super) fn feed(control: &mut Gd<Control>, delta: f64) {
    let life = num(&control.clone().upcast(), "lifetime_sec");
    if life > 0. && age(&control.get("entries"), delta, life, 0.6) {
        control.queue_redraw();
    }
}
fn medal(hud: &Obj, delta: f64) {
    let Some(mut row) = child(hud, "medal_row") else {
        return;
    };
    if MEDAL.own(&row) != 0 {
        row.call("advance", vslice![delta]);
        return;
    }
    let shown = row.get("shown");
    if crate::net_glue::len(&shown) == 0 {
        return;
    }
    age(&shown, delta, 3.12, 0.5);
    let mut visible = Vec::with_capacity(6);
    for value in shown.to::<AnyArray>().iter_shared() {
        let item = value.to::<VarDictionary>();
        if item
            .get("age")
            .is_some_and(|age| crate::game_frame::float(&age) >= 0.)
        {
            visible.push(item);
        }
    }
    let mid = (visible.len() as f64 - 1.) * 0.5;
    for (index, mut item) in visible.into_iter().enumerate() {
        let target = (index as f64 - mid) * 134.;
        let x = item
            .get("x")
            .map_or(f64::NAN, |v| crate::game_frame::float(&v));
        item.set(
            "x",
            if x.is_nan() {
                target
            } else {
                x + (target - x) * (delta * 12.).min(1.)
            },
        );
    }
    row.queue_redraw();
}
fn prompt_box(size: Vector2, scoped: bool) -> Rect2 {
    let reach = size.x.min(size.y) * 0.32;
    if !scoped {
        return Rect2::new(Vector2::new(-330., 120.), Vector2::new(300., 36.));
    }
    let left = -reach - 312.;
    let centre = (size.y * 0.5 + reach + 46.).min(size.y - 64.);
    let at = if left >= -size.x * 0.5 {
        Vector2::new(left, -18.)
    } else {
        Vector2::new(-150., centre - size.y * 0.5 + 76.)
    };
    Rect2::new(at, Vector2::new(300., 36.))
}
pub(super) fn scope_room(control: &Gd<Control>, hud: &mut Obj, scoped: bool) {
    let size = control.get_size();
    if scoped == flag(hud, "_scoped") && (!scoped || hud.get("_scoped_size") == size.to_variant()) {
        return;
    }
    hud.set("_scoped", &scoped.to_variant());
    hud.set("_scoped_size", &size.to_variant());
    let reach = size.x.min(size.y) * 0.32;
    if let Some(mut row) = child(hud, "medal_row") {
        let y = if scoped {
            (size.y * 0.5 + reach + 46.).min(size.y - 64.)
        } else {
            -1.
        };
        row.set("centre_y", &y.to_variant());
        row.queue_redraw();
    }
    if let Some(mut prompt) = child(hud, "slide_label") {
        let rect = prompt_box(size, scoped);
        for (key, value) in [
            ("offset_left", rect.position.x),
            ("offset_top", rect.position.y),
            ("offset_right", rect.position.x + rect.size.x),
            ("offset_bottom", rect.position.y + rect.size.y),
        ] {
            prompt.set(key, &value.to_variant());
        }
    }
    let left = if scoped { reach + 12. } else { 64. };
    for entry in hud.get("_popups").to::<AnyArray>().iter_shared() {
        if let Ok(mut row) = crate::net_glue::at(&entry, 0).try_to::<Gd<Control>>() {
            row.set("offset_left", &left.to_variant());
            row.set("offset_right", &(left + 464.).to_variant());
        }
    }
}
fn popups(hud: &mut Obj, delta: f64) {
    if BASE.own(hud) & 4 != 0 {
        hud.call("_advance_popups", vslice![delta]);
        return;
    }
    let rows = hud.get("_popups");
    let fade = num(hud, "_scope_hud");
    let mut shifted = false;
    for index in (0..crate::net_glue::len(&rows)).rev() {
        let entry = rows.call("get", vslice![index]);
        let elapsed = crate::game_frame::float(&crate::net_glue::at(&entry, 1)) + delta;
        let life = crate::game_frame::float(&crate::net_glue::at(&entry, 2));
        let row = crate::net_glue::at(&entry, 0)
            .try_to::<Gd<Control>>()
            .ok()
            .filter(Gd::is_instance_valid);
        if elapsed >= life || row.is_none() {
            if let Some(mut row) = row {
                row.queue_free();
            }
            rows.call("remove_at", vslice![index]);
            shifted = true;
            continue;
        }
        let Some(mut row) = row else { continue };
        entry.call("set", vslice![1i64, elapsed]);
        if POPUP.own(&row) != 0 {
            row.call("step", vslice![elapsed]);
        } else {
            let bright = flag(&row.clone().upcast(), "_bright");
            let reveal = if bright {
                1.
            } else {
                (elapsed / 0.16).clamp(0., 1.)
            };
            if let Ok(mut name) = row.get("_name").try_to::<Gd<Label>>() {
                name.set_visible_ratio(if bright {
                    1.
                } else {
                    ((elapsed - 0.08) / 0.16).clamp(0., 1.) as f32
                });
            }
            if !godot::global::is_equal_approx(reveal, num(&row.clone().upcast(), "_reveal")) {
                row.set("_reveal", &reveal.to_variant());
                row.queue_redraw();
            }
        }
        alpha(&mut row, ((1. - elapsed / life) / 0.2).clamp(0., 1.) * fade);
    }
    if shifted {
        for index in 0..crate::net_glue::len(&rows) {
            let entry = rows.call("get", vslice![index]);
            if let Ok(mut row) = crate::net_glue::at(&entry, 0).try_to::<Gd<Control>>() {
                let top = -16. - 34. * index as f64;
                row.set("offset_top", &top.to_variant());
                row.set("offset_bottom", &(top + 32.).to_variant());
            }
        }
    }
}
fn death(frame: &mut Frame) {
    let Some(mut label) = child(&frame.hud, "death_label") else {
        return;
    };
    let dead = frame.live() && !frame.alive;
    let mut text = frame.hud.get("_death_text").stringify();
    if dead
        && let Some(mut delay) = frame
            .game
            .as_ref()
            .and_then(|game| obj(game, "respawn_delay"))
        && let Some(player) = &frame.player
    {
        let id = whole(player, "player_id");
        let own = DELAY.own(&delay);
        let left = if own & 1 != 0 {
            delay.call("remaining", vslice![id]).to()
        } else {
            let waits = delay.get("waits").to::<AnyDictionary>();
            let left = waits.get(id).map_or(0., |v| {
                (v.to::<i64>() - Time::singleton().get_ticks_msec() as i64) as f64 / 1000.
            });
            if left <= 0. && waits.contains_key(id) {
                crate::any_dict::edit(waits, |waits| {
                    waits.remove(id);
                });
            }
            left
        };
        if left > 0. {
            if own & 2 != 0 {
                text = delay.call("countdown_text", vslice![left, text]).to();
            } else {
                let tenths = (left * 10.).ceil() as i64;
                if whole(&delay, "_text_tenths") != tenths
                    || delay.get("_text_over").stringify() != text
                {
                    let prefix = if text.is_empty() {
                        String::new()
                    } else {
                        format!("{text}\n")
                    };
                    let line = format!("{prefix}Respawn in {:.1}", tenths as f64 * 0.1);
                    delay.set("_text_tenths", &tenths.to_variant());
                    delay.set("_text_over", &text.to_variant());
                    delay.set("_text", &line.to_variant());
                }
                text = delay.get("_text").stringify();
            }
        }
    }
    label.set_visible(dead && !text.is_empty());
    if label.get("text").stringify() != text {
        label.set("text", &text.to_variant());
    }
}
fn make_label(hud: &mut Obj, name: &str, preset: i64, offset: Vector2) -> Option<Gd<Label>> {
    static CUSTOM: Stock = Stock::new("fc_hud_base.gd", &["_make_label"]);
    if CUSTOM.own(hud) != 0 {
        return hud
            .call("_make_label", vslice![name, preset, offset])
            .try_to()
            .ok();
    }
    let mut owner = hud.clone().try_cast::<Control>().ok()?;
    let mut label = Label::new_alloc();
    label.set_name(name);
    label.call("set_anchors_preset", vslice![preset]);
    label.set("offset_top", &offset.y.to_variant());
    label.set("grow_horizontal", &2i64.to_variant());
    label.set("horizontal_alignment", &1i64.to_variant());
    label.set("mouse_filter", &2i64.to_variant());
    label.add_theme_font_override("font", &super::glance::font(0));
    label.add_theme_font_size_override("font_size", 17);
    label.add_theme_color_override(
        "font_outline_color",
        Color::from_rgba(0.02, 0.02, 0.05, 0.85),
    );
    label.add_theme_constant_override("outline_size", 6);
    owner.add_child(&label);
    Some(label)
}

fn prepare_points(hud: &mut Obj) {
    static PREPARE: Stock = Stock::new("fc_hud.gd", &["_prepare_points", "_place_points"]);
    let hooks = PREPARE.own(hud);
    if hooks & 1 != 0 {
        hud.call("_prepare_points", &[]);
        return;
    }
    let shift = hud.get("_points_shift").to::<Vector2>();
    for (key, name, offset, tint) in [
        (
            "points_label",
            "Points",
            8.,
            Color::from_rgb(1., 0.82, 0.25),
        ),
        (
            "app_points_label",
            "AppPoints",
            34.,
            Color::from_rgb(0.55, 0.85, 1.),
        ),
    ] {
        if obj(hud, key).is_some() {
            continue;
        }
        let Some(mut label) = make_label(hud, name, 0, Vector2::new(0., offset)) else {
            continue;
        };
        label.set("grow_horizontal", &1i64.to_variant());
        label.set("horizontal_alignment", &0i64.to_variant());
        label.set("offset_left", &(8. + shift.x).to_variant());
        label.set("offset_top", &(offset + shift.y).to_variant());
        label.add_theme_color_override("font_color", tint);
        hud.set(key, &label.to_variant());
        if hooks & 2 != 0 {
            hud.call("_place_points", &[]);
        }
    }
}
fn points(frame: &mut Frame) {
    if frame.own & 256 != 0 {
        let present_points = frame.live();
        frame.hud.call("_present_points", vslice![present_points]);
        return;
    }
    prepare_points(&mut frame.hud);
    let count = frame
        .game
        .as_ref()
        .and_then(|game| obj(game, "drops"))
        .and_then(|drops| {
            drops
                .get("points")
                .to::<AnyDictionary>()
                .get(whole(frame.player.as_ref()?, "player_id"))
        })
        .map_or(0, |v| v.to::<i64>());
    let word = |value: i64| {
        format!(
            "{} {}",
            value,
            if value.abs() == 1 { "point" } else { "points" }
        )
    };
    show(&frame.hud, "points_label", count > 0);
    if count != whole(&frame.hud, "_points_shown") {
        frame.hud.set("_points_shown", &count.to_variant());
        crate::game_hud::label(&frame.hud, "points_label", &word(count));
    }
    let app = frame
        .player
        .as_ref()
        .filter(|player| flag(player, "app_points_on"));
    show(&frame.hud, "app_points_label", app.is_some());
    let text = app.map_or_else(String::new, |p| {
        format!("App points {}", whole(p, "app_points"))
    });
    crate::game_hud::label(&frame.hud, "app_points_label", &text);
    let before = whole(&frame.hud, "_points_seen");
    if before >= 0 && count > before {
        let points = GString::from(&format!("+{}", word(count - before)));
        if POPUPS.own(&frame.hud) != 0 {
            frame.hud.call("popup", vslice![points]);
        } else {
            super::glance::popup(&mut frame.hud, points, GString::default(), 1.3);
        }
    }
    frame.hud.set("_points_seen", &count.to_variant());
}
pub(super) fn present(frame: &mut Frame, delta: f64) {
    if obj(&frame.hud, "hit_marker").is_none() {
        frame.hud.call("_build_feedback", &[]);
    }
    if obj(&frame.hud, "death_label").is_none() {
        static PREPARE: Stock = Stock::new("fc_hud.gd", &["_prepare_death_label"]);
        if PREPARE.own(&frame.hud) != 0 {
            frame.hud.call("_prepare_death_label", &[]);
        } else if let Some(mut label) =
            make_label(&mut frame.hud, "Death", 5, Vector2::new(0., 222.))
        {
            label.add_theme_font_size_override("font_size", 22);
            frame.hud.set("death_label", &label.to_variant());
        }
    }
    if let Some(mut vitals) = child(&frame.hud, "vitals") {
        let count = frame
            .player
            .as_ref()
            .and_then(|p| {
                frame
                    .hud
                    .get("streaks")
                    .to::<AnyDictionary>()
                    .get(whole(p, "player_id"))
            })
            .map_or(0, |v| v.to::<i64>());
        if VITALS.own(&vitals) != 0 {
            vitals.call("show_streak", vslice![count, 10i64]);
        } else {
            let prior = whole(&vitals.clone().upcast(), "streak");
            let full = whole(&vitals.clone().upcast(), "streak_full");
            if prior != count || full != 10 {
                if count > prior {
                    vitals.set("_since_streak", &0.0f64.to_variant());
                }
                if full == 0 {
                    vitals.set(
                        "_shown_streak",
                        &(count as f64 / 10.).clamp(0., 1.).to_variant(),
                    );
                }
                vitals.set("streak", &count.to_variant());
                vitals.set("streak_full", &10i64.to_variant());
                vitals.queue_redraw();
            }
        }
    }
    medal(&frame.hud, delta);
    if let Some(mut notice) = child(&frame.hud, "notice_label") {
        notice.set_visible(!flag(&frame.hud, "overlay_open"));
        let age = num(&frame.hud, "_notice_age") + delta;
        frame.hud.set("_notice_age", &age.to_variant());
        alpha(&mut notice, ((4. - age) / 0.5).clamp(0., 1.));
    }
    death(frame);
    points(frame);
    popups(&mut frame.hud, delta);
}
pub(super) fn room(control: &Gd<Control>, hud: &mut Obj) {
    let cover = crate::game_hud::covered_rect(control);
    if let Some(mut slots) = child(hud, "slots") {
        let mut bottom = f64::NEG_INFINITY;
        if cover.has_area() {
            let rect = slots.get_transform() * Rect2::new(Vector2::ZERO, slots.get_size());
            if cover.position.x < rect.position.x + rect.size.x
                && cover.position.x + cover.size.x > rect.position.x
                && cover.position.y < rect.position.y + rect.size.y
            {
                bottom = f64::from(cover.position.y + cover.size.y - rect.position.y);
            }
        }
        let before = num(&slots.clone().upcast(), "cover_bottom");
        if before != bottom && !godot::global::is_equal_approx(before, bottom) {
            super::loadout::cover(&mut slots, bottom);
        }
    }
    if BUILD.own(hud) & 2 != 0 {
        hud.call("_dim_radar", vslice![cover]);
    } else if let Some(mut radar) = child(hud, "radar") {
        let covered = cover.has_area()
            && cover.intersects(Rect2::new(radar.get_position(), radar.get_size()));
        if covered != flag(&radar.clone().upcast(), "_covered") {
            radar.set("_covered", &covered.to_variant());
            let opacity = num(&radar.clone().upcast(), "opacity");
            alpha(&mut radar, opacity * if covered { 0.25 } else { 1. });
        }
    }
    if cover.has_area()
        && let Some(mut notice) = child(hud, "notice_label")
    {
        let text = notice.get("text").stringify().to_string();
        if text.starts_with("Vote: ")
            && !text.contains("!yes")
            && text.rsplit_once(" (").is_some_and(|(_, tail)| {
                tail.strip_suffix("s)")
                    .is_some_and(|n| n.parse::<i64>().is_ok())
            })
        {
            notice.set("text", &GString::new().to_variant());
        }
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFcDamageDirections {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimFcDamageDirections {
    fn process(&mut self, delta: f64) {
        let mut control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let hits = control.get("_hits");
        age(&hits, delta, num(&control.clone().upcast(), "life_sec"), 0.);
        if crate::net_glue::len(&hits) == 0 {
            control.set_process(false);
        }
        control.queue_redraw();
    }
    fn draw(&mut self) {
        let mut control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let Some(camera) = control.get_viewport().and_then(|view| view.get_camera_3d()) else {
            return;
        };
        let inverse = camera.get_global_transform().affine_inverse();
        let centre = control.get_size() * 0.5;
        let radius = num(&control.clone().upcast(), "ring_radius") as f32;
        let size = num(&control.clone().upcast(), "chevron_size") as f32;
        let life = num(&control.clone().upcast(), "life_sec");
        let tint = control.get("colour").to::<Color>();
        for entry in control.get("_hits").to::<AnyArray>().iter_shared() {
            let row = entry.to::<VarDictionary>();
            let Some(source) = row.get("source") else {
                continue;
            };
            let local = inverse * source.to::<Vector3>();
            let angle = local.x.atan2(-local.z);
            let out = Vector2::new(angle.sin(), -angle.cos());
            let side = Vector2::new(-out.y, out.x) * size * 0.7;
            let tip = centre + out * radius;
            let base = tip - out * size;
            let mut colour = tint;
            colour.a *=
                (1. - row.get("age").map_or(0., |v| v.to::<f64>()) / life).clamp(0., 1.) as f32;
            control.draw_colored_polygon(
                &PackedVector2Array::from(&[tip, base + side, base - side][..]),
                colour,
            );
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFcPortraitCache {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimFcPortraitCache {
    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if Engine::singleton().get_process_frames() as i64
            - whole(&node.clone().upcast(), "_last_build")
            < 2
        {
            return;
        }
        let posing = node.get("_posing");
        for value in posing.to::<AnyArray>().iter_shared() {
            if let Ok(mut person) = value.try_to::<Gd<Node>>()
                && person.is_instance_valid()
            {
                person.queue_free();
            }
        }
        posing.call("clear", &[]);
        if let Ok(studio) = node.get("_studio").try_to::<Gd<Node>>()
            && studio.is_instance_valid()
            && studio.is_inside_tree()
        {
            node.remove_child(&studio);
        }
        node.set_process(false);
    }
}

#[godot_api(secondary)]
impl GSSimHudNode {
    #[func(gd_self)]
    pub(crate) fn popup(
        this: Gd<Self>,
        text: GString,
        #[opt(default=&GString::new())] tail: GString,
        #[opt(default = 1.3)] life: f64,
    ) {
        super::glance::popup(&mut this.upcast(), text, tail, life);
    }
    /// Ages the medal row by [param delta] seconds, as a frame does.
    #[func(gd_self)]
    fn advance_medals(this: Gd<Self>, delta: f64) {
        medal(&this.upcast(), delta);
    }
    /// Ages the score popups by [param delta] seconds, as a frame does.
    #[func(gd_self)]
    fn advance_popups(this: Gd<Self>, delta: f64) {
        popups(&mut this.upcast(), delta);
    }
}
