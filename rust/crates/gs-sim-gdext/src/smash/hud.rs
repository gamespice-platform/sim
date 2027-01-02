//! The HUD samples the drawn rig and the platform under the player. Localized
//! text and icons are requested only on changes to their source values.
use super::game::{Obj, flag, int, players};
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::gs_weapon::{carry, zee::aim};
use crate::held_slot;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{ColorRect, Control, Label};
use godot::prelude::*;

static HUD: Stock = Stock::new(
    "sc_hud.gd",
    &[
        "follow_hands",
        "is_blind",
        "_draw_ammo",
        "_draw_tilt",
        "_phase_line",
        "present_blind",
        "tick_shout",
    ],
);
static GAME: Stock = Stock::new(
    "sc_game.gd",
    &[
        "seconds_left",
        "standing_platforms",
        "alive_count",
        "teams_alive",
        "special_line",
    ],
);

pub(super) fn hands(hud: &mut Obj, hands: Option<Obj>) {
    if HUD.own(hud) & 1 != 0 || !HUD.extends(hud) {
        hud.call("follow_hands", vslice![hands]);
        return;
    }
    let scoped = hands.as_ref().is_some_and(|view| aim::fraction(view) > 0.);
    if let Some(mut scope) = obj(hud, "scope") {
        if let Some(view) = hands {
            crate::gs_weapon::scope_lens::follow(scope, view);
        } else if num(&scope, "fraction") != 0.0 {
            scope.set("fraction", &0.0f64.to_variant());
        }
    }
    if let Ok(mut dot) = hud.get("_aim_dot").try_to::<Gd<Control>>() {
        let mut tint = dot.get_modulate();
        let alpha = if scoped { 0.0 } else { 1.0 };
        if tint.a != alpha {
            tint.a = alpha;
            dot.set_modulate(tint);
        }
    }
}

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
}

fn tilt(hud: &Obj, blind: bool) {
    let (Ok(mut fill), Ok(mut back)) = (
        hud.get("_tilt_fill").try_to::<Gd<ColorRect>>(),
        hud.get("_tilt_back").try_to::<Gd<ColorRect>>(),
    ) else {
        return;
    };
    let deck = if blind {
        None
    } else {
        obj(hud, "player").and_then(|player| {
            let index = int(&player, "standing_on");
            let field = obj(&obj(hud, "game")?, "platforms")?;
            field
                .get("decks")
                .to::<AnyArray>()
                .get(usize::try_from(index).ok()?)?
                .try_to::<Obj>()
                .ok()
        })
    };
    let shown = deck.is_some();
    if fill.is_visible() != shown {
        fill.set_visible(shown);
        back.set_visible(shown);
    }
    let Some(deck) = deck else { return };
    let Some(config) = obj(hud, "game").and_then(|g| obj(&g, "config")) else {
        return;
    };
    let tilt = deck.get("lean").to::<Vector2>().length();
    let fraction =
        (tilt / (num(&config, "platform_collapse_lean").max(0.001) as f32)).clamp(0., 1.);
    fill.set_offset(godot::builtin::Side::RIGHT, -150.0 + 300.0 * fraction);
    let color = if tilt >= 0.244 {
        Color::from_rgba(0.92, 0.28, 0.26, 0.95)
    } else {
        Color::from_rgba(0.45, 0.82, 0.48, 0.9).lerp(
            Color::from_rgba(0.95, 0.76, 0.28, 0.92),
            f64::from(fraction),
        )
    };
    fill.set_color(color);
}

fn clock(seconds: f64) -> GString {
    let whole = seconds.ceil().max(0.) as i64;
    if whole >= 3600 {
        GString::from(&format!(
            "{}:{:02}:{:02}",
            whole / 3600,
            whole / 60 % 60,
            whole % 60
        ))
    } else {
        GString::from(&format!("{}:{:02}", whole / 60, whole % 60))
    }
}

fn time_left(game: &mut Obj, config: &Obj, phase: i64) -> f64 {
    if GAME.own(game) & 1 != 0 {
        return game.call("seconds_left", &[]).to();
    }
    let mut limit = 0.;
    if phase >= 1 {
        limit += num(config, "survival_seconds");
    }
    if phase >= 2 {
        limit += num(config, "showdown_warmup_seconds");
    }
    if phase >= 3 {
        limit += num(config, "showdown_seconds");
    }
    (limit - num(game, "round_elapsed")).max(0.)
}

fn label(hud: &mut Obj, phase: i64) -> GString {
    if HUD.own(hud) & 16 != 0 {
        return hud.call("_phase_line", &[]).stringify();
    }
    if int(hud, "_last_phase") == phase {
        return obj(hud, "strip")
            .map(|s| s.get("target").stringify())
            .unwrap_or_default();
    }
    hud.set("_last_phase", &phase.to_variant());
    let (key, text) = match phase {
        -1 => ("hud.phase.waiting", "waiting for players"),
        1 => ("hud.phase.survival", "stay on something"),
        2 => ("hud.phase.handover", "hold — weapons hot shortly"),
        3 => ("hud.phase.showdown", "last team standing"),
        4 => ("hud.phase.flying", "flying"),
        _ => ("hud.phase.between", "between rounds"),
    };
    obj(hud, "_texts").map_or_else(
        || GString::from(text),
        |mut texts| texts.call("t", vslice![key, text]).stringify(),
    )
}

fn specials(hud: &mut Obj, game: &mut Obj) {
    let Ok(mut line) = hud.get("_special").try_to::<Gd<Label>>() else {
        return;
    };
    if GAME.own(game) & 16 != 0 {
        let text = game.call("special_line", &[]).stringify();
        line.set_text(&text);
        return;
    }
    let Some(active) = obj(game, "active") else {
        return;
    };
    let ids = active.get("ids").to::<AnyArray>();
    let key = ids.to_variant().stringify();
    if hud.get("_last_specials") == key.to_variant() {
        return;
    }
    hud.set("_last_specials", &key.to_variant());
    let all = game.get("_specials").to::<AnyArray>();
    let names = ids
        .iter_shared()
        .map(|id| {
            all.iter_shared()
                .filter_map(|s| s.try_to::<Obj>().ok())
                .find(|s| s.get("id") == id)
                .map_or_else(|| id.to_string(), |s| s.get("display_name").to_string())
        })
        .collect::<Vec<_>>();
    line.set_text(&names.join(" + "));
}

fn score(hud: &mut Obj, game: &mut Obj) {
    let remote = !flag(game, "authoritative");
    let own = GAME.own(game);
    let up = if own & 2 != 0 {
        game.call("standing_platforms", &[]).to()
    } else if remote && int(game, "remote_standing") >= 0 {
        int(game, "remote_standing")
    } else {
        obj(game, "platforms").map_or(0, |field| {
            field
                .get("decks")
                .to::<AnyArray>()
                .iter_shared()
                .filter(|v| v.try_to::<Obj>().is_ok_and(|d| int(&d, "state") == 0))
                .count() as i64
        })
    };
    let rules = super::world::side_rules(game);
    let alive = if own & 4 != 0 {
        game.call("alive_count", &[]).to()
    } else if remote && int(game, "remote_alive") >= 0 {
        int(game, "remote_alive")
    } else {
        rules
            .as_ref()
            .map_or(0, |r| r.bind().standing(players(game)))
    };
    let sides = if own & 8 != 0 {
        game.call("teams_alive", &[]).to()
    } else {
        rules.as_ref().map_or(0, |r| {
            r.bind()
                .teams_standing(players(game), game.get("sides").to())
        })
    };
    let key = (up * 1000 + alive) * 1000 + sides;
    if int(hud, "_last_field") == key {
        return;
    }
    hud.set("_last_field", &key.to_variant());
    let (Some(mut texts), Ok(mut label)) =
        (obj(hud, "_texts"), hud.get("_field").try_to::<Gd<Label>>())
    else {
        return;
    };
    let args = vdict! {"up" => up,"left" => alive,"sides" => sides};
    let line = texts
        .call(
            "t",
            vslice!["hud.field", "{up} up   {left} left   {sides} sides", args],
        )
        .stringify();
    label.set_text(&line);
}

fn ammo(hud: &mut Obj, blind: bool) {
    let Some(mut counter) = obj(hud, "ammo") else {
        return;
    };
    let Some(mut icon) = obj(hud, "weapon_icon") else {
        return;
    };
    let rig = hud
        .get("weapons_fn")
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
        .and_then(|read| read.call(&[]).try_to::<Obj>().ok());
    let source = rig
        .and_then(|r| obj(&r, "arsenal"))
        .and_then(|arsenal| {
            let def = held_slot::current_def(&arsenal).try_to::<Obj>().ok()?;
            Some((arsenal, def))
        })
        .filter(|_| !blind && obj(hud, "player").is_some_and(|p| super::world::alive(&p)));
    let shown = source.is_some();
    if flag(&counter, "visible") != shown {
        counter.set("visible", &shown.to_variant());
    }
    let Some((arsenal, def)) = source else {
        if !hud.get("_last_weapon").to::<StringName>().is_empty() {
            counter.call("clear", &[]);
            icon.call("clear", &[]);
            hud.set("_last_weapon", &StringName::default().to_variant());
        }
        return;
    };
    let id = def.get("id");
    if hud.get("_last_weapon") != id
        && let Some(mut icons) = obj(hud, "_icons")
    {
        let sprite = icons.call("texture", std::slice::from_ref(&id));
        icon.call("show_icon", &[sprite, id.clone()]);
        hud.set("_last_weapon", &id);
    }
    let mut title = def.get("display_name").stringify();
    if title.is_empty() {
        title = id.stringify();
    }
    let held = held_slot::current(&arsenal).try_to::<Obj>().ok();
    let pool = def.get("ammo_type").to::<StringName>();
    let cap = int(&def, "magazine");
    let (mag, reserve, low, infinite) = if pool.is_empty() || held.is_none() {
        (-1, -1, false, false)
    } else {
        let spare = carry::counts(&arsenal, &pool).0;
        if cap > 0 {
            let mag = held.as_ref().map_or(0, |h| int(h, "magazine"));
            (mag, spare, mag * 4 <= cap, flag(&def, "infinite_reserve"))
        } else {
            (spare, -1, spare <= 0, false)
        }
    };
    if counter.get("weapon_name") != title.to_variant()
        || int(&counter, "magazine") != mag
        || int(&counter, "reserve") != reserve
        || flag(&counter, "low") != low
        || flag(&counter, "infinite") != infinite
    {
        counter.call("show_ammo", vslice![title, mag, reserve, low, infinite]);
    }
}

pub(super) fn frame(hud: &mut Obj, delta: f64) {
    let own = HUD.own(hud);
    let player = obj(hud, "player");
    let blind = if own & 2 != 0 {
        hud.call("is_blind", &[]).booleanize()
    } else {
        player.as_ref().is_some_and(|p| flag(p, "blinded"))
    };
    if own & 32 != 0 {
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
    if hud.get("_root").is_nil() {
        return;
    }
    let phase = int(&game, "phase");
    let left = time_left(&mut game, &config, phase);
    let playable = super::game::playable(&mut game);
    let flying = phase == 1 && player.as_ref().is_some_and(|p| flag(p, "riding"));
    let code = if !playable {
        -1
    } else if flying {
        4
    } else {
        phase
    };
    let target = label(hud, code);
    if let Some(mut strip) = obj(hud, "strip") {
        let text = if phase != 0 && playable {
            clock(left)
        } else {
            GString::new()
        };
        if strip.get("clock") != text.to_variant()
            || flag(&strip, "clock_low") != (left <= 10.0)
            || strip.get("target") != target.to_variant()
        {
            strip.call("show_clock", vslice![text, left <= 10.0, target]);
        }
    }
    specials(hud, &mut game);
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
    if own & 4 != 0 {
        hud.call("_draw_ammo", &[]);
    } else {
        ammo(hud, blind)
    }
    score(hud, &mut game);
    if own & 8 != 0 {
        hud.call("_draw_tilt", &[]);
    } else {
        tilt(hud, blind)
    }
    if own & 64 != 0 {
        hud.call("tick_shout", vslice![delta]);
    } else if num(hud, "_shout_for") > 0.0 {
        let remaining = num(hud, "_shout_for") - delta;
        hud.set("_shout_for", &remaining.to_variant());
        if remaining <= 0.0
            && let Ok(mut shout) = hud.get("_shout").try_to::<Gd<Label>>()
        {
            shout.set_text("");
        }
    }
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn draw_tilt(hud: Obj) {
        tilt(
            &hud,
            obj(&hud, "player").is_some_and(|p| flag(&p, "blinded")),
        )
    }
}
