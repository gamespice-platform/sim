//! Native health plate, team, stamina and use cues.
use super::{Obj, flag, int, num, obj, player, rect, zz_asks};
use godot::builtin::Side;
use godot::classes::{CanvasItem, ColorRect, Control, Label, Time};
use godot::prelude::*;

fn key(action: &str) -> GString {
    let mut map = godot::classes::InputMap::singleton();
    let event = map.action_get_events(&StringName::from(action)).get(0);
    event.map_or_else(|| GString::from("—"), |e| e.as_text())
}

pub(super) fn kit_rows(hud: &Obj) -> VarArray {
    let mut rows = VarArray::new();
    let defibs = obj(hud, "player").map_or(0, |me| int(&me, "defibs"));
    if defibs > 0 {
        let key = zz_asks::list(hud, "_kit_keys").get(2).unwrap_or_default();
        rows.push(&varray![format!("defibrillator x{defibs}"), &key].to_variant());
    }
    rows
}

pub(super) fn status_words(sig: i64) -> VarArray {
    let text = match sig {
        0 | 2 | 3 => return VarArray::new(),
        1 => "Getting up…".into(),
        4 => "Dead. Wait to be rescued.".into(),
        5 => "Dead.".into(),
        6 => "LAST LIFE — the next down is death".into(),
        _ => {
            let n = sig - 100;
            format!("{n} down{} left", if n == 1 { "" } else { "s" })
        }
    };
    varray![text]
}

pub(super) fn team_words(kind: i64, value: i64, other: &Obj) -> GString {
    match kind {
        1 => "dead".into(),
        2 => GString::from(&format!("HELD ({})", other.get("pin_kind").stringify())),
        3 => "DOWN".into(),
        4 => GString::from(&value.to_string()),
        _ => GString::new(),
    }
}

fn hints(hud: &mut Obj, me: &Obj) {
    let keys = varray![&key("zz_heal"), &key("zz_pills"), &key("zz_use")];
    let sig = int(me, "medkits") + (int(me, "pills") << 10) + (int(me, "defibs") << 20);
    if sig != int(hud, "_kit_sig") || keys.to_variant() != hud.get("_kit_keys") {
        hud.set("_kit_sig", &sig.to_variant());
        hud.set("_kit_keys", &keys.to_variant());
        let build = hud.get("_build_kit_rows").to::<Callable>();
        let rows = if build.method_name() == Some(StringName::from("_kit_rows_for_player")) {
            kit_rows(hud).to_variant()
        } else {
            build.call(&[])
        };
        hud.set("_kit_rows", &rows);
        if let Some(mut kits) = obj(hud, "kits") {
            static HINTS: crate::stock::Stock =
                crate::stock::Stock::new("gs_key_hints.gd", &["show_hints"]);
            if HINTS.extends(&kits) && HINTS.own(&kits) == 0 {
                if kits.get("rows") != rows {
                    kits.set(
                        "rows",
                        &rows.to::<VarArray>().duplicate_shallow().to_variant(),
                    );
                    if let Ok(mut control) = kits.try_cast::<Control>() {
                        control.queue_redraw();
                    }
                }
            } else {
                kits.call("show_hints", &[rows]);
            }
        }
    }
    let (Ok(mut downs), Ok(mut kits), Ok(mut status)) = (
        hud.get("downs").try_to::<Gd<Control>>(),
        hud.get("kits").try_to::<Gd<Control>>(),
        hud.get("_status").try_to::<Gd<Control>>(),
    ) else {
        return;
    };
    let plate = -262.0 - num(hud, "_plate_lift") as f32;
    downs.set_offset(Side::BOTTOM, plate - 6.0);
    downs.set_offset(Side::TOP, plate - 30.0);
    let floor = if downs.is_visible() {
        plate - 30.0
    } else {
        plate
    };
    let rows = zz_asks::list(hud, "_kit_rows").len();
    let top = floor - 4.0 - kits.get("row_height").to::<f64>() as f32 * rows as f32;
    kits.set_offset(Side::BOTTOM, floor - 4.0);
    kits.set_offset(Side::TOP, top);
    let height = status.get("row_height").to::<f64>() as f32;
    status.set_offset(Side::BOTTOM, top - 2.0);
    status.set_offset(Side::TOP, top - 2.0 - height);
}

pub(super) fn health(hud: &mut Obj, game: &Obj, me: &Obj) {
    let (Some(health), Some(config), Some(mut vitals)) =
        (obj(me, "health"), obj(game, "config"), obj(hud, "vitals"))
    else {
        return;
    };
    let maximum = num(&health, "max_health").max(1.0);
    let total = int(&config, "max_incaps");
    let remaining = total - int(me, "incaps");
    let (value, bonus, words, status) = if player::is_down(me) {
        vitals.set(
            "fill_colour",
            &Color::from_rgb(0.85, 0.12, 0.1).to_variant(),
        );
        vitals.set("low_fraction", &1.0f64.to_variant());
        let kind = if num(me, "helped_fraction") > 0.0 {
            1
        } else if obj(game, "crawl_rules").is_some_and(|r| num(&r, "speed") > 0.0) {
            2
        } else {
            3
        };
        (num(&health, "health"), 0.0, "DOWN", kind)
    } else if !player::is_alive(me) {
        vitals.set("low_fraction", &1.0f64.to_variant());
        (
            0.0,
            0.0,
            "DEAD",
            if num(&config, "rescue_seconds") > 0.0 {
                4
            } else {
                5
            },
        )
    } else {
        vitals.set(
            "fill_colour",
            &Color::from_rgb(0.35, 0.85, 0.35).to_variant(),
        );
        vitals.set(
            "low_fraction",
            &(num(&config, "limp_health") / maximum)
                .clamp(0.0, 1.0)
                .to_variant(),
        );
        (
            player::real_health(me),
            num(me, "temp_health"),
            "",
            if remaining <= 0 { 6 } else { 0 },
        )
    };
    if !flag(&vitals, "_primed")
        || num(&vitals, "health") != value
        || num(&vitals, "max_health") != maximum
        || num(&vitals, "bonus") != bonus
    {
        if super::VITALS.extends(&vitals) && super::VITALS.own(&vitals) & 2 == 0 {
            let max = maximum.max(0.001);
            vitals.set("health", &value.to_variant());
            vitals.set("max_health", &max.to_variant());
            vitals.set("armour", &0f64.to_variant());
            vitals.set("max_armour", &100f64.to_variant());
            vitals.set("bonus", &bonus.max(0.).to_variant());
            if !flag(&vitals, "_primed") {
                vitals.set("_shown", &(value / max).clamp(0., 1.).to_variant());
                vitals.set("_shown_armour", &0f64.to_variant());
                vitals.set("_primed", &true.to_variant());
            }
            if let Ok(mut widget) = vitals.clone().try_cast::<Control>() {
                widget.queue_redraw();
            }
        } else {
            vitals.call("show_vitals", vslice![value, maximum, 0.0, 100.0, bonus]);
        }
    }
    if vitals.get("status").stringify() != words {
        if super::VITALS.extends(&vitals) && super::VITALS.own(&vitals) & 4 == 0 {
            vitals.set("status", &words.to_variant());
            if let Ok(mut widget) = vitals.try_cast::<Control>() {
                widget.queue_redraw();
            }
        } else {
            vitals.call("show_status", vslice![words]);
        }
    }
    if status != int(hud, "_status_sig") {
        hud.set("_status_sig", &status.to_variant());
        let build = hud.get("_build_status_lines").to::<Callable>();
        let lines = if build.method_name() == Some(StringName::from("_words_for_status")) {
            status_words(status).to_variant()
        } else {
            build.call(vslice![status])
        };
        hud.set("_status_lines", &lines);
        if let Some(mut widget) = obj(hud, "_status") {
            super::lines(&mut widget, lines.to());
        }
    }
    if let Some(mut downs) = obj(hud, "downs") {
        if int(&downs, "_left") != remaining.max(0) || int(&downs, "_total") != total {
            crate::hud_piece::pips::set(&mut downs, remaining, total);
        }
    }
    hints(hud, me);
}

pub(super) fn stamina(hud: &mut Obj, me: &Obj) {
    let Some(mut bar) = obj(hud, "stamina_bar") else {
        return;
    };
    let controller = obj(me, "controller");
    let state = controller.as_ref().and_then(|c| obj(c, "state"));
    let tunables = controller.and_then(|c| obj(&c, "tunables"));
    let shown = tunables.is_some_and(|t| flag(&t, "stamina_enabled") && flag(&t, "can_sprint"))
        && player::is_alive(me)
        && state
            .as_ref()
            .is_some_and(|s| num(s, "stamina") < 0.999 || flag(s, "sprinting"));
    bar.set("visible", &shown.to_variant());
    let Some(state) = state.filter(|_| shown) else {
        return;
    };
    let colour = if flag(&state, "stamina_exhausted") {
        Color::from_rgb(0.9, 0.35, 0.25)
    } else {
        Color::from_rgb(0.95, 0.8, 0.3)
    };
    let pct = num(&state, "stamina") * 100.0;
    if pct != num(hud, "_stamina_pct") || bar.get("fill_colour") != colour.to_variant() {
        bar.set("fill_colour", &colour.to_variant());
        hud.set("_stamina_pct", &pct.to_variant());
        if !crate::zz_own::says_again(&bar, &["refresh"])
            && let Ok(mut control) = bar.clone().try_cast::<Control>()
        {
            crate::hud_widgets::commit(&mut control, pct.to_variant());
        } else {
            bar.call("refresh", &[]);
        }
    }
}

pub(super) fn hands(hud: &Obj, me: &Obj) {
    let using = me.get("using").stringify();
    let fraction = if using.is_empty() {
        num(me, "helped_fraction").max(0.0)
    } else {
        num(me, "use_fraction")
    };
    if let Some(mut back) = rect(hud, "_use_back") {
        back.set_visible(fraction > 0.0)
    }
    if let Some(mut fill) = rect(hud, "_use_fill") {
        let left = fill.get_offset(Side::LEFT);
        fill.set_offset(Side::RIGHT, left + 320.0 * fraction.max(0.0) as f32);
        fill.set_visible(fraction > 0.0);
        let colour = Color::from_rgb(0.95, 0.85, 0.35);
        let pulse = 0.5 + 0.5 * (Time::singleton().get_ticks_msec() as f32 / 90.0).sin();
        fill.set_color(if using == "deploy" {
            colour.lerp(Color::from_rgb(1.0, 0.45, 0.2), f64::from(pulse))
        } else {
            colour
        });
    }
    if let Ok(mut held) = hud.get("_held").try_to::<Gd<Label>>() {
        let pinned = player::is_pinned(me);
        held.set_visible(pinned);
        if pinned {
            let text = zz_asks::dict(hud, "_held_words")
                .get(&me.get("pin_kind"))
                .map_or_else(
                    || GString::from("HELD — your team has to free you"),
                    |v| v.stringify(),
                );
            if held.get_text() != text {
                held.set_text(&text)
            }
        }
    }
}

fn theme(hud: &Obj, key: &str, default: Color) -> Color {
    let Ok(root) = hud.get("_root").try_to::<Gd<Control>>() else {
        return default;
    };
    if root.has_theme_color_ex(key).theme_type("GSHudPiece").done() {
        root.get_theme_color_ex(key).theme_type("GSHudPiece").done()
    } else {
        default
    }
}

pub(super) fn team(hud: &mut Obj, game: &Obj, me: &Obj) {
    let Some(mut panel) = obj(hud, "_team") else {
        return;
    };
    let show = obj(game, "config").is_some_and(|cfg| flag(&cfg, "team_roster"));
    panel.set("visible", &show.to_variant());
    if !show {
        return;
    }
    let rows = zz_asks::list(hud, "_team_rows");
    let mut shown = 0;
    for other in zz_asks::survivors(game)
        .into_iter()
        .filter(|p| p != me)
        .take(16)
    {
        let (kind, value, fraction): (i64, i64, f64) =
            if flag(&other, "watching") || !player::is_alive(&other) {
                (1, 0, -1.0)
            } else if player::is_pinned(&other) {
                (2, other.get("pin_kind").hash_u32() as i64, -1.0)
            } else if player::is_down(&other) {
                (3, 0, -1.0)
            } else if let Some(health) = obj(&other, "health") {
                (
                    4,
                    num(&health, "health").ceil() as i64,
                    player::health_fraction(&other),
                )
            } else {
                (0, 0, -1.0)
            };
        let row = rows
            .get(shown)
            .unwrap_or_else(|| hud.call("_team_row", vslice![shown as i64]));
        let Ok(mut row) = row.try_to::<VarDictionary>() else {
            continue;
        };
        shown += 1;
        let Some(mut name) = row.get("name").and_then(|v| v.try_to::<Gd<Label>>().ok()) else {
            continue;
        };
        let Some(mut state) = row.get("state").and_then(|v| v.try_to::<Gd<Label>>().ok()) else {
            continue;
        };
        let display = GString::from(
            &other
                .get("display_name")
                .stringify()
                .to_string()
                .chars()
                .take(16)
                .collect::<String>(),
        );
        if name.get_text() != display {
            name.set_text(&display)
        }
        name.set_visible(true);
        state.set_visible(true);
        let sig = kind + (value << 3);
        if row.get("sig").map_or(-1, |v| v.to::<i64>()) != sig {
            row.set("sig", sig);
            let build = hud.get("_team_state_fn").to::<Callable>();
            let words = if build.method_name() == Some(StringName::from("_words_for_team")) {
                team_words(kind, value, &other)
            } else {
                build.call(vslice![kind, value, other]).stringify()
            };
            state.set_text(&words);
        }
        if let Some(mut back) = row
            .get("back")
            .and_then(|v| v.try_to::<Gd<ColorRect>>().ok())
        {
            back.set_visible(fraction >= 0.0)
        }
        if let Some(mut fill) = row
            .get("fill")
            .and_then(|v| v.try_to::<Gd<ColorRect>>().ok())
        {
            let width = 110.0 * fraction.max(0.0) as f32;
            let left = fill.get_offset(Side::LEFT);
            fill.set_offset(Side::RIGHT, left + width);
            fill.set_visible(width > 0.5);
            fill.set_color(theme(
                hud,
                if fraction > 0.4 { "good" } else { "low" },
                Color::from_rgb(0.35, 0.85, 0.35),
            ));
        }
        let ink = if fraction < 0.0 {
            theme(hud, "low", Color::from_rgb(0.95, 0.3, 0.22))
        } else {
            theme(hud, "text", Color::WHITE)
        };
        state.add_theme_color_override("font_color", ink);
    }
    for row in rows.iter_shared().skip(shown) {
        let Ok(row) = row.try_to::<VarDictionary>() else {
            continue;
        };
        for key in ["name", "state", "back", "fill"] {
            if let Some(mut item) = row.get(key).and_then(|v| v.try_to::<Gd<CanvasItem>>().ok()) {
                item.set_visible(false)
            }
        }
    }
}
