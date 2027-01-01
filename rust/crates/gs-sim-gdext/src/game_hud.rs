//! Shared HUD timing and movement state for the sandbox and surf games.
pub(crate) mod keys;
pub(crate) mod round;
use crate::game_frame::obj as child;
use godot::classes::{ColorRect, Control, Label};
use godot::prelude::*;
type Obj = Gd<Object>;

pub(crate) fn cover(hud: &Gd<Control>, overlay: &mut Gd<ColorRect>) {
    if !hud.is_inside_tree() {
        return;
    }
    let inverse = hud.get_global_transform().affine_inverse();
    overlay.set_position(inverse * Vector2::ZERO);
    overlay.set(
        "size",
        &inverse
            .basis_xform(hud.get_viewport_rect().size)
            .to_variant(),
    );
}

pub(crate) fn blind(hud: &Gd<Control>, player: Option<&Obj>, delta: f64) {
    let Ok(mut overlay) = hud.get("blind_overlay").try_to::<Gd<ColorRect>>() else {
        return;
    };
    let target = if player.is_some_and(|p| p.get("blinded").booleanize()) {
        1.0
    } else {
        0.0
    };
    let mut tint = overlay.get_modulate();
    let step = delta.max(0.0) as f32 * 4.0;
    tint.a += (target - tint.a).clamp(-step, step);
    overlay.set_modulate(tint);
    overlay.set_visible(tint.a > 0.0);
    if tint.a > 0.0 {
        cover(hud, &mut overlay);
    }
}

pub(crate) fn label(hud: &Obj, key: &str, text: &str) {
    if let Ok(mut label) = hud.get(key).try_to::<Gd<Label>>()
        && label.get_text().to_string() != text
    {
        label.set_text(text);
    }
}

pub(crate) fn clock(hud: &Obj, maps: Option<&Obj>, now: f64) -> Option<String> {
    let seconds =
        if let Some(view) = child(hud, "clock_view").filter(|v| v.get("known").booleanize()) {
            if !view.get("has_clock").booleanize() {
                return None;
            }
            let elapsed = if view.get("running").booleanize() {
                (now - view.get("_at").to::<f64>()).max(0.0)
            } else {
                0.0
            };
            (view.get("seconds_left").to::<f64>() - elapsed)
                .max(0.0)
                .ceil() as i64
        } else {
            child(maps?, "time_limit")?
                .get("remaining")
                .to::<f64>()
                .max(0.0) as i64
        };
    Some(format!("{}:{:02}", seconds / 60, seconds % 60))
}

pub(crate) fn draw_timer(mut block: Gd<Control>, player: &Obj) {
    let Some(controller) = child(player, "controller") else {
        return;
    };
    let timer = child(player, "timer");
    let style = child(player, "timer_style")
        .or_else(|| timer.as_ref().and_then(|timer| child(timer, "style")))
        .map(|style| style.get("display_name").stringify())
        .unwrap_or_default();
    let speed = child(&controller, "state")
        .map_or(0.0, |state| crate::script_answers::stance(&state).speed);
    let mut stats = VarDictionary::new();
    if let Some(source) = child(&controller, "stats") {
        for field in [
            "jumps",
            "strafes",
            "perfect_jumps",
            "measured_jumps",
            "max_speed",
            "max_jump_speed",
        ] {
            stats.set(field, &source.get(field));
        }
        let measures = source.get("sync_measures").to::<i64>();
        let sync = if measures > 0 {
            source.get("sync_hits").to::<i64>() as f64 / measures as f64
        } else {
            1.0
        };
        let ticks = source.get("ticks").to::<i64>();
        let average = if ticks > 0 {
            source.get("_speed_sum").to::<f64>() / ticks as f64
        } else {
            0.0
        };
        stats.set("sync", sync);
        stats.set("avg_speed", average);
    }
    block.set("style_name", &style.to_variant());
    block.set(
        "run",
        &timer.map(|timer| timer.get("run")).unwrap_or_default(),
    );
    block.set("speed", &speed.to_variant());
    block.set("stats", &stats.to_variant());
    block.queue_redraw();
}

pub(crate) fn weapon(hud: &Obj, rig: Option<Obj>, capitalize: bool) {
    let Ok(mut ammo) = hud.get("ammo").try_to::<Gd<Control>>() else {
        return;
    };
    let icon = hud.get("weapon_icon").try_to::<Gd<Control>>().ok();
    let arsenal = rig.and_then(|rig| child(&rig, "arsenal"));
    let slot = arsenal
        .as_ref()
        .and_then(|a| crate::held_slot::current(a).try_to::<Obj>().ok());
    let (Some(arsenal), Some(slot), Some(def)) =
        (arsenal, slot.clone(), slot.and_then(|s| child(&s, "def")))
    else {
        if ammo.get("weapon_name").to::<GString>().len() != 0 {
            ammo.set("weapon_name", &GString::new().to_variant());
            ammo.set("magazine", &(-1i64).to_variant());
            ammo.set("reserve", &(-1i64).to_variant());
            ammo.set("low", &false.to_variant());
            ammo.set("infinite", &false.to_variant());
            ammo.queue_redraw();
        }
        if let Some(mut icon) = icon
            && icon.get("weapon_id").to::<StringName>().len() != 0
        {
            icon.set("texture", &Variant::nil());
            icon.set("weapon_id", &StringName::default().to_variant());
            icon.queue_redraw();
        }
        return;
    };
    let id = def.get("id").to::<StringName>();
    if let Some(mut icon) = icon
        && icon.get("weapon_id").to::<StringName>() != id
    {
        let texture = child(hud, "_icons")
            .map(|mut style| style.call("texture", &[id.to_variant()]))
            .unwrap_or_default();
        icon.set("texture", &texture);
        icon.set("weapon_id", &id.to_variant());
        icon.queue_redraw();
    }
    let title = def.get("display_name").to::<GString>();
    let title = if title.len() == 0 && !capitalize {
        id.to_variant().stringify()
    } else if title.len() == 0 {
        id.to_variant()
            .stringify()
            .to_variant()
            .call("capitalize", &[])
            .to()
    } else {
        title
    };
    let kind = def.get("ammo_type");
    let capacity = def.get("magazine").to::<i64>();
    let (magazine, reserve, low, infinite) = if kind.to::<StringName>().len() == 0 {
        (-1, -1, false, false)
    } else {
        let reserve = crate::held_slot::reserve(&arsenal, &kind).unwrap_or(0);
        let rounds = slot.get("magazine").to::<i64>();
        if capacity > 0 {
            (
                rounds,
                reserve,
                rounds * 4 <= capacity,
                def.get("infinite_reserve").booleanize(),
            )
        } else {
            (reserve, -1, reserve <= 0, false)
        }
    };
    let values = [
        ("weapon_name", title.to_variant()),
        ("magazine", magazine.to_variant()),
        ("reserve", reserve.to_variant()),
        ("low", low.to_variant()),
        ("infinite", infinite.to_variant()),
    ];
    if values.iter().any(|(key, v)| ammo.get(*key) != *v) {
        for (key, v) in values {
            ammo.set(key, &v);
        }
        ammo.queue_redraw();
    }
}

pub(crate) fn covered_rect(hud: &Gd<Control>) -> Rect2 {
    let Some(tree) = hud.get_tree_or_null() else {
        return Rect2::default();
    };
    if !tree.has_group("gs_hud_cover") {
        return Rect2::default();
    }
    let inverse = hud.get_global_transform_with_canvas().affine_inverse();
    let mut cover = Rect2::default();
    for item in tree.get_nodes_in_group("gs_hud_cover").iter_shared() {
        let Ok(other) = item.try_cast::<Control>() else {
            continue;
        };
        if &other == hud || !other.is_visible_in_tree() || hud.is_ancestor_of(&other) {
            continue;
        }
        let rect = inverse
            * (other.get_global_transform_with_canvas()
                * Rect2::new(Vector2::ZERO, other.get_size()));
        if rect.has_area() {
            cover = if cover.has_area() {
                cover.merge(rect)
            } else {
                rect
            };
        }
    }
    cover
}
