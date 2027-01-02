// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use godot::builtin::AnyArray;
use godot::classes::{ILabel, Label, Time};

pub(super) fn remaining(game: &Obj, config: &Obj, phase: i64) -> f64 {
    let elapsed = num(game, "phase_elapsed");
    match phase {
        1 if flag(config, "instant_death")
            || child(game, "stage").is_some_and(|s| flag(&s, "instant")) =>
        {
            0.0
        }
        1 => num(config, "countdown_seconds") - elapsed,
        2 => limit(game, config, Kind::Course, false) - num(game, "course_elapsed"),
        3 => num(config, "handover_seconds") - elapsed,
        4 => num(config, "finale_seconds") - elapsed,
        _ => 0.0,
    }
}

fn caption(f: &mut Frame) -> String {
    if f.hooks & 4 != 0 {
        return f.hud.call("_phase_line", &[]).to_string();
    }
    if !f.playable {
        return "waiting for players".to_owned();
    }
    let watching = f.player.as_ref().is_some_and(|p| flag(p, "watching"));
    match f.phase {
        1 => "get ready".to_owned(),
        2 => {
            if let Some(player) = f.player.as_ref().filter(|p| flag(p, "finished")) {
                return format!(
                    "finished #{} in {:.1} s",
                    whole(player, "place"),
                    num(player, "finish_seconds")
                );
            }
            format!("{:.1} s", num(&f.game, "course_elapsed"))
        }
        3 if watching => "the final death — you are watching".to_owned(),
        3 => "the final death — grab something".to_owned(),
        4 if watching => "watching the final death".to_owned(),
        4 => {
            let carrying = f
                .player
                .as_ref()
                .and_then(|p| child(p, "grab"))
                .is_some_and(|g| !g.get("carried").is_nil());
            match (carrying, f.touch) {
                (true, true) => "carrying — FIRE to throw, GRAB to drop",
                (true, false) => "carrying — click to throw, E to drop",
                (false, true) => "last one standing — GRAB picks things up",
                (false, false) => "last one standing — E picks things up",
            }
            .to_owned()
        }
        _ => "between rounds".to_owned(),
    }
}

fn damage(f: &mut Frame, health: Option<Obj>, delta: f64) {
    f.vitals(health.clone());
    let mut flash = 0.0;
    let mut value = -1.0;
    if let Some(hp) = health {
        value = num(&hp, "health");
        if f.hooks & 16 != 0 {
            f.hud.call("_feel_damage", vslice![value, delta]);
            return;
        }
        let previous = num(&f.hud, "_health_seen");
        let duration = if previous >= 0.0 && value < previous - 0.01 {
            0.45
        } else {
            num(&f.hud, "_hurt_flash")
        };
        flash = (duration - delta).max(0.0);
        let t = Time::singleton().get_ticks_msec() as f64;
        let shake = Vector2::new((t * 0.09).sin() as f32, (t * 0.13).cos() as f32)
            * (6.0 * flash / 0.45) as f32;
        let rect = if flag(&f.hud, "_touch_room") {
            f.hud.get("_touch_vitals").to::<Rect2>()
        } else {
            Rect2::new(Vector2::new(24.0, -262.0), Vector2::new(340.0, 56.0))
        };
        if let Some(mut vitals) = child(&f.hud, "vitals") {
            let at = rect.position + shake;
            for (field, v) in [
                ("offset_left", at.x),
                ("offset_right", at.x + rect.size.x),
                ("offset_top", at.y),
                ("offset_bottom", at.y + rect.size.y),
            ] {
                vitals.set(field, &v.to_variant());
            }
        }
    }
    f.hud.set("_health_seen", &value.to_variant());
    f.hud.set("_hurt_flash", &flash.to_variant());
    if let Some(mut wash) = child(&f.hud, "_hurt_wash") {
        let mut color = wash.get("color").to::<Color>();
        color.a = (0.28 * flash / 0.45) as f32;
        wash.set("color", &color.to_variant());
    }
}

fn place(f: &Frame, player: &Obj) -> String {
    if f.phase != 2 {
        return String::new();
    }
    let Some(runners) = child(&f.game, "runners") else {
        return String::new();
    };
    let id = player.get("player_id").to::<StringName>();
    #[cfg(all(feature = "course", feature = "hazards"))]
    let order = runners
        .get("_native")
        .try_to::<Gd<crate::wipeout::runners::GSSimWipeoutRunners>>()
        .ok()
        .map(|r| {
            r.bind()
                .race_order(f.game.get("players").to::<AnyDictionary>())
        })
        .unwrap_or_default();
    #[cfg(not(all(feature = "course", feature = "hazards")))]
    let order = runners
        .clone()
        .call("race_order", &[f.game.to_variant()])
        .to::<Array<StringName>>();
    if order.len() < 2 {
        return String::new();
    }
    let Some(index) = order.iter_shared().position(|v| v == id) else {
        return String::new();
    };
    let n = index + 1;
    let suffix = if (11..=13).contains(&(n % 100)) {
        "th"
    } else {
        match n % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        }
    };
    format!("{n}{suffix} of {}", order.len())
}

fn progress(f: &mut Frame, stage: Option<&Obj>) {
    if f.hooks & 8 != 0 {
        f.hud.call("_draw_progress", &[]);
        return;
    }
    let Some(mut fill) = child(&f.hud, "_tilt_fill") else {
        return;
    };
    if child(&f.hud, "_tilt_back").is_none() {
        return;
    }
    let on =
        !f.blind && f.player.is_some() && f.phase != 0 && stage.is_some_and(|s| flag(s, "_course"));
    visible(&f.hud, "_tilt_back", on);
    visible(&f.hud, "_tilt_fill", on);
    if !on {
        label(&f.hud, "_place", "");
        return;
    }
    let player = f.player.as_ref().unwrap();
    if child(&f.hud, "_place").is_some() {
        label(&f.hud, "_place", &place(f, player));
    }
    let doc = stage.unwrap().get("doc").to::<VarDictionary>();
    let steps = doc
        .get("checkpoints")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .map_or(1, |a| a.len() as i64 + 1);
    let finished = flag(player, "finished");
    let done = if finished {
        steps
    } else {
        whole(player, "checkpoint") + 1
    };
    let fraction = (done as f64 / steps as f64).clamp(0.0, 1.0);
    let right = num(&f.hud, "_tilt_left") + num(&f.hud, "_tilt_width") * fraction;
    let color = if finished {
        Color::from_rgba(0.98, 0.80, 0.30, 0.95)
    } else {
        Color::from_rgba(0.40, 0.72, 0.95, 0.9)
    };
    fill.set("offset_right", &right.to_variant());
    fill.set("color", &color.to_variant());
}

fn field(f: &mut Frame, fighting: bool) {
    let players = f.game.get("players").to::<AnyDictionary>();
    let remote = !flag(&f.game, "authoritative");
    if fighting {
        let mut up = whole(&f.game, "remote_alive");
        if !remote || up < 0 {
            #[cfg(all(feature = "course", feature = "hazards"))]
            {
                up = f
                    .game
                    .get("_watch")
                    .try_to::<Gd<crate::wipeout::watch::GSSimWipeoutWatch>>()
                    .ok()
                    .map_or(0, |w| w.bind().up(players.values_array()));
            }
            #[cfg(not(all(feature = "course", feature = "hazards")))]
            {
                up = f.game.call("alive_count", &[]).to();
            }
        }
        label(&f.hud, "_field", &format!("{up} still up"));
    } else {
        let mut across = whole(&f.game, "remote_finished");
        if !remote || across < 0 {
            across = whole(&f.game, "_finish_count");
        }
        label(
            &f.hud,
            "_field",
            &format!("{across} across of {}", players.len()),
        );
    }
}

pub(super) fn present(f: &mut Frame, delta: f64) {
    let caption = caption(f);
    f.time(&caption, "");
    let stage = child(&f.game, "stage");
    let title = stage
        .as_ref()
        .and_then(|s| s.get("doc").to::<VarDictionary>().get("name"))
        .map_or_else(String::new, |v| v.to_string());
    label(&f.hud, "_special", &title);
    let fighting = matches!(f.phase, 3 | 4);
    let shows = fighting || matches!(f.phase, 1 | 2) && flag(&f.config, "health_enabled");
    let health = f
        .player
        .as_ref()
        .filter(|p| shows && !flag(p, "watching"))
        .and_then(|p| child(p, "health"));
    damage(f, health, delta);
    let course = whole(&f.game, "_courses_run");
    if whole(&f.hud, "_course_seen") != course {
        if course > 1 && f.phase == 1 {
            let text = format!(
                "COURSE {course} OF {}",
                whole(&f.config, "courses_per_round")
            );
            if BASE.own(&f.hud) & 2 != 0 {
                f.hud.call("shout", vslice![text, 3.0f64]);
            } else {
                label(&f.hud, "_shout", &text);
                f.hud.set("_shout_for", &3.0f64.to_variant());
            }
        }
        f.hud.set("_course_seen", &course.to_variant());
    }
    field(f, fighting);
    if f.hooks & 32 != 0 {
        f.hud.call("_draw_ammo", &[]);
    } else {
        f.ammo(!f.blind && f.player.as_ref().is_some_and(alive));
    }
    if flag(&f.hud, "_touch_room") {
        let left = if f.hooks & 64 != 0 {
            f.hud.call("_cluster_left", &[]).to::<f64>()
        } else if let Some(mut buttons) =
            child(&f.hud, "_touch_buttons").filter(|b| b.has_method("footprint"))
        {
            let footprint = buttons.call("footprint", &[]).to::<Rect2>();
            let width = f
                .hud
                .get("_root")
                .to::<Gd<Control>>()
                .get_viewport_rect()
                .size
                .x;
            if footprint.size == Vector2::ZERO || footprint.position.x < width * 0.5 {
                -1.0
            } else {
                footprint.position.x as f64
            }
        } else {
            -1.0
        };
        if !godot::global::is_equal_approx(left, num(&f.hud, "_buttons_left")) {
            f.hud.call("_apply_touch_layout", &[]);
        }
    }
    progress(f, stage.as_ref());
}

#[derive(GodotClass)]
#[class(base=Label,init)]
pub struct GSSimWipeoutBlurb {
    base: Base<Label>,
}

#[godot_api]
impl ILabel for GSSimWipeoutBlurb {
    fn process(&mut self, delta: f64) {
        let mut label = self.to_gd().upcast::<Label>();
        let _free = self.base_mut();
        let left = num(&label.clone().upcast(), "_left");
        if left <= 0.0 {
            return;
        }
        let next = left - delta;
        label.set("_left", &next.to_variant());
        let mut tint = label.get_modulate();
        tint.a = next.clamp(0.0, 1.0) as f32;
        label.set_modulate(tint);
        if next <= 0.0 {
            label.set_visible(false);
        }
    }
}
