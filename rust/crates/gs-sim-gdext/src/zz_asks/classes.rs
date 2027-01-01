//! Class assignment, the skin draw and the movement layer applied to a live
//! survivor. Profiles are loaded by the setup code and shared with the host.
use super::{Obj, Stock, dict, flag, num, obj};
use crate::zz_tick::{GSSimZzTick, as_obj, rows};
use godot::classes::{Engine, RandomNumberGenerator};
use godot::prelude::*;

static GAME: Stock = Stock::new("zz_game.gd", &["assign_class", "set_class"]);
static PLAYER: Stock = Stock::new("zz_player.gd", &["apply_class", "retune", "retune_slide"]);
static FEEL: Stock = Stock::new("gs_game_combat_feel.gd", &["track_tunables"]);
static SPRINT: Stock = Stock::new("gs_fps_sprint_rules.gd", &["apply_to", "_members"]);
static SLIDE: Stock = Stock::new("zz_slide_rules.gd", &["apply"]);

fn profiles(script: &mut Obj) -> VarDictionary {
    let engine = Engine::singleton();
    let host = engine
        .get_main_loop()
        .map_or_else(|| engine.clone().upcast::<Object>(), |main| main.upcast());
    if host.has_meta("zz_classes_all") {
        return host.get_meta("zz_classes_all").to();
    }
    script.call("all", &[]).to()
}

fn default_id(all: &VarDictionary) -> GString {
    let engine = Engine::singleton();
    if engine.has_meta("zz_class_default") {
        let id = engine.get_meta("zz_class_default").stringify();
        if all.contains_key(&id) {
            return id;
        }
    }
    GString::from("survivor")
}

fn models(def: &Obj) -> PackedStringArray {
    let attrs = dict(def, "attributes");
    attrs
        .get("models")
        .map_or_else(PackedStringArray::new, |list| {
            rows(&list).into_iter().map(|v| v.stringify()).collect()
        })
}

fn skin(def: &Obj, wanted: &GString, rng: &mut Gd<RandomNumberGenerator>) -> GString {
    let models = models(def);
    if models.is_empty() {
        return GString::new();
    }
    let mode = dict(def, "attributes")
        .get("model_mode")
        .map_or_else(String::new, |v| v.to_string());
    let index = match mode.as_str() {
        "select" if models.as_slice().contains(wanted) => return wanted.clone(),
        "select" | "first" => 0,
        _ => rng.randi() as usize % models.len(),
    };
    models.as_slice()[index].clone()
}

fn offered(all: &VarDictionary, select: bool, csv: &GString) -> PackedStringArray {
    if !select {
        return PackedStringArray::new();
    }
    let csv = csv.to_string();
    let wanted: Vec<_> = csv
        .split(',')
        .filter(|part| !part.is_empty())
        .map(str::trim)
        .collect();
    let mut ids = all
        .iter_shared()
        .filter_map(|(key, value)| {
            let id = key.stringify();
            let def = as_obj(&value)?;
            (if wanted.is_empty() {
                flag(&def, "selectable")
            } else {
                wanted.contains(&id.to_string().as_str())
            })
            .then_some(id)
        })
        .collect::<Vec<_>>();
    ids.sort_by_key(|v| v.to_string());
    ids.into_iter().collect()
}

fn draw(all: &VarDictionary, rng: &mut Gd<RandomNumberGenerator>) -> GString {
    let mut choices = all
        .iter_shared()
        .filter_map(|(key, value)| {
            let attrs = dict(&as_obj(&value)?, "attributes");
            let weight = attrs
                .get("bot_weight")
                .map_or(0., |w| crate::game_frame::float(&w));
            Some((key.stringify(), weight))
        })
        .collect::<Vec<_>>();
    choices.sort_by_key(|(id, _)| id.to_string());
    let total = choices.iter().map(|(_, weight)| *weight).sum::<f64>();
    if total > 0. {
        let mut point = f64::from(rng.randf()) * total;
        for (id, weight) in choices {
            point -= weight;
            if point < 0. {
                return id;
            }
        }
    }
    default_id(all)
}

fn movement(def: &Obj, tunables: &mut Obj) {
    for (field, scale) in [
        ("max_speed", "move_speed_scale"),
        ("jump_height", "jump_scale"),
    ] {
        let value = def.get(scale);
        if value.is_nil() {
            continue;
        }
        let start = num(tunables, field);
        tunables.set(
            field,
            &(start * crate::game_frame::float(&value)).to_variant(),
        );
    }
    if tunables
        .get_property_list()
        .iter_shared()
        .any(|row| row.get("name").is_some_and(|n| n.stringify() == "mass"))
    {
        tunables.set("mass", &def.get("mass"));
    }
    for name in [
        "walk_speed_scale",
        "sprint_speed_scale",
        "crouch_speed_scale",
        "stamina_drain",
        "stamina_recover",
        "stamina_resume_at",
        "stamina_exhaust_delay",
    ] {
        let value = num(def, name);
        if value >= 0. {
            tunables.set(name, &value.to_variant())
        }
    }
}

pub(super) fn slide(t: &mut Obj, config: Option<&Obj>, rules: Option<Obj>) {
    let max = config.map_or_else(|| num(t, "slide_max_speed"), |c| num(c, "slide_max_speed"));
    let sprint = config.is_some_and(|c| flag(c, "sprint_enabled"));
    if let Some(mut rules) = rules
        .clone()
        .filter(|rules| !SLIDE.extends(rules) || SLIDE.own(rules) != 0)
    {
        rules.call("apply", vslice![*t, max, sprint]);
        return;
    }
    let value = |field: &str, default: f64| rules.as_ref().map_or(default, |r| num(r, field));
    let minimum = value("slide_min_speed", 0.);
    t.set(
        "slide_enabled",
        &(sprint && value("slide_enabled", 1.) >= 0.5).to_variant(),
    );
    t.set("slide_requires_sprint", &true.to_variant());
    let slide_min_speed = (if minimum > 0. {
            minimum
        } else {
            num(t, "max_speed") * 1.05
        })
        .to_variant();
    t.set(
        "slide_min_speed",
        &slide_min_speed,
    );
    t.set("slide_max_speed", &max.to_variant());
    for (field, default) in [
        ("slide_boost", 3.5),
        ("slide_friction", 0.9),
        ("slide_duration", 0.9),
        ("slide_cooldown", 0.6),
    ] {
        t.set(field, &value(field, default).to_variant());
    }
}

fn tune(player: &mut Obj) {
    let Some(mut controller) = obj(player, "controller") else {
        return;
    };
    let Some(old) = obj(&controller, "tunables") else {
        return;
    };
    let Some(mut script) = old.get_script() else {
        return;
    };
    let Some(mut t) = as_obj(&script.call("new", &[])) else {
        return;
    };
    if let Some(profiles) = crate::stock::script_constant(&script, "_PROFILES")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        && let Some(legacy) = profiles
            .get("legacy")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        for (k, v) in legacy.iter_shared() {
            t.set(&StringName::from(&k.stringify()), &v)
        }
    }
    t.set("movement_profile", &GString::from("legacy").to_variant());
    t.set("collision_mask", &old.get("collision_mask"));
    let config = obj(player, "config");
    let value = |name: &str, default: f64| config.as_ref().map_or(default, |c| num(c, name));
    t.set("max_speed", &value("run_speed", 6.2).to_variant());
    for (field, default) in [
        ("gravity", 20.),
        ("jump_height", 1.1),
        ("walk_speed_scale", 0.45),
        ("air_accelerate", 12.),
    ] {
        t.set(field, &value(field, default).to_variant());
    }
    t.set("can_walk", &true.to_variant());
    t.set("can_crouch", &true.to_variant());
    t.set(
        "can_sprint",
        &config
            .as_ref()
            .is_some_and(|c| flag(c, "sprint_enabled"))
            .to_variant(),
    );
    if let Some(c) = config.as_ref() {
        for name in [
            "sprint_speed_scale",
            "stamina_enabled",
            "stamina_drain",
            "stamina_recover",
            "stamina_resume_at",
            "stamina_exhaust_delay",
            "sprint_load_speed",
            "sprint_load_drain",
            "sprint_blocks_aim",
            "sprint_toggle",
        ] {
            t.set(name, &c.get(name));
        }
    }
    slide(&mut t, config.as_ref(), obj(player, "slide_rules"));
    for (field, value) in [
        ("crouch_speed_scale", 0.45),
        ("accelerate", 10.),
        ("friction", 6.),
        ("stop_speed", 2.5),
        ("max_air_wish_speed", 1.2),
        ("coyote_time", 0.1),
        ("jump_buffer_time", 0.12),
        ("max_slope_angle", 46.),
        ("radius", 0.4064),
        ("stand_height", 1.83),
        ("crouch_height", 1.372),
        ("step_height", 0.45),
    ] {
        t.set(field, &value.to_variant());
    }
    if let Some(def) = obj(player, "class_def").or_else(super::default_class) {
        movement(&def, &mut t)
    }
    controller.set("tunables", &t.to_variant());
    if let Some(mut sampler) = obj(player, "sampler") {
        sampler.set("tunables", &t.to_variant())
    }
}

pub(crate) fn track(feel: &mut Obj, t: &Obj) {
    if !FEEL.extends(feel) || FEEL.own(feel) != 0 {
        feel.call("track_tunables", vslice![*t]);
        return;
    }
    let mut kept = VarArray::new();
    for value in super::list(feel, "_tunables")
        .iter_shared()
        .filter(|v| as_obj(v).is_some())
    {
        kept.push(&value)
    }
    if !kept.contains(&t.to_variant()) {
        kept.push(&t.to_variant())
    }
    feel.set("_tunables", &kept.to_variant());
    let Some(mut sprint) = obj(feel, "sprint") else {
        return;
    };
    let mut t = t.clone();
    if !SPRINT.extends(&sprint) || SPRINT.own(&sprint) != 0 {
        sprint.call("apply_to", vslice![t]);
        return;
    }
    if let Some(held) = obj(&sprint, "_held") {
        for key in [
            "can_sprint",
            "sprint_speed_scale",
            "stamina_enabled",
            "stamina_drain",
            "stamina_recover",
            "stamina_resume_at",
            "stamina_exhaust_delay",
            "sprint_load_speed",
            "sprint_load_drain",
            "sprint_blocks_aim",
            "sprint_can_shoot",
            "sprint_shot_follows_barrel",
            "sprint_toggle",
            "unscope_on_hit",
            "unscope_hit_time",
        ] {
            t.set(key, &held.get(key));
        }
    }
}

fn apply(player: &mut Obj, id: &StringName, skin: &StringName, def: Option<Obj>) {
    player.set("class_id", &id.to_variant());
    player.set("class_skin", &skin.to_variant());
    player.set("class_def", &def.to_variant());
    if PLAYER.own(player) & 2 != 0 {
        player.call("retune", &[]);
    } else {
        tune(player)
    }
}

fn set(game: &mut Obj, player: &mut Obj, id: &StringName, skin: &StringName, def: Option<Obj>) {
    if !PLAYER.extends(player) || PLAYER.own(player) & 1 != 0 {
        player.call("apply_class", vslice![*id, *skin, def]);
    } else {
        apply(player, id, skin, def.clone())
    }
    let Some(mut t) = obj(player, "controller").and_then(|c| obj(&c, "tunables")) else {
        return;
    };
    if let Some(mut feel) = obj(game, "combat_feel") {
        track(&mut feel, &t)
    }
    if let Some(def) = def {
        let base = obj(game, "config");
        for (field, fallback) in [("max_speed", 6.2), ("jump_height", 1.1)] {
            let key = if field == "max_speed" {
                "run_speed"
            } else {
                field
            };
            let v = base.as_ref().map_or(fallback, |c| num(c, key));
            t.set(field, &v.to_variant());
        }
        movement(&def, &mut t);
    }
}

pub(crate) fn receive(
    game: &mut Obj,
    player: &mut Obj,
    script: &mut Obj,
    id: &StringName,
    skin: &StringName,
) {
    let all = profiles(script);
    let def = all
        .get(&GString::from(id))
        .or_else(|| all.get(&default_id(&all)))
        .and_then(|v| as_obj(&v));
    if !GAME.extends(game) || GAME.own(game) & 2 != 0 {
        game.call("set_class", vslice![*player, *id, *skin, def]);
    } else {
        set(game, player, id, skin, def)
    }
}

fn assign(game: &mut Obj, player: &mut Obj, script: &mut Obj) {
    if !flag(game, "authoritative") {
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    let Ok(mut rng) = game.get("_class_rng").try_to::<Gd<RandomNumberGenerator>>() else {
        return;
    };
    let mut engine = Engine::singleton();
    let default = config.get("class_default").to_string();
    let clean = default.trim();
    let name = if clean.is_empty() { "survivor" } else { clean };
    if !engine.has_meta("zz_class_default")
        || engine.get_meta("zz_class_default").stringify() != name
    {
        engine.set_meta("zz_class_default", &GString::from(name).to_variant());
    }
    let all = profiles(script);
    let wanted = player.get("class_wanted").stringify();
    let id = if flag(player, "is_bot") {
        draw(&all, &mut rng)
    } else if !wanted.is_empty()
        && offered(
            &all,
            flag(&config, "class_select"),
            &config.get("class_allowed").stringify(),
        )
        .as_slice()
        .contains(&wanted)
    {
        wanted
    } else {
        default_id(&all)
    };
    let def = all.get(&id).and_then(|v| as_obj(&v));
    let model = def.as_ref().map_or_else(GString::new, |def| {
        skin(def, &player.get("model_wanted").stringify(), &mut rng)
    });
    let id = StringName::from(&id);
    let model = StringName::from(&model);
    if GAME.own(game) & 2 != 0 {
        game.call("set_class", vslice![*player, id, model, def]);
    } else {
        set(game, player, &id, &model, def)
    }
    game.emit_signal(
        "player_classed",
        vslice![player.get("player_id"), id, model],
    );
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn class_assign(mut game: Obj, mut player: Obj, mut script: Obj) {
        assign(&mut game, &mut player, &mut script)
    }
    #[func]
    fn class_set(
        mut game: Obj,
        mut player: Obj,
        id: StringName,
        skin: StringName,
        def: Option<Obj>,
    ) {
        set(&mut game, &mut player, &id, &skin, def)
    }
    #[func]
    fn class_apply(mut player: Obj, id: StringName, skin: StringName, def: Option<Obj>) {
        apply(&mut player, &id, &skin, def)
    }
    #[func]
    fn retune_player(mut player: Obj) {
        tune(&mut player)
    }
    #[func]
    fn retune_slide(player: Obj) {
        if let Some(mut t) = obj(&player, "controller").and_then(|c| obj(&c, "tunables")) {
            slide(
                &mut t,
                obj(&player, "config").as_ref(),
                obj(&player, "slide_rules"),
            );
        }
    }
    #[func]
    fn class_models(def: Obj) -> PackedStringArray {
        models(&def)
    }
    #[func]
    fn class_skin(def: Obj, wanted: GString, mut rng: Gd<RandomNumberGenerator>) -> GString {
        skin(&def, &wanted, &mut rng)
    }
    #[func]
    fn class_offers(all: VarDictionary, select: bool, csv: GString) -> PackedStringArray {
        offered(&all, select, &csv)
    }
    #[func]
    fn class_draw(all: VarDictionary, mut rng: Gd<RandomNumberGenerator>) -> GString {
        draw(&all, &mut rng)
    }
}
