//! Shared HUD timing and movement state for the sandbox and surf games.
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
            stats.set(field, source.get(field));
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
