//! Weapon labels and the two dirty signatures change only on a new fit, key
//! binding or mode. Ability rows are reused between alternating buffers.
use super::*;
use crate::held_slot as held;
use godot::classes::Time;
static VITALS: Stock = Stock::new("gs_vitals.gd", &["show_vitals", "show_streak"]);
static AMMO: Stock = Stock::new("gs_ammo_counter.gd", &["show_ammo"]);
static PROMPT: Stock = Stock::new("gs_key_prompt.gd", &["show_prompt"]);
static METER: Stock = Stock::new("fc_throw_meter.gd", &["advance"]);
static MODE: Stock = Stock::new("fc_mode.gd", &["arms_players"]);
static STATE: Stock = Stock::new("gs_fps_state.gd", &["is_sliding", "is_wall_running"]);
pub(super) static LABEL: Stock = Stock::new(
    "fc_hud.gd",
    &[
        "_present_slots",
        "_present_hints",
        "_hints_wanted",
        "_carried_sig",
        "_needs_reload",
    ],
);
fn mix(sig: i64, value: i64) -> i64 {
    (sig ^ value)
        .wrapping_mul(1099511628211)
        .wrapping_add(0x9e3779b9)
}
fn id(node: &Obj) -> i64 {
    node.instance_id().to_i64()
}
fn current(frame: &Frame) -> Option<Obj> {
    frame
        .arsenal
        .as_ref()
        .filter(|_| frame.alive)
        .and_then(|a| held::current(a).try_to().ok())
}
fn health(frame: &Frame) {
    let Some(mut vitals) = child(&frame.hud, "vitals") else {
        return;
    };
    vitals.set_visible(frame.alive);
    let Some(health) = frame
        .player
        .as_ref()
        .and_then(|player| obj(player, "health"))
        .filter(|_| frame.alive)
    else {
        return;
    };
    let hp = num(&health, "health");
    let max = num(&health, "max_health");
    let armour = num(&health, "armour");
    let full = num(&health, "max_armour");
    if VITALS.own(&vitals) & 1 != 0 {
        vitals.call("show_vitals", vslice![hp, max, armour, full]);
        return;
    }
    let values = [
        ("health", hp),
        ("max_health", max.max(0.001)),
        ("armour", armour),
        ("max_armour", full.max(0.001)),
        ("bonus", 0.),
    ];
    let primed = flag(&vitals.clone().upcast(), "_primed");
    if primed
        && values.iter().all(|(key, value)| {
            godot::global::is_equal_approx(num(&vitals.clone().upcast(), key), *value)
        })
    {
        return;
    }
    for (key, value) in values {
        vitals.set(key, &value.to_variant());
    }
    if !primed {
        vitals.set("_shown", &(hp / max.max(0.001)).clamp(0., 1.).to_variant());
        vitals.set(
            "_shown_armour",
            &(armour / full.max(0.001)).clamp(0., 1.).to_variant(),
        );
        vitals.set("_primed", &true.to_variant());
    }
    vitals.queue_redraw();
}
fn mode_label(arsenal: &Obj, def: &Obj, key: &GString) -> Variant {
    let name = def.get("display_name");
    let modes = crate::gs_weapon::turn::fire_modes_available(arsenal);
    if modes.len() < 2 {
        return name;
    }
    let index = crate::gs_weapon::turn::fire_mode(arsenal);
    let mode = match index {
        0 => "SEMI",
        1 => "AUTO",
        2 => "BURST",
        3 => "CHARGE",
        4 => "HOLD",
        _ => return name,
    };
    let suffix = if key.is_empty() {
        String::new()
    } else {
        format!(" [{key}]")
    };
    GString::from(&format!("{}  {mode}{suffix}", name.stringify())).to_variant()
}
fn ammo(frame: &mut Frame) {
    let Some(mut display) = child(&frame.hud, "ammo") else {
        return;
    };
    let mut name = GString::new();
    let mut mag = -1;
    let mut reserve = -1;
    let mut low = false;
    if let Some(slot) = current(frame)
        && let Some(def) = obj(&slot, "def")
        && let Some(arsenal) = &frame.arsenal
    {
        let key = frame.key("fire_mode");
        let mode = whole(&slot, "fire_mode_index");
        if frame.hud.get("_label_slot") != slot.to_variant()
            || frame.hud.get("_label_def") != def.to_variant()
            || whole(&frame.hud, "_label_mode") != mode
            || frame.hud.get("_label_key").stringify() != key
        {
            frame.hud.set("_label_slot", &slot.to_variant());
            frame.hud.set("_label_def", &def.to_variant());
            frame.hud.set("_label_mode", &mode.to_variant());
            frame.hud.set("_label_key", &key.to_variant());
            let label = mode_label(arsenal, &def, &key);
            frame.hud.set("_weapon_label", &label);
        }
        name = frame.hud.get("_weapon_label").stringify();
        let kind = def.get("ammo_type");
        let capacity = whole(&def, "magazine");
        if !kind.stringify().is_empty() {
            reserve = held::reserve(arsenal, &kind).unwrap_or(0);
        }
        if capacity > 0 {
            mag = whole(&slot, "magazine");
            low = mag as f64 <= capacity as f64 * 0.25;
        } else if !kind.stringify().is_empty() {
            mag = reserve;
            reserve = -1;
            low = mag <= 0;
        }
    }
    if AMMO.own(&display) != 0 {
        display.call("show_ammo", vslice![name, mag, reserve, low]);
        return;
    }
    if display.get("weapon_name").stringify() == name
        && whole(&display.clone().upcast(), "magazine") == mag
        && whole(&display.clone().upcast(), "reserve") == reserve
        && flag(&display.clone().upcast(), "low") == low
        && !flag(&display.clone().upcast(), "infinite")
    {
        return;
    }
    display.set("weapon_name", &name.to_variant());
    display.set("magazine", &mag.to_variant());
    display.set("reserve", &reserve.to_variant());
    display.set("low", &low.to_variant());
    display.set("infinite", &false.to_variant());
    display.queue_redraw();
}
fn carried(frame: &mut Frame, arsenal: &Obj) -> i64 {
    if LABEL.own(&frame.hud) & 8 != 0 {
        return frame.hud.call("_carried_sig", vslice![*arsenal]).to();
    }
    if frame.hud.get("_carried_arsenal") != arsenal.to_variant() {
        frame.hud.set("_carried_arsenal", &arsenal.to_variant());
        frame.hud.set("_carried_rev", &(-1i64).to_variant());
    }
    let revision = crate::net_glue::at(&arsenal.get("_revision_box"), 0).to::<i64>();
    if revision == whole(&frame.hud, "_carried_rev") {
        return whole(&frame.hud, "_carried_value");
    }
    let mut sig = 0;
    for index in held::slots(arsenal) {
        let def = arsenal
            .get("_slots")
            .to::<AnyDictionary>()
            .get(index)
            .and_then(|v| v.try_to::<Obj>().ok())
            .and_then(|slot| obj(&slot, "def"));
        sig = mix(mix(sig, index), def.as_ref().map_or(0, id));
    }
    frame.hud.set("_carried_rev", &revision.to_variant());
    frame.hud.set("_carried_value", &sig.to_variant());
    sig
}
fn wants_hints(frame: &mut Frame) -> bool {
    if LABEL.own(&frame.hud) & 4 != 0 {
        return frame.hud.call("_hints_wanted", &[]).booleanize();
    }
    let mode = frame.hud.get("hint_mode").stringify();
    if mode == "off" {
        return false;
    }
    if mode == "always" {
        return true;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    let mut since = whole(&frame.hud, "_hints_since_msec");
    if since < 0 {
        since = now;
        frame.hud.set("_hints_since_msec", &now.to_variant());
    }
    let seconds = num(&frame.hud, "hint_seconds");
    seconds <= 0. || ((now - since) as f64 / 1000.) < seconds
}
pub(super) fn present(frame: &mut Frame) {
    health(frame);
    ammo(frame);
    let key_sig = frame.hud.get("keys").call("hash", &[]).to::<i64>();
    if let Some(mut slots) = child(&frame.hud, "slots") {
        slots.set_visible(!frame.touch && !flag(&frame.hud, "_scope_full"));
        let arsenal = frame.arsenal.clone().filter(|_| frame.alive);
        let mut sig = mix(
            mix(key_sig, i64::from(frame.alive)),
            arsenal.as_ref().map_or(0, id),
        );
        if let Some(arsenal) = arsenal {
            sig = mix(
                mix(sig, held::current_slot(&arsenal).to()),
                carried(frame, &arsenal),
            );
        }
        if sig != whole(&frame.hud, "_rows_sig") {
            frame.hud.set("_rows_sig", &sig.to_variant());
            super::loadout::slots(frame, &mut slots);
        }
    }
    if let Some(mut hints) = child(&frame.hud, "hints") {
        hints.set_visible(frame.alive && !frame.touch && wants_hints(frame));
        let mode = frame.game.as_ref().and_then(mode);
        let arms = mode.as_ref().is_some_and(|mode| {
            if MODE.own(mode) != 0 {
                return mode.clone().call("arms_players", &[]).booleanize();
            }
            crate::net_glue::len(&mode.get("gun_game")) > 0
                || crate::net_glue::len(&mode.get("weapon_pool")) > 0
        });
        let sig = mix(mix(key_sig, i64::from(mode.is_none())), i64::from(arms));
        if sig != whole(&frame.hud, "_hints_sig") {
            frame.hud.set("_hints_sig", &sig.to_variant());
            super::loadout::hints(frame, &mut hints, !arms);
        }
    }
}
pub(super) fn throw_meter(frame: &mut Frame, delta: f64) -> f64 {
    if frame.own & 64 != 0 {
        let present_throw_meter = frame.live();
        return frame
            .hud
            .call("present_throw_meter", vslice![delta, present_throw_meter])
            .to();
    }
    let Some(mut meter) = obj(&frame.hud, "throw_meter") else {
        return -1.;
    };
    let rules = frame
        .game
        .as_ref()
        .map(|game| game.get("knife_rules").to::<AnyDictionary>())
        .unwrap_or_else(crate::any_dict::no_dict);
    let knives = frame.game.as_ref().and_then(|game| obj(game, "knives"));
    let winding = frame.alive
        && frame.player.as_ref().is_some_and(|p| flag(p, "aim_held"))
        && knives.is_some_and(|knives| {
            frame
                .arsenal
                .as_ref()
                .and_then(|arsenal| held::current_def(arsenal).try_to::<Obj>().ok())
                .is_some_and(|def| def.get("id") == knives.get("weapon_id"))
        });
    let fill = if METER.own(&meter) != 0 {
        meter.call("advance", vslice![delta, winding, rules]).to()
    } else if !winding
        || !rules.get("enabled").is_none_or(|v| v.booleanize())
        || !rules.get("charge").is_some_and(|v| v.booleanize())
    {
        meter.set("held", &0.0f64.to_variant());
        -1.
    } else {
        let held = num(&meter, "held") + delta.max(0.);
        meter.set("held", &held.to_variant());
        let sec = rules
            .get("charge_sec")
            .map_or(1., |value| crate::game_frame::float(&value));
        if sec <= 0. {
            1.
        } else {
            (held / sec).clamp(0., 1.)
        }
    };
    if frame
        .game
        .as_ref()
        .is_some_and(|game| !flag(game, "is_authority"))
        && let Some(player) = &mut frame.player
    {
        player.set("windup", &fill.to_variant());
    }
    if let Some(mut bar) = child(&frame.hud, "throw_bar") {
        bar.set_visible(fill >= 0.);
        let value = fill.max(0.);
        frame.hud.set("_throw_fill", &value.to_variant());
        crate::hud_widgets::commit(&mut bar, value.to_variant());
    }
    fill
}
fn state(frame: &Frame) -> Option<(Obj, Obj)> {
    let controller = obj(frame.player.as_ref().filter(|_| frame.alive)?, "controller")?;
    Some((obj(&controller, "state")?, obj(&controller, "tunables")?))
}
fn active(state: &Obj, wall: bool) -> bool {
    let (bit, name, index) = if wall {
        (2, "is_wall_running", 22)
    } else {
        (1, "is_sliding", 17)
    };
    if STATE.own(state) & bit != 0 {
        return state.clone().call(name, &[]).booleanize();
    }
    state
        .get("_f")
        .to::<PackedFloat64Array>()
        .get(index)
        .is_some_and(|value| value >= 0.)
}
fn reload(frame: &Frame) -> bool {
    if LABEL.own(&frame.hud) & 16 != 0 {
        return frame.hud.clone().call("_needs_reload", &[]).booleanize();
    }
    let Some(arsenal) = &frame.arsenal else {
        return false;
    };
    let Some(slot) = current(frame) else {
        return false;
    };
    let Some(def) = obj(&slot, "def") else {
        return false;
    };
    let kind = def.get("ammo_type");
    whole(&def, "magazine") > 0
        && whole(&slot, "magazine") <= 0
        && !kind.stringify().is_empty()
        && held::reserve(arsenal, &kind).unwrap_or(0) > 0
        && !held::is_reloading(arsenal)
}
pub(super) fn prompt(frame: &mut Frame) {
    let Some(mut prompt) = child(&frame.hud, "slide_label") else {
        return;
    };
    let state = state(frame).map(|(state, _)| state);
    if frame.own & 128 != 0 {
        let present_prompt = frame.live();
        frame
            .hud
            .call("_present_prompt", vslice![state, present_prompt]);
        return;
    }
    let (words, key) = if state.as_ref().is_some_and(|s| active(s, false)) {
        (GString::from("Cancel slide"), "slide")
    } else if frame.alive && reload(frame) {
        (GString::from("Reload"), "reload")
    } else if frame.alive && !frame.hud.get("use_hint").stringify().is_empty() {
        (frame.hud.get("use_hint").stringify(), "use")
    } else if frame.live() && !frame.alive {
        (frame.hud.get("roam_hint").stringify(), "roam")
    } else {
        (GString::new(), "")
    };
    let key = if frame.touch || words.is_empty() {
        GString::new()
    } else {
        frame.key(key)
    };
    if PROMPT.own(&prompt) != 0 {
        prompt.call("show_prompt", vslice![words, key]);
        return;
    }
    if prompt.get("words").stringify() != words || prompt.get("key").stringify() != key {
        prompt.set("words", &words.to_variant());
        prompt.set("key", &key.to_variant());
        prompt.queue_redraw();
    }
    prompt.set_visible(!words.is_empty());
}
pub(super) fn abilities(frame: &mut Frame) {
    let Some(mut bar) = child(&frame.hud, "abilities") else {
        return;
    };
    let pair = state(frame);
    buttons(frame, &mut bar, pair);
}
pub(super) fn buttons(frame: &mut Frame, bar: &mut Gd<Control>, pair: Option<(Obj, Obj)>) {
    if frame.own & 32 != 0 {
        let (state, tuning) = pair.unzip();
        frame.hud.call("present_abilities", vslice![state, tuning]);
        return;
    }
    let a = frame.hud.get("_ability_rows_a");
    let buffer = if godot::global::is_same(&bar.get("buttons"), &a) {
        frame.hud.get("_ability_rows_b")
    } else {
        a
    };
    let mut n = 0i64;
    if let Some((state, tuning)) = pair {
        for (id, title, enabled, left, total) in [
            (
                "slide",
                "Slide",
                "slide_enabled",
                "slide_cooldown_left",
                "slide_cooldown",
            ),
            (
                "launch",
                "Launch",
                "launch_enabled",
                "launch_cooldown_left",
                "launch_cooldown",
            ),
            (
                "dash",
                "Dash",
                "dash_enabled",
                "dash_cooldown_left",
                "dash_cooldown",
            ),
            ("wall_jump", "Wall jump", "wall_jump_enabled", "", ""),
        ] {
            if !flag(&tuning, enabled) {
                continue;
            }
            if n >= crate::net_glue::len(&buffer) {
                buffer.call("append", vslice![VarDictionary::new()]);
            }
            let mut row = buffer.call("get", vslice![n]).to::<VarDictionary>();
            let wall = id == "wall_jump";
            let key = frame.key(if wall { "jump" } else { id });
            let name = StringName::from(id);
            let icons = frame.hud.get("_ability_icons").to::<AnyDictionary>();
            let icon = icons
                .get(&name)
                .unwrap_or_else(|| frame.hud.call("_ability_icon", vslice![name]));
            row.set("id", &name);
            row.set("label", title);
            row.set("key", &key);
            row.set("left", if wall { 0. } else { num(&state, left).max(0.) });
            row.set("total", if wall { 0. } else { num(&tuning, total) });
            row.set("active", (id == "slide" || wall) && active(&state, wall));
            row.set("icon", &icon);
            if wall {
                let max = whole(&tuning, "wall_jump_max_per_air");
                row.set("pips_max", max);
                row.set("pips", (max - whole(&state, "wall_jumps_in_air")).max(0));
            } else {
                row.remove("pips");
                row.remove("pips_max");
            }
            n += 1;
        }
    }
    buffer.call("resize", vslice![n]);
    bar.set_visible(n > 0 && !flag(&frame.hud, "_scope_full"));
    if bar.get("buttons") != buffer {
        super::loadout::buttons(bar, buffer);
    }
}
