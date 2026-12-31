//! The local HUD clock, health cues and screen overlays.
use super::object;
mod plate;
mod weapon;
use crate::{zz_asks, zz_survivor as player};
use godot::classes::{CanvasItem, CanvasLayer, ColorRect, ICanvasLayer, ShaderMaterial, Time};
use godot::prelude::*;

type Obj = Gd<Object>;
fn obj(of: &Obj, name: &str) -> Option<Obj> {
    object(of.get(name))
}
fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}
fn num(of: &Obj, name: &str) -> f64 {
    of.get(name).try_to().unwrap_or_default()
}
fn int(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to().unwrap_or_default()
}
fn rect(of: &Obj, name: &str) -> Option<Gd<ColorRect>> {
    of.get(name).try_to().ok()
}

fn timer(hud: &mut Obj, clock: &str, labels: &[&str], delta: f64) {
    let left = (num(hud, clock) - delta).max(0.0);
    hud.set(clock, &left.to_variant());
    for label in labels {
        if let Some(mut node) = obj(hud, label) {
            node.set("visible", &(left > 0.0).to_variant())
        }
    }
}

fn streak(hud: &mut Obj, game: &Obj, me: &Obj) {
    let now = zz_asks::now(game);
    let kills = int(me, "commons_killed") + int(me, "specials_killed");
    let last = int(hud, "_streak_kills");
    let at = num(hud, "_streak_at");
    let expired = now - at > 6.0;
    let mut run = if expired { 0 } else { int(hud, "_streak") };
    if last < 0 || kills < last {
        run = 0
    } else if kills > last {
        run += kills - last
    }
    if kills != last {
        hud.set("_streak_at", &now.to_variant());
        hud.set("_streak_kills", &kills.to_variant());
    }
    hud.set("_streak", &run.to_variant());
    if let Some(mut vitals) = obj(hud, "vitals") {
        let full = if run > 0 { 10i64 } else { 0 };
        if int(&vitals, "streak") == run && int(&vitals, "streak_full") == full {
            return;
        }
        vitals.call("show_streak", &vslice![run, full]);
    }
}

fn fade(hud: &Obj, name: &str, target: f32, step: f32) {
    let Some(mut item) = hud.get(name).try_to::<Gd<CanvasItem>>().ok() else {
        return;
    };
    let mut color = item.get_modulate();
    color.a += (target - color.a).clamp(-step, step);
    item.set_modulate(color);
    item.set_visible(color.a > 0.001);
}

fn air(hud: &Obj, game: &Obj, me: &Obj) {
    let Some(water) = obj(game, "water_rules") else {
        return;
    };
    let seconds = num(&water, "drown_seconds");
    let fraction = (num(me, "air") / seconds.max(0.001)).clamp(0.0, 1.0) as f32;
    let show = seconds > 0.0 && (flag(me, "submerged") || fraction < 0.999);
    if let Some(mut back) = rect(hud, "_air_back") {
        back.set_visible(show)
    }
    if let Some(mut fill) = rect(hud, "_air_fill") {
        fill.set_visible(show && fraction > 0.0);
        if show {
            let left = fill.get_offset(godot::global::Side::LEFT);
            fill.set_offset(godot::global::Side::RIGHT, left + 200.0 * fraction);
            fill.set_color(if fraction > 0.0 {
                Color::from_rgb(0.55, 0.85, 1.0)
            } else {
                Color::from_rgb(0.95, 0.2, 0.15)
            });
        }
    }
}

fn overlays(hud: &Obj, game: &Obj, me: &Obj, delta: f64) {
    let Some(config) = obj(game, "config") else {
        return;
    };
    let step = (delta.max(0.0) / 0.25) as f32;
    let alive = player::is_alive(me);
    let down = player::is_down(me);
    let low = alive
        && !down
        && obj(me, "health").is_some_and(|h| num(&h, "health") < num(&config, "limp_health"));
    let pulse = 0.12 + 0.08 * (Time::singleton().get_ticks_msec() as f32 * 0.006).sin();
    for (name, enabled, alpha, rate) in [
        ("_bile", flag(me, "biled"), 0.42, 1.0),
        ("_wet", flag(me, "submerged"), 0.38, 2.0),
        (
            "_blind",
            flag(me, "blinded") || flag(me, "box_blind"),
            1.0,
            0.5,
        ),
        ("_fire", flag(me, "burning"), 0.18, 1.0),
        (
            "_grey",
            alive && !down && int(me, "incaps") >= int(&config, "max_incaps"),
            0.35,
            0.3,
        ),
        ("_down_edge", alive && down, 1.0, 1.0),
        ("_low", low || down, pulse, 1.0),
    ] {
        fade(hud, name, if enabled { alpha } else { 0.0 }, step * rate)
    }
    air(hud, game, me);
    if let Some(mut goo) = obj(hud, "_goo") {
        goo.set("per_stack_amount", &config.get("goo_screen_per_stack"));
        goo.set("max_amount", &config.get("goo_screen_max"));
        if let Ok(mut native) = goo
            .get("_native")
            .try_to::<Gd<crate::gs_fx::goo::GSSimFxGoo>>()
        {
            native.bind_mut().set_status(
                int(me, "goo_stacks"),
                1.0,
                num(&goo, "per_stack_amount"),
                num(&goo, "max_amount"),
                num(&goo, "status_fade_out"),
            );
            goo.cast::<godot::classes::Node>().set_process(true);
        }
    }
    if let Some(mut senses) = obj(hud, "senses") {
        let flashed = flag(me, "flashed");
        if flashed != flag(&senses, "_was_flashed") {
            if flashed {
                senses.call("flash", &vslice![me]);
            } else {
                senses.set("_was_flashed", &false.to_variant())
            }
        }
    }
}

fn hurt(hud: &Obj, delta: f64) {
    let size = hud
        .clone()
        .cast::<CanvasLayer>()
        .get_viewport()
        .map_or(Vector2::new(1280.0, 720.0), |v| v.get_visible_rect().size);
    let reach = size.x.min(size.y) * 0.16;
    let marks = zz_asks::list(hud, "_hurt_marks");
    let edges = [
        (-60.0, -reach - 8.0, 120.0, 8.0),
        (reach, -60.0, 8.0, 120.0),
        (-60.0, reach, 120.0, 8.0),
        (-reach - 8.0, -60.0, 8.0, 120.0),
    ];
    for (row, (x, y, w, h)) in marks.iter_shared().zip(edges) {
        let Ok(mut mark) = row.try_to::<VarDictionary>() else {
            continue;
        };
        let left = (mark
            .get("left")
            .and_then(|v| v.try_to::<f64>().ok())
            .unwrap_or_default()
            - delta)
            .max(0.0);
        mark.set("left", left);
        let Some(mut rect) = mark
            .get("rect")
            .and_then(|v| v.try_to::<Gd<ColorRect>>().ok())
        else {
            continue;
        };
        let mut color = rect.get_color();
        color.a = (left / 1.2).clamp(0.0, 1.0) as f32 * 0.7;
        rect.set_color(color);
        rect.set_position(Vector2::new(x, y));
        rect.set_size(Vector2::new(w, h));
    }
}

fn effects(hud: &mut Obj, me: &Obj, root: &Obj) {
    let rows = zz_asks::list(hud, "_effect_rows");
    let since = Time::singleton().get_ticks_msec() as f64 / 1000.0 - num(hud, "_effects_at");
    let mut sig = if rows.is_empty() {
        0
    } else {
        rows.len() as i64 + 1
    };
    let mut hide = false;
    let mut rush = false;
    for (i, value) in rows.iter_shared().enumerate() {
        let Ok(row) = value.try_to::<AnyDictionary>() else {
            continue;
        };
        let seconds = row
            .get("seconds")
            .and_then(|v| v.try_to::<f64>().ok())
            .unwrap_or_default();
        if seconds >= 0.0 && seconds <= since {
            continue;
        }
        let who = row.get("who").map_or_else(GString::new, |v| v.stringify());
        if !who.is_empty() && who != "everybody" && who != me.get("display_name").stringify() {
            continue;
        }
        let remain = if seconds >= 0.0 {
            (seconds - since).ceil() as i64
        } else {
            -1
        };
        sig = sig
            .wrapping_mul(1_000_003)
            .wrapping_add(i as i64 * 7919 + remain);
        if let Some(id) = row.get("id") {
            hide |= id.stringify() == "real-life";
            rush |= id.stringify() == "im-the-upgrade";
        }
    }
    if int(hud, "_effects_sig") != sig {
        hud.set("_effects_sig", &sig.to_variant());
        if rows.is_empty() {
            if let Some(mut effects) = obj(hud, "_effects") {
                effects.call("clear", &[]);
            }
        } else {
            hud.call("_effects_rebuild", &vslice![since]);
        }
    }
    if let Some(mut senses) = obj(hud, "senses") {
        let target = if rush { 0.35 } else { 0.0 };
        if num(&senses, "_rush") != target {
            senses.call("set_rush", &vslice![target]);
        }
    }
    let layer = if hide { 0 } else { 1 };
    let scope = obj(hud, "scope");
    for node in root
        .clone()
        .cast::<godot::classes::Node>()
        .get_children()
        .iter_shared()
    {
        let Ok(mut item) = node.try_cast::<CanvasItem>() else {
            continue;
        };
        if scope.as_ref() == Some(item.upcast_ref::<Object>()) {
            continue;
        }
        if item.get_visibility_layer() != layer {
            item.set_visibility_layer(layer)
        }
    }
}

fn hidden(hud: &Obj) {
    let Some(elements) = obj(hud, "elements") else {
        return;
    };
    let shown = zz_asks::dict(&elements, "visible_by_id");
    for (id, nodes) in zz_asks::dict(hud, "_element_nodes").iter_shared() {
        if shown.get(&id).is_none_or(|v| v.booleanize()) {
            continue;
        }
        if let Ok(nodes) = nodes.try_to::<AnyArray>() {
            for value in nodes.iter_shared() {
                if let Ok(mut item) = value.try_to::<Gd<CanvasItem>>() {
                    item.set_visible(false)
                }
            }
        }
    }
}

fn clock(hud: &mut Obj, game: &Obj) {
    let hold = crate::zz_ticks::net::survival_state(game);
    let index = zz_asks::current_objective(game);
    let current = |field: &str| {
        zz_asks::list(game, field)
            .get(index as usize)
            .unwrap_or_default()
    };
    let tenths = |sec: f64| (sec * 10.0).floor() as i64;
    let authoritative = flag(game, "authoritative");
    let next = if authoritative {
        obj(game, "match_node")
            .filter(|m| int(m, "state") == 4)
            .and_then(|m| {
                let rate = num(&obj(&m, "config")?, "tick_rate").max(1.0);
                let elapsed = (int(game, "_tick") - int(&m, "state_since_tick")) as f64 / rate;
                Some((num(&obj(&m, "rules")?, "intermission_sec") - elapsed).max(0.0))
            })
            .unwrap_or(-1.0)
    } else {
        num(game, "remote_next_round")
    };
    let grace = if authoritative {
        if obj(game, "config").is_some_and(|c| int(&c, "grace_hud") == 1) {
            obj(game, "grace")
                .filter(|g| flag(g, "_active"))
                .map_or(0.0, |g| num(&g, "left"))
        } else {
            0.0
        }
    } else {
        num(game, "remote_grace_left")
    };
    let sig = varray![
        game.get("phase"),
        zz_asks::is_survival(game),
        hold,
        tenths(next),
        game.get(if authoritative {
            "next_map_id"
        } else {
            "remote_next_map"
        }),
        zz_asks::dict(game, "map_doc")
            .get("name")
            .unwrap_or_default(),
        zz_asks::dict(game, "map_doc").get("id").unwrap_or_default(),
        tenths(num(game, "survival_elapsed")),
        game.get("survival_goal"),
        index,
        current("objective_states"),
        tenths(current("objective_progress").try_to().unwrap_or_default()),
        tenths(zz_asks::now(game)),
        tenths(grace)
    ]
    .to_variant()
    .hash_u32() as i64;
    if sig != int(hud, "_top_sig") {
        hud.set("_top_sig", &sig.to_variant());
        hud.get("_top_rebuild_fn").to::<Callable>().call(&[]);
    }
    if let Some(mut strip) = obj(hud, "strip") {
        let text = hud.get("_top_clock").stringify();
        let low = flag(hud, "_top_clock_low");
        let target = if text.is_empty() {
            GString::new()
        } else {
            hud.get("_top_under").stringify()
        };
        if strip.get("clock").stringify() != text
            || flag(&strip, "clock_low") != low
            || strip.get("target").stringify() != target
        {
            strip.call("show_clock", &vslice![text, low, target]);
        }
    }
}

pub(crate) fn process(mut hud: Obj, delta: f64) {
    let Some(game) = obj(&hud, "game") else {
        return;
    };
    if let Some(mut bar) = obj(&hud, "_nav_bar") {
        let percent = crate::zz_ticks::net::nav_percent(&game);
        if percent >= 0 || int(&bar, "shown_percent") != percent {
            bar.call("show_percent", &vslice![percent]);
        }
    }
    let (Some(root), Some(me)) = (obj(&hud, "_root"), obj(&hud, "player")) else {
        return;
    };
    timer(&mut hud, "_shout_for", &["_shout"], delta);
    timer(&mut hud, "_banner_for", &["_banner", "_banner_line"], delta);
    clock(&mut hud, &game);
    plate::health(&mut hud, &game, &me);
    streak(&mut hud, &game, &me);
    plate::stamina(&mut hud, &me);
    plate::team(&mut hud, &game, &me);
    weapon::draw(&mut hud, &me);
    plate::hands(&hud, &me);
    overlays(&hud, &game, &me, delta);
    hurt(&hud, delta);
    hidden(&hud);
    effects(&mut hud, &me, &root);
}

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimZzBloodNode {
    base: Base<CanvasLayer>,
}

#[godot_api]
impl ICanvasLayer for GSSimZzBloodNode {
    fn process(&mut self, delta: f64) {
        let mut hud = self.to_gd().upcast::<Object>();
        let mut spots = hud.get("_spots").to::<PackedVector4Array>();
        let mut ages = hud.get("_ages").to::<PackedFloat32Array>();
        let mut showing = false;
        for (spot, age) in spots.as_mut_slice().iter_mut().zip(ages.as_mut_slice()) {
            if spot.w <= 0.0 {
                continue;
            }
            *age += delta as f32;
            if *age > 1.2 {
                spot.w = (spot.w - 0.45 * delta as f32).max(0.0)
            }
            showing = true;
        }
        hud.set("_ages", &ages.to_variant());
        hud.set("_spots", &spots.to_variant());
        if let Ok(mut paint) = hud.get("_paint").try_to::<Gd<ShaderMaterial>>() {
            paint.set_shader_parameter("spots", &spots.to_variant());
        }
        if !showing {
            self.base_mut().set_visible(false);
            self.base_mut().set_process(false);
        }
    }
}
