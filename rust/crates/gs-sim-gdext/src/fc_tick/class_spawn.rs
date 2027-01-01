//! Player stack spawn event. Keep class landing before the alive signal and
//! cancel the director's secondary queue after the roster has been updated.
use super::global;
use crate::game_frame::{float, num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
fn stock(rule: &Stock, of: &Obj) -> bool {
    rule.extends(of) && rule.own(of) == 0
}

fn class(classes: &mut Obj, key: &GString) -> StringName {
    static MANAGER: Stock = Stock::new(
        "gs_player_class_manager.gd",
        &["apply_pending", "class_of", "_refusal", "force"],
    );
    if !stock(&MANAGER, classes) {
        return classes.call("apply_pending", vslice![*key]).to();
    }
    let mut pending = classes.get("_pending").to::<VarDictionary>();
    let mut current = classes.get("_current").to::<VarDictionary>();
    let old = current
        .get(key)
        .map_or_else(StringName::default, |v| v.to());
    let Some(wanted) = pending.get(key) else {
        return old;
    };
    let why = classes
        .call("_refusal", vslice![*key, wanted])
        .to::<GString>();
    if !why.is_empty() {
        pending.remove(key);
        classes.emit_signal("class_refused", vslice![*key, wanted, why]);
        return old;
    }
    if !flag(classes, "authoritative") {
        return old;
    }
    pending.remove(key);
    let new = wanted.to::<StringName>();
    if new != old {
        current.set(key, &new);
        classes.emit_signal("class_changed", vslice![*key, old, new]);
    }
    new
}

fn definition(classes: &mut Obj, key: &GString) -> Option<Obj> {
    static MANAGER: Stock = Stock::new("gs_player_class_manager.gd", &["def_of", "class_of"]);
    static CAT: Stock = Stock::new(
        "gs_player_class_catalogue.gd",
        &["get_class_def", "_ensure_built"],
    );
    let cat = obj(classes, "catalogue")?;
    if !stock(&MANAGER, classes) || !stock(&CAT, &cat) || !flag(&cat, "_built") {
        return classes.call("def_of", vslice![*key]).try_to().ok();
    }
    let id = classes.get("_current").to::<VarDictionary>().get(key)?;
    cat.get("_by_id")
        .to::<VarDictionary>()
        .get(&id)?
        .try_to()
        .ok()
}

fn immunity(game: &Obj, id: i64, def: Option<&Obj>) {
    let Some(resolver) = obj(game, "combat").and_then(|c| obj(&c, "resolver")) else {
        return;
    };
    let mut immune = if let Some(existing) = obj(&resolver, "immunity") {
        existing
    } else {
        let Some(mut class) = global("GSGameClassImmunity") else {
            return;
        };
        let Some(combat) = obj(game, "combat") else {
            return;
        };
        let Ok(made) = class.call("ensure", vslice![combat]).try_to::<Obj>() else {
            return;
        };
        made
    };
    static IMMUNE: Stock = Stock::new("gs_damage_immunity.gd", &["set_immune", "clear"]);
    if !stock(&IMMUNE, &immune) {
        if let Some(def) = def {
            immune.call("set_immune", vslice![id, def.get("immune_to")]);
        } else {
            immune.call("clear", vslice![id]);
        }
        return;
    }
    let table = immune.get("_by_entity");
    let revision = (whole(&immune, "revision") + 1).to_variant();
    immune.set("revision", &revision);
    let mut kinds = Dictionary::<StringName, bool>::new();
    if let Some(def) = def {
        for name in def.get("immune_to").to::<Array<StringName>>().iter_shared() {
            kinds.set(&name, true);
        }
    }
    if kinds.is_empty() {
        table.call("erase", vslice![id]);
    } else {
        table.call("set", vslice![id, kinds]);
    }
}

fn movement(player: &mut Obj, def: &Obj) {
    static PLAYER: Stock = Stock::new("fc_player_build.gd", &["apply_class_movement"]);
    if stock(&PLAYER, player) {
        stock_movement(player, def);
    } else {
        player.call("apply_class_movement", vslice![*def]);
    }
}

/// The movement a player was built with, taken before the first class scales it.
/// Tells the cached movement numbers that a player's speeds changed.
fn speed_written(player: &Obj) {
    if let Some(mut loops) = obj(player, "FcSideLoops") {
        let speed_writes = (whole(&loops, "speed_writes") + 1).to_variant();
        loops.set(
            "speed_writes",
            &speed_writes,
        );
    }
}

/// Writes one movement rule in the type `tuning` holds it in: RULES carries every value as a float32.
pub(super) fn set_rule(tuning: &mut Obj, key: &str, value: &Variant) {
    let value = float(value);
    let kind = tuning.get(key).get_type();
    let typed = if key.ends_with("_enabled") || kind == VariantType::BOOL {
        (value != 0.0).to_variant()
    } else if kind == VariantType::INT {
        (value.round() as i64).to_variant()
    } else {
        value.to_variant()
    };
    tuning.set(key, &typed);
}

/// RULES' movement numbers for one player; a class that overrides `apply_movement_rules` is asked in script.
pub(crate) fn movement_rules(player: &mut Obj, rules: &VarDictionary) {
    static PLAYER: Stock = Stock::new("fc_player_build.gd", &["apply_movement_rules"]);
    if stock(&PLAYER, player) {
        stock_movement_rules(player, rules);
    } else {
        player.call("apply_movement_rules", &[rules.to_variant()]);
    }
}

/// Writes `rules` into the player's movement and into the class base it is re-derived from, or the next class change
/// would put the old value back. A key not in `MOVEMENT_RULES` is ignored: RULES came over the wire.
pub(super) fn stock_movement_rules(player: &mut Obj, rules: &VarDictionary) {
    let Some(mut tuning) = obj(player, "controller").and_then(|c| obj(&c, "tunables")) else {
        return;
    };
    speed_written(player);
    let (Ok(known), Ok(posed)) = (
        player
            .get("MOVEMENT_RULES")
            .try_to::<PackedStringArray>(),
        player.get("BODY_RULES").try_to::<VarDictionary>(),
    ) else {
        godot_error!("Fatal Contact's movement rule names are missing from the player");
        return;
    };
    let mut base = obj(player, "_class_base");
    let mut held = player
        .get("_body_rules")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    let mut reposed = false;
    for (name, value) in rules.iter_shared() {
        let key = name.stringify();
        if !known.contains(&key) {
            continue;
        }
        if posed.contains_key(&key) {
            held.set(&key, float(&value));
            reposed = true;
            continue;
        }
        let key = key.to_string();
        set_rule(&mut tuning, &key, &value);
        if let Some(base) = &mut base {
            set_rule(base, &key, &value);
        }
    }
    if !reposed {
        return;
    }
    let Some(mut motion) = obj(player, "body_motion") else {
        return;
    };
    if flag(player, "_row_armed") {
        player.call("_row_drop", &[]);
    }
    for (key, value) in held.iter_shared() {
        motion.set(&key.stringify().to_string(), &value);
    }
}

fn class_base(player: &mut Obj, tuning: &Obj) -> Option<Obj> {
    if let Some(base) = obj(player, "_class_base") {
        return Some(base);
    }
    let mut base = obj(player, "ClassBase")?.call("new", &[]).try_to::<Obj>().ok()?;
    for field in ["max_speed", "jump_height"] {
        base.set(field, &tuning.get(field));
    }
    player.set("_class_base", &base.to_variant());
    Some(base)
}

/// Writes the wall run numbers a class sets; one it leaves out keeps the server's value.
pub(super) fn class_attributes(def: &Obj, tuning: &mut Obj) -> i64 {
    let Ok(attributes) = def.get("attributes").try_to::<VarDictionary>() else {
        return 0;
    };
    let mut written = 0;
    for field in ["wall_run_min_height", "wall_run_min_length"] {
        if let Some(value) = attributes.get(field) {
            tuning.set(field, &float(&value).to_variant());
            written += 1;
        }
    }
    written
}

/// The class's `look_down_back` (metres your body trails back looking down), else `usual`.
pub(super) fn look_down_back(def: &Obj, usual: f64) -> f64 {
    def.get("attributes")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|attributes| attributes.get("look_down_back"))
        .map_or(usual, |value| float(&value).clamp(0.0, 2.0))
}

/// Scales a player's movement by their class, from the numbers the player was built with.
pub(super) fn stock_movement(player: &mut Obj, def: &Obj) {
    let Some(mut tuning) = obj(player, "controller").and_then(|c| obj(&c, "tunables")) else {
        return;
    };
    let Some(base) = class_base(player, &tuning) else {
        return;
    };
    for (field, scale) in [
        ("max_speed", "move_speed_scale"),
        ("jump_height", "jump_scale"),
    ] {
        tuning.set(field, &(num(&base, field) * num(def, scale)).to_variant());
    }
    tuning.set("mass", &def.get("mass"));
    for field in [
        "walk_speed_scale",
        "sprint_speed_scale",
        "crouch_speed_scale",
        "stamina_drain",
        "stamina_recover",
        "stamina_resume_at",
        "stamina_exhaust_delay",
    ] {
        let value = num(def, field);
        if value >= 0.0 && !tuning.get(field).is_nil() {
            tuning.set(field, &value.to_variant());
        }
    }
    class_attributes(def, &mut tuning);
    speed_written(player);
    let back = look_down_back(def, num(player, "LOOK_DOWN_BACK"));
    player.set("first_person_look_down_back", &back.to_variant());
}

fn numbers(
    stack: &mut Obj,
    game: &Obj,
    classes: &mut Obj,
    player: &mut Obj,
    key: &GString,
    id: i64,
) {
    static STACK: Stock = Stock::new("fc_player_stack.gd", &["apply_class_numbers"]);
    if !stock(&STACK, stack) {
        stack.call("apply_class_numbers", vslice![*player]);
        return;
    }
    let def = definition(classes, key);
    immunity(game, id, def.as_ref());
    let Some(def) = def else {
        return;
    };
    if let Some(mut health) = obj(player, "health") {
        for name in [
            "max_health",
            "max_armour",
            "regen_per_second",
            "regen_delay_sec",
        ] {
            health.set(name, &def.get(name));
        }
    }
    movement(player, &def);
}

fn alive(roster: &mut Obj, key: &GString) {
    static ROSTER: Stock = Stock::new("gs_player_roster.gd", &["get_record", "set_alive"]);
    if !stock(&ROSTER, roster) || !flag(roster, "authoritative") {
        roster.call("set_alive", vslice![*key, true]);
        return;
    }
    let Some(mut record) = roster
        .get("_records")
        .to::<VarDictionary>()
        .get(key)
        .and_then(|r| r.try_to::<Obj>().ok())
    else {
        return;
    };
    if !flag(&record, "alive") {
        record.set("alive", &true.to_variant());
        let spawn_count = (whole(&record, "spawn_count") + 1).to_variant();
        record.set(
            "spawn_count",
            &spawn_count,
        );
        roster.emit_signal("alive_changed", vslice![*key, true]);
        roster.emit_signal("changed", vslice![*key, StringName::from("alive")]);
    }
}

fn finish(spectate: &mut Obj, key: &GString) {
    static TEAM: Stock = Stock::new("gs_team_spectate.gd", &["is_spectating", "end"]);
    static MANAGER: Stock = Stock::new("gs_spectator_manager.gd", &["is_spectating", "stop"]);
    let Some(mut host) = obj(spectate, "spectators") else {
        return;
    };
    if !stock(&TEAM, spectate) || !stock(&MANAGER, &host) {
        if spectate.call("is_spectating", vslice![*key]).booleanize() {
            spectate.call("end", vslice![*key]);
        }
        return;
    }
    #[cfg(feature = "players")]
    // Read, never made: a player who has not watched gets no view from a spawn.
    if host
        .get("_views")
        .to::<VarDictionary>()
        .get(key)
        .and_then(|v| v.try_to::<Obj>().ok())
        .is_some_and(|v| whole(&v, "mode") != 0)
    {
        crate::spectate::stop(&mut host, key, false);
        spectate.emit_signal("ended", vslice![*key]);
    }
}

pub(super) fn spawned(stack: &mut Obj, player: &mut Obj) {
    let Some(game) = obj(stack, "game").filter(|game| flag(game, "is_authority")) else {
        return;
    };
    let id = whole(player, "player_id");
    let key = GString::from(&id.to_string());
    if let Some(mut classes) = obj(stack, "classes") {
        let landed = class(&mut classes, &key);
        numbers(stack, &game, &mut classes, player, &key, id);
        stack.emit_signal("class_applied", vslice![id, landed]);
    }
    if let Some(mut roster) = obj(stack, "roster") {
        alive(&mut roster, &key);
    }
    if let Some(mut director) = obj(stack, "spawns") {
        static DIRECTOR: Stock = Stock::new("gs_spawn_director.gd", &["cancel_respawn"]);
        if stock(&DIRECTOR, &director) {
            director
                .get("_respawn_at")
                .to::<VarDictionary>()
                .remove(&key);
        } else {
            director.call("cancel_respawn", vslice![key]);
        }
    }
    if let Some(mut spec) = obj(stack, "spectate") {
        finish(&mut spec, &key);
    }
}
