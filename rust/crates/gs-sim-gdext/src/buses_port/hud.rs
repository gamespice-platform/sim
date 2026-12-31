//! The clock, cover and remaining runners, and the full-viewport blind.
use super::{
    net,
    world::{Obj, flag, int, playable},
};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Control, Label};
use godot::prelude::*;

static HUD: Stock = Stock::new(
    "bfh_hud.gd",
    &[
        "present_blind",
        "is_blind",
        "_status_line",
        "_watching_cached",
    ],
);

fn fade(hud: &Obj, blind: bool, delta: f64) {
    let Ok(mut overlay) = hud.get("blind_overlay").try_to::<Gd<Control>>() else {
        return;
    };
    let target = if blind { 1.0 } else { 0.0 };
    let mut tint = overlay.get_modulate();
    let step = (delta.max(0.) * 4.) as f32;
    let alpha = tint.a + (target - tint.a).clamp(-step, step);
    if tint.a != alpha {
        tint.a = alpha;
        overlay.set_modulate(tint);
    }
    if overlay.is_visible() != (alpha > 0.) {
        overlay.set_visible(alpha > 0.);
    }
    if alpha > 0.0
        && overlay.is_inside_tree()
        && let Some(parent) = overlay.get_parent_control()
    {
        let inverse = parent.get_global_transform().affine_inverse();
        let size = inverse.basis_xform(overlay.get_viewport_rect().size);
        overlay.set_position(inverse * Vector2::ZERO);
        overlay.set_size(size);
    }
}

fn status(hud: &mut Obj, game: &mut Obj, player: Option<&Obj>, blind: bool) -> GString {
    if HUD.own(hud) & 4 != 0 {
        return hud.call("_status_line", &[]).stringify();
    }
    if blind {
        return "blinded by an admin".into();
    }
    if !playable(game) {
        return "waiting for both sides".into();
    }
    let Some(player) = player else {
        return GString::new();
    };
    if flag(player, "riding") {
        return "driving".into();
    }
    if obj(player, "health").is_none_or(|h| flag(&h, "alive")) {
        return GString::new();
    }
    if HUD.own(hud) & 8 != 0 {
        return hud.call("_watching_cached", &[]).stringify();
    }
    let Some(host) = obj(game, "spectate") else {
        return "down — next round".into();
    };
    let (mode, target) =
        crate::spectate_camera::host::watching(&host, &player.get("player_id").stringify());
    if mode == 0 {
        return "down — next round".into();
    }
    let key = StringName::from(&target);
    let who = game
        .get("players")
        .to::<VarDictionary>()
        .get(&key)
        .and_then(|p| p.try_to::<Obj>().ok());
    let name = who
        .as_ref()
        .map(|p| p.get("display_name").stringify())
        .unwrap_or_default();
    if hud.get("_wl_text").stringify().is_empty()
        || hud.get("_wl_target") != key.to_variant()
        || int(hud, "_wl_mode") != mode
        || hud.get("_wl_name") != name.to_variant()
    {
        return hud.call("_watching_cached", &[]).stringify();
    }
    hud.get("_wl_text").stringify()
}

pub(super) fn frame(hud: &mut Obj, delta: f64) {
    let player = obj(hud, "player");
    let blind = if HUD.own(hud) & 2 != 0 {
        hud.call("is_blind", &[]).booleanize()
    } else {
        player.as_ref().is_some_and(|p| flag(p, "blinded"))
    };
    if HUD.own(hud) & 1 != 0 {
        hud.call("present_blind", vslice![delta]);
    } else {
        fade(hud, blind, delta)
    }
    let Some(mut game) = obj(hud, "game") else {
        return;
    };
    let Some(config) = obj(&game, "config") else {
        return;
    };
    let left = (num(&config, "round_seconds") - num(&game, "round_elapsed")).max(0.);
    let seconds = left.ceil() as i64;
    let text = if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    };
    let target = status(hud, &mut game, player.as_ref(), blind);
    if let Some(mut strip) = obj(hud, "strip") {
        if strip.get("clock") != text.to_variant()
            || flag(&strip, "clock_low") != (left <= 10.0)
            || strip.get("target") != target.to_variant()
        {
            strip.call("show_clock", vslice![text, left <= 10.0, target]);
        }
    }
    if let Some(health) = player.as_ref().and_then(|p| obj(p, "health"))
        && let Some(mut vitals) = obj(hud, "vitals")
    {
        let hp = num(&health, "health");
        let max = num(&health, "max_health");
        if !flag(&vitals, "_primed")
            || num(&vitals, "health") != hp
            || num(&vitals, "max_health") != max
        {
            vitals.call("show_vitals", vslice![hp, max]);
        }
    }
    let (cover, alive) = net::counts(&mut game);
    let key = cover * 100000 + alive;
    if int(hud, "_cover_key") != key
        && let Ok(mut label) = hud.get("_cover_line").try_to::<Gd<Label>>()
    {
        hud.set("_cover_key", &key.to_variant());
        label.set_text(&format!("{cover} cover   {alive} alive"));
    }
}
