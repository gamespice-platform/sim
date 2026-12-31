//! Playlot's HUD reads the drawn player's own inventory, clock and map. The blind fades even
//! when the player has gone. The two overlays cover the viewport in the HUD's local space.
use super::{child, flag, object};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{ColorRect, Control, Label, Time};
use godot::prelude::*;
type Obj = Gd<Object>;

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimPlaylotHudNode {
    base: Base<Control>,
}

#[godot_api]
impl IControl for GSSimPlaylotHudNode {
    fn process(&mut self, delta: f64) {
        let hud = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        frame(hud, delta);
    }
}

#[godot_api]
impl GSSimPlaylotHudNode {
    #[func(gd_self)]
    fn present_blind(this: Gd<Self>, delta: f64) {
        let hud = this.upcast::<Control>();
        let player = bound(&hud.clone().upcast());
        blind(&hud, player.as_ref(), delta);
    }
    #[func(gd_self)]
    fn present_flash(this: Gd<Self>) {
        flash(&this.upcast());
    }
    #[func(gd_self)]
    fn show_weapon(this: Gd<Self>, rig: Option<Obj>) {
        weapon(&this.upcast(), rig);
    }
    #[func(gd_self)]
    fn follow_hands(this: Gd<Self>, hands: Variant) {
        follow(&this.upcast(), object(&hands));
    }
}

fn bound(hud: &Obj) -> Option<Obj> {
    let game = child(hud, "playlot")?;
    let players: AnyDictionary = game.get("players").to();
    players
        .get(&hud.get("player_id"))
        .and_then(|row| object(&row))
}

fn cover(hud: &Gd<Control>, overlay: &mut Gd<ColorRect>) {
    if !hud.is_inside_tree() {
        return;
    }
    let inverse = hud.get_global_transform().affine_inverse();
    overlay.set_position(inverse * Vector2::ZERO);
    overlay.set_size(inverse.basis_xform(hud.get_viewport_rect().size));
}

fn blind(hud: &Gd<Control>, player: Option<&Obj>, delta: f64) {
    let Ok(mut overlay) = hud.get("blind_overlay").try_to::<Gd<ColorRect>>() else {
        return;
    };
    let target = if player.is_some_and(|p| flag(p, "blinded")) {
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

fn flash(hud: &Gd<Control>) {
    let Ok(mut overlay) = hud.get("flash_overlay").try_to::<Gd<ColorRect>>() else {
        return;
    };
    let colour = child(&hud.clone().upcast(), "flash_source")
        .map(|source| source.get("flash_colour").to::<Color>())
        .unwrap_or(Color::from_rgba(0.0, 0.0, 0.0, 0.0));
    overlay.set_visible(colour.a > 0.0);
    if colour.a > 0.0 {
        overlay.set_color(colour);
        cover(hud, &mut overlay);
    }
}

fn label(hud: &Obj, key: &str, text: &str) {
    if let Ok(mut label) = hud.get(key).try_to::<Gd<Label>>()
        && label.get_text().to_string() != text
    {
        label.set_text(text);
    }
}

fn frame(hud: Gd<Control>, delta: f64) {
    let obj = hud.clone().upcast::<Object>();
    let player = bound(&obj);
    blind(&hud, player.as_ref(), delta);
    flash(&hud);
    let Some(game) = child(&obj, "playlot") else {
        return;
    };
    let now = Time::singleton().get_ticks_msec() as f64 / 1000.0;
    if now > obj.get("_notice_until").to::<f64>() {
        label(&obj, "_notice", "");
    }
    let Some(player) = player else {
        if let Some(mut ammo) = child(&obj, "ammo") {
            ammo.call("clear", &[]);
        }
        return;
    };
    weapon(&obj, child(&player, "zee_rig"));
    if let Some(block) = child(&obj, "timer_hud").and_then(|block| block.try_cast::<Control>().ok())
    {
        draw_timer(block, &player);
    }
    let Some(props) = child(&game, "props") else {
        return;
    };
    let id = obj.get("player_id");
    if !obj.get("_status").is_nil() {
        let maps = child(&game, "maps");
        let map = maps
            .as_ref()
            .and_then(|maps| child(maps, "current"))
            .map_or_else(|| "-".to_owned(), |map| name(&map));
        let mut parts = vec![map];
        if let Some(clock) = clock(&obj, maps.as_ref(), now) {
            parts.push(clock);
        }
        let rows: AnyDictionary = props.get("_props").to();
        parts.push(format!("{} props", rows.len()));
        parts.push(child(&player, "movement_style").map_or_else(
            || "-".to_owned(),
            |style| style.get("display_name").to::<GString>().to_string(),
        ));
        if flag(&player, "creative") {
            parts.push("CREATIVE".to_owned());
        }
        if let Some(manager) = child(&obj, "_timer_manager") {
            timer_parts(&mut parts, &game, &manager, &id);
        }
        let status: Callable = obj.get("status_fn").to();
        if status.is_valid()
            && let Ok(extra) = status.callv(&varray![&id]).try_to::<PackedStringArray>()
        {
            parts.extend(extra.as_slice().iter().map(ToString::to_string));
        }
        label(&obj, "_status", &parts.join("   ·   "));
    }
    if !obj.get("_tools").is_nil() {
        let tool = obj.get("tool_name").to::<GString>();
        let tool = if tool.is_empty() {
            "Nothing".to_owned()
        } else {
            tool.to_variant()
                .call("capitalize", &[])
                .to::<GString>()
                .to_string()
        };
        let armed = obj.get("armed_prop").to::<StringName>();
        let prop = child(&props, "catalogue")
            .filter(|_| !armed.is_empty())
            .map_or_else(
                || "nothing".to_owned(),
                |mut catalogue| {
                    let mut defs: AnyDictionary = catalogue.get("_by_id").to();
                    if defs.len() != catalogue.get("props").to::<AnyArray>().len() {
                        catalogue.call("_reindex", &[]);
                        defs = catalogue.get("_by_id").to();
                    }
                    defs.get(&armed)
                        .and_then(|row| object(&row))
                        .map_or_else(|| armed.to_string(), |def| name(&def))
                },
            );
        let key: Callable = obj.get("key_fn").to();
        let key = if key.is_valid() {
            key.callv(&varray![StringName::from("pg_spawn_menu")])
                .stringify()
                .to_string()
        } else {
            "Q".to_owned()
        };
        let limit = prop_count(&props, &id);
        label(
            &obj,
            "_tools",
            &format!("{tool}   ·   {prop} armed   ·   {limit} props   ·   hold {key} to spawn"),
        );
    }
}

fn name(def: &Obj) -> String {
    let display = def.get("display_name").to::<GString>();
    if display.is_empty() {
        def.get("id").stringify().to_string()
    } else {
        display.to_string()
    }
}

fn clock(hud: &Obj, maps: Option<&Obj>, now: f64) -> Option<String> {
    let seconds = if let Some(view) = child(hud, "clock_view").filter(|v| flag(v, "known")) {
        if !flag(&view, "has_clock") {
            return None;
        }
        let elapsed = if flag(&view, "running") {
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

fn prop_count(props: &Obj, id: &Variant) -> String {
    let rows: AnyDictionary = props.get("_props").to();
    let owners: AnyDictionary = props.get("_by_player").to();
    let stack = owners
        .get(id)
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .unwrap_or_default();
    let used = stack
        .iter_shared()
        .filter_map(|n| rows.get(&n))
        .filter_map(|v| object(&v))
        .filter_map(|prop| child(&prop, "def"))
        .filter(|def| {
            let group = def.get("limit_group").to::<StringName>();
            group.is_empty() || group == StringName::from("props")
        })
        .count();
    let group = StringName::from("props");
    let base = child(props, "limits")
        .and_then(|limits| limits.get("group_limits").to::<AnyDictionary>().get(&group))
        .map_or(0, |n| n.to::<i64>().max(0));
    let resolve: Callable = props.get("limit_resolver").to();
    let max = if resolve.is_valid() {
        resolve.callv(&varray![id, &group, base]).to::<i64>()
    } else {
        base
    };
    let cap = if max > 0 {
        max.to_string()
    } else {
        "no limit".to_owned()
    };
    format!("{used}/{cap}")
}

fn weapon(hud: &Obj, rig: Option<Obj>) {
    let Ok(mut ammo) = hud.get("ammo").try_to::<Gd<Control>>() else {
        return;
    };
    let icon = hud.get("weapon_icon").try_to::<Gd<Control>>().ok();
    let arsenal = rig.and_then(|rig| child(&rig, "arsenal"));
    let slot = arsenal
        .as_ref()
        .and_then(|a| object(&crate::held_slot::current(a)));
    let (Some(arsenal), Some(slot), Some(def)) =
        (arsenal, slot.clone(), slot.and_then(|s| child(&s, "def")))
    else {
        if !ammo.get("weapon_name").to::<GString>().is_empty() {
            ammo.call("clear", &[]);
        }
        if let Some(mut icon) = icon
            && !icon.get("weapon_id").to::<StringName>().is_empty()
        {
            icon.call("clear", &[]);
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
    let title = if title.is_empty() {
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
    let (magazine, reserve, low, infinite) = if kind.to::<StringName>().is_empty() {
        (-1, -1, false, false)
    } else {
        let reserve = crate::held_slot::reserve(&arsenal, &kind).unwrap_or(0);
        let rounds = slot.get("magazine").to::<i64>();
        if capacity > 0 {
            (
                rounds,
                reserve,
                rounds * 4 <= capacity,
                flag(&def, "infinite_reserve"),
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

pub(super) fn follow(hud: &Obj, hands: Option<Obj>) {
    static VIEW: Stock = Stock::new("zee_view_model.gd", &[]);
    let hands = hands.filter(|view| VIEW.extends(view));
    let fraction = hands
        .as_ref()
        .map_or(0.0, |view| view.get("_aim_fraction").to::<f64>());
    let scoped = hands
        .as_ref()
        .is_some_and(|view| crate::gs_weapon::zee::aim::fraction(view) > 0.0);
    if let Some(mut scope) = child(hud, "scope") {
        scope.set(
            "fraction",
            &(if scoped { fraction } else { 0.0 }).to_variant(),
        );
        if let Some(view) = hands {
            crate::gs_weapon::scope_lens::follow(scope, view);
        }
    }
    if let Some(mut dot) = child(hud, "_crosshair") {
        dot.set("visible", &(!scoped).to_variant());
        if flag(hud, "_crosshair_fades") {
            dot.set(
                "_aim",
                &(if scoped {
                    0.0
                } else {
                    fraction.clamp(0.0, 1.0)
                })
                .to_variant(),
            );
        }
    }
}

fn draw_timer(mut block: Gd<Control>, player: &Obj) {
    let (Some(timer), Some(controller)) = (child(player, "timer"), child(player, "controller"))
    else {
        return;
    };
    let style = child(&timer, "style")
        .map(|style| style.get("display_name").stringify())
        .unwrap_or_default();
    let speed =
        super::state_of(player).map_or(0.0, |state| crate::script_answers::stance(&state).speed);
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
    block.set("run", &timer.get("run"));
    block.set("speed", &speed.to_variant());
    block.set("stats", &stats.to_variant());
    block.queue_redraw();
}

fn timer_parts(parts: &mut Vec<String>, game: &Obj, manager: &Obj, id: &Variant) {
    let records: AnyDictionary = game.get("_record_keys").to();
    let key = records.get(id).unwrap_or_else(|| id.clone());
    let players: AnyDictionary = manager.get("_players").to();
    let Some(player) = players.get(&key).and_then(|v| object(&v)) else {
        return;
    };
    if let Some(checkpoints) = child(&player, "checkpoints") {
        let saved: AnyArray = checkpoints.get("saved").to();
        if !saved.is_empty() {
            parts.push(format!(
                "cp {}/{}",
                checkpoints.get("index").to::<i64>() + 1,
                saved.len()
            ));
        }
    }
    if let Some(timer) = child(&player, "timer") {
        if child(&timer, "run").is_some_and(|run| flag(&run, "used_checkpoints")) {
            parts.push("PRACTICE".to_owned());
        }
        let track = timer.get("track").to::<i64>();
        parts.push(match track {
            0 => "Main".to_owned(),
            1.. => format!("Bonus {track}"),
            _ => format!("Track {track}"),
        });
    }
}
