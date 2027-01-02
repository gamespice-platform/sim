//! Weapon handover at spawn. Keep the server's stream per bot life and the
//! cached, entitlement-checked entry list per kit.
pub(super) mod arm;
use super::{global, who};
use crate::game_frame::{num, obj};
use crate::gs_weapon::{carry, fitting, inventory, turn};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;
type Obj = Gd<Object>;
static PLAYER: Stock = Stock::new(
    "fc_player_build.gd",
    &[
        "hold",
        "_empty_hands",
        "_wear_gear",
        "give_loadout",
        "give_default_loadout",
    ],
);
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal.gd", &["equip"]);
static BOT: Stock = Stock::new(
    "fc_bot_loadouts.gd",
    &[
        "draw",
        "draw_kit",
        "candidates",
        "_filter",
        "weight_of",
        "pick",
        "_refresh_override",
        "built_for",
    ],
);
static GAME: Stock = Stock::new(
    "fc_game_loadouts.gd",
    &[
        "_give_bot_loadout",
        "_fit_bot_attachments",
        "_loadout_key",
        "apply_loadout",
    ],
);

fn empty(player: &mut Obj, arsenal: &mut Obj) {
    if PLAYER.own(player) & 2 != 0 {
        player.call("_empty_hands", &[]);
        return;
    }
    inventory::clear(arsenal);
    player.set("chute_worn", &false.to_variant());
    if let Some(mut chute) = obj(player, "chute") {
        chute.set("held_before", &0i64.to_variant());
    }
}

pub(super) fn hold(player: &mut Obj, number: i64) {
    if !PLAYER.extends(player) || PLAYER.own(player) & 1 != 0 {
        player.call("hold", vslice![number]);
        return;
    }
    hold_stock(player, number);
}

pub(super) fn hold_stock(player: &mut Obj, number: i64) {
    let Some(mut arsenal) = obj(player, "arsenal") else {
        return;
    };
    let equip = if !ARSENAL.extends(&arsenal) || ARSENAL.own(&arsenal) != 0 {
        arsenal.call("equip", vslice![number]).booleanize()
    } else if whole(&arsenal, "_current") != number && crate::held_slot::has_slot(&arsenal, number)
    {
        carry::force(&mut arsenal, number);
        true
    } else {
        false
    };
    if !equip && let Some(state) = obj(player, "controller").and_then(|c| obj(&c, "state")) {
        turn::select(arsenal, number, whole(&state, "tick"));
    }
}

fn wear(player: &mut Obj, id: &StringName) {
    if PLAYER.own(player) & 4 != 0 {
        player.call("_wear_gear", vslice![*id]);
        return;
    }
    let parachute = StringName::from("parachute");
    if *id == parachute {
        player.set("chute_worn", &true.to_variant());
    }
    let armour = StringName::from("armour");
    if *id == armour
        && let Some(mut health) = obj(player, "health")
    {
        static HEALTH: Stock = Stock::new("gs_health.gd", &["add_armour"]);
        if !HEALTH.extends(&health) || HEALTH.own(&health) != 0 {
            crate::gs_combat::healths::armour(&mut health, 100.0);
        } else if flag(&health, "alive") {
            let before = num(&health, "armour");
            let landed = (num(&health, "max_armour") - before).min(100.0);
            if landed > 0.0 {
                health.set("armour", &(before + landed).to_variant());
                health.emit_signal("armour_changed", vslice![before + landed]);
            }
        }
    }
}

fn defaults(player: &Obj) -> Vec<StringName> {
    let Some(mut content) = obj(player, "FcContent") else {
        return Vec::new();
    };
    let Some(roles) = obj(&content, "Roles") else {
        return Vec::new();
    };
    if !flag(&roles, "_scanned") || obj(&roles, "Packs").is_some_and(|p| flag(&p, "stale")) {
        return content
            .call("default_loadout", &[])
            .to::<Array<StringName>>()
            .iter_shared()
            .collect();
    }
    let selected = roles.get("_by_role").to::<VarDictionary>();
    let base = roles.get("ROLE_DEFAULT").to::<VarDictionary>();
    ["melee", "secondary", "primary", "thrown"]
        .iter()
        .filter_map(|name| {
            let key = StringName::from(*name);
            selected
                .get(&key)
                .or_else(|| base.get(&key))
                .map(|v| v.to())
        })
        .collect()
}

pub(super) fn give_default(player: &mut Obj) {
    let Some(mut arsenal) = obj(player, "arsenal") else {
        return;
    };
    empty(player, &mut arsenal);
    for id in defaults(player) {
        inventory::give(&mut arsenal, &id, true);
    }
    hold(player, 3);
}
pub(super) fn give(player: &mut Obj, entries: AnyArray) {
    let Some(mut arsenal) = obj(player, "arsenal") else {
        return;
    };
    empty(player, &mut arsenal);
    let mut hand = 0;
    for raw in entries.iter_shared() {
        let Some(item) = raw
            .to::<VarDictionary>()
            .get("item")
            .and_then(|i| i.try_to::<Obj>().ok())
        else {
            continue;
        };
        let id = item.get("id").to::<StringName>();
        let Some(def) = inventory::definition(&arsenal, &id) else {
            wear(player, &id);
            continue;
        };
        if !flag(&inventory::give(&mut arsenal, &id, true), "ok") {
            godot_warn!(
                "Could not give {id} to player {}",
                whole(player, "player_id")
            );
            continue;
        }
        let slot = whole(&def, "slot");
        if hand == 0 || slot != 4 && (hand == 4 || slot > hand) {
            hand = slot;
        }
    }
    if !crate::held_slot::has_slot(&arsenal, 1)
        && let Some(knife) = defaults(player).first()
    {
        inventory::give(&mut arsenal, knife, true);
    }
    if hand > 0 {
        hold(player, hand);
    }
}

fn attach(player: &Obj, kit: &Obj) {
    let Some(mut arsenal) = obj(player, "arsenal") else {
        return;
    };
    let attachments = kit.get("attachments").to::<VarDictionary>();
    if attachments.is_empty() || obj(&arsenal, "attachments").is_none() {
        return;
    }
    let Some(mut class) = global("GSWeaponFitting") else {
        return;
    };
    for slot in crate::held_slot::slots(&arsenal) {
        let Some(held) = inventory::front(&arsenal, slot) else {
            continue;
        };
        let id = inventory::slot_id(&held);
        let Some(mounts) = attachments.get(&GString::from(&id)) else {
            continue;
        };
        let mut fit = class.call("new", &[]).to::<Obj>();
        fit.set("weapon_id", &id.to_variant());
        let mut table = fit.get("_fitted").to::<VarDictionary>();
        if let Ok(mounts) = mounts.try_to::<VarDictionary>() {
            for (name, value) in mounts.iter_shared() {
                table.set(
                    &StringName::from(&name.stringify()),
                    &StringName::from(&value.stringify()),
                );
            }
        }
        if !fitting::apply(&mut arsenal, slot, &fit) {
            godot_warn!("Could not fit bot attachment to {id}");
        }
    }
}

fn weight(kit: &Obj, overrides: &VarDictionary) -> f64 {
    if overrides.is_empty() {
        return num(kit, "weight");
    }
    overrides
        .get(&kit.get("id"))
        .map_or(0.0, |v| crate::game_frame::float(&v))
        * num(kit, "share")
}

/// The kits a bot at `difficulty` can draw, with their weights; a difficulty no kit allows is ignored.
fn candidates(kits: &mut Obj, difficulty: &GString) -> Vec<(Obj, f64)> {
    let own = BOT.own(kits);
    let asked = if own & 4 != 0 {
        Some("candidates")
    } else if own & 8 != 0 {
        Some("_filter")
    } else {
        None
    };
    let overrides = kits.get("_override").to::<VarDictionary>();
    let list = match asked {
        None => kits.get("kits"),
        Some(name) => kits.call(name, vslice![*difficulty]),
    };
    let mut all = Vec::new();
    let mut fitting = Vec::new();
    for raw in list.to::<AnyArray>().iter_shared() {
        let Ok(kit) = raw.try_to::<Obj>() else {
            continue;
        };
        let w = if own & 16 != 0 {
            crate::game_frame::float(&kits.call("weight_of", vslice![kit]))
        } else {
            weight(&kit, &overrides)
        };
        if w <= 0.0 {
            continue;
        }
        let levels = kit.get("difficulty").to::<PackedStringArray>();
        if asked.is_some()
            || difficulty.is_empty()
            || levels.is_empty()
            || levels.as_slice().contains(difficulty)
        {
            fitting.push((kit.clone(), w));
        }
        all.push((kit, w));
    }
    if fitting.is_empty() { all } else { fitting }
}

/// The next life's kit for bot `id`; `source` is the script that holds `seed` and `mode`.
fn draw(kits: &mut Obj, source: &Obj, id: i64, difficulty: &GString) -> Option<Obj> {
    let mut lives = kits.get("_lives").to::<VarDictionary>();
    let life = lives.get(id).map_or(0, |v| v.to::<i64>());
    lives.set(id, life + 1);
    let seed = whole(source, "seed")
        .wrapping_mul(1_000_003)
        .wrapping_add(id.wrapping_mul(7919))
        .wrapping_add(life.wrapping_mul(104_729));
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed((seed & i64::MAX) as u64);
    if source.get("mode") != kits.get("_override_text") {
        kits.call("_refresh_override", &[]);
    }
    let mut from = candidates(kits, difficulty);
    let roll = f64::from(rng.randf());
    if BOT.own(kits) & 32 != 0 {
        // A copy of the pool, for its element type.
        let list = kits.get("kits").call("duplicate", &[]);
        list.call("clear", &[]);
        for (kit, _) in &from {
            list.call("append", vslice![*kit]);
        }
        return kits.call("pick", vslice![list, roll]).try_to().ok();
    }
    let total = from.iter().map(|(_, w)| *w).sum::<f64>();
    let mut at = roll.clamp(0.0, 0.999_999) * total;
    for (kit, w) in &from {
        at -= w;
        if at < 0.0 {
            return Some(kit.clone());
        }
    }
    from.pop().map(|(kit, _)| kit)
}

/// `FcBotLoadouts.draw_kit`.
pub(super) fn draw_kit(kits: &mut Obj, id: i64, difficulty: &GString) -> Option<Obj> {
    let source = kits.get_script()?.upcast::<Object>();
    draw(kits, &source, id, difficulty)
}

/// Resolved loadout entries in the order they are given: melee, primary, sidearm, thrown, the rest.
pub(super) fn give_order(entries: &AnyArray) -> Array<VarDictionary> {
    let rank = |entry: &VarDictionary| match entry.get("arsenal_slot").map_or(0, |v| super::int(&v))
    {
        1 => 0,
        3 => 1,
        2 => 2,
        4 => 3,
        _ => 4,
    };
    let mut rows: Vec<VarDictionary> = entries
        .iter_shared()
        .filter_map(|raw| raw.try_to().ok())
        .collect();
    rows.sort_by_key(rank);
    let mut out = Array::new();
    for row in &rows {
        out.push(row);
    }
    out
}

/// What `key` may take: everything or not, the unlocks held (by text), and the object when one was made.
fn entitled(manager: &mut Obj, key: &GString) -> (bool, Array<StringName>, Option<Obj>) {
    static MANAGER: Stock = Stock::new("gs_loadout_manager.gd", &["entitlements_for"]);
    static HELD: Stock = Stock::new("gs_loadout_entitlements.gd", &["to_list"]);
    if stock(&MANAGER, manager)
        && obj(manager, "config").is_some_and(|c| !flag(&c, "enforce_entitlements"))
    {
        return (true, Array::new(), None);
    }
    let Ok(mut held) = manager
        .call("entitlements_for", vslice![*key])
        .try_to::<Obj>()
    else {
        return (false, Array::new(), None);
    };
    let ids = if stock(&HELD, &held) {
        let mut names: Vec<(String, StringName)> = held
            .get("_held")
            .to::<VarDictionary>()
            .keys_shared()
            .map(|name| (name.stringify().to_string(), name.to::<StringName>()))
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        names.into_iter().map(|(_, name)| name).collect()
    } else {
        held.call("to_list", &[]).to()
    };
    (flag(&held, "unrestricted"), ids, Some(held))
}

fn stock(rule: &Stock, of: &Obj) -> bool {
    rule.extends(of) && rule.own(of) == 0
}

/// `[loadout, entries]` of `kit`, made once while the schema, catalogue, rules, entitlements and default loadout stay
/// the same. The entries are read-only, so an edit fails instead of reaching other bots.
pub(super) fn built_for(kits: &mut Obj, kit: &Obj, manager: &mut Obj, key: &GString) -> VarArray {
    let Some(schema) = obj(manager, "schema") else {
        return VarArray::new();
    };
    let (all, ids, held) = entitled(manager, key);
    let defaults: Array<StringName> = defaults(kits).into_iter().collect();
    let mut memo = VarArray::new();
    for part in [
        kit.to_variant(),
        schema.to_variant(),
        schema.get("catalogue"),
        manager.get("rules"),
        all.to_variant(),
        ids.to_variant(),
        defaults.to_variant(),
    ] {
        memo.push(&part);
    }
    let mut built = kits.get("_built").to::<VarDictionary>();
    if let Some(hit) = built.get(&memo.to_variant()) {
        return hit.to();
    }
    let held = held.map_or_else(
        || manager.call("entitlements_for", vslice![*key]),
        |held| held.to_variant(),
    );
    let loadout = kits.call("_build", vslice![*kit, *manager, held, defaults]);
    let resolved = manager.call("resolve", vslice![loadout]);
    let entries = give_order(&resolved.to::<AnyArray>());
    for entry in entries.iter_shared() {
        entry.to_variant().call("make_read_only", &[]);
    }
    let entries = entries.to_variant();
    entries.call("make_read_only", &[]);
    let mut out = VarArray::new();
    out.push(&loadout);
    out.push(&entries);
    built.set(&memo.to_variant(), &out.to_variant());
    out
}

fn kit_entries(game: &mut Obj, player: &Obj) -> Option<(Obj, AnyArray)> {
    let mut manager = obj(game, "loadouts")?;
    let class = obj(game, "FcBotLoadouts")?;
    if obj(game, "bot_loadouts").is_none() {
        let mut kits = class.clone().call("new", &[]).to::<Obj>();
        kits.call("load_from", &[]);
        game.set("bot_loadouts", &kits.to_variant());
    }
    let mut kits = obj(game, "bot_loadouts")?;
    let id = whole(player, "player_id");
    let difficulty = if game.has_meta("gs_bot_settings") {
        game.get_meta("gs_bot_settings")
            .try_to::<Obj>()
            .ok()
            .and_then(|s| obj(&s, "profile"))
            .map_or_else(GString::new, |p| p.get("preset_name").to())
    } else {
        GString::new()
    };
    let key = if GAME.own(game) & 4 != 0 {
        game.call("_loadout_key", vslice![id]).to::<GString>()
    } else {
        obj(game, "loadout_identity")?
            .get("_key_of")
            .to::<VarDictionary>()
            .get(id)
            .map_or_else(
                || GString::from(&format!("arena-player-{id:08}")),
                |v| v.to(),
            )
    };
    let own = BOT.own(&kits);
    if !BOT.extends(&kits) || own & 1 != 0 {
        let drawn = kits
            .call("draw", vslice![manager, key, id, difficulty])
            .try_to::<Obj>()
            .ok()?;
        return Some((obj(&drawn, "kit")?, drawn.get("entries").to()));
    }
    obj(&manager, "schema")?;
    let kit = if own & 2 != 0 {
        kits.call("draw_kit", vslice![id, difficulty])
            .try_to::<Obj>()
            .ok()?
    } else {
        draw(&mut kits, &class, id, &difficulty)?
    };
    let built = if own & 128 != 0 {
        kits.call("built_for", vslice![kit, manager, key]).to()
    } else {
        built_for(&mut kits, &kit, &mut manager, &key)
    };
    Some((kit, built.get(1)?.to()))
}

pub(super) fn bot(game: &mut Obj, player: &mut Obj) -> bool {
    let Some((kit, entries)) = kit_entries(game, player) else {
        return false;
    };
    if let Some(class) = obj(game, "FcBotLoadouts")
        && flag(&class, "regive_supported")
        && let Some(mut arsenal) = obj(player, "arsenal")
    {
        arsenal.set("reuse_behaviours", &class.get("regive"));
    }
    if PLAYER.own(player) & 8 != 0 || !PLAYER.extends(player) {
        player.call("give_loadout", vslice![entries]);
    } else {
        give(player, entries);
    }
    player.set_meta("bot_loadout", &kit.get("id"));
    if GAME.own(game) & 2 != 0 {
        game.call("_fit_bot_attachments", vslice![*player, kit]);
    } else {
        attach(player, &kit);
    }
    arm::equip(game, player);
    guard(player);
    true
}

fn guard(player: &mut Obj) {
    let Some(mut arsenal) = obj(player, "arsenal") else {
        return;
    };
    if !who::living(player) || !crate::held_slot::slots(&arsenal).is_empty() {
        return;
    }
    if PLAYER.own(player) & 16 != 0 {
        player.call("give_default_loadout", &[]);
    } else {
        give_default(player);
    }
    if crate::held_slot::slots(&arsenal).is_empty()
        && let Some(mut catalogue) = obj(&arsenal, "catalogue")
    {
        for id in catalogue
            .call("ids", &[])
            .to::<Array<StringName>>()
            .iter_shared()
        {
            if flag(&inventory::give(&mut arsenal, &id, true), "ok") {
                break;
            }
        }
        if let Some(first) = crate::held_slot::slots(&arsenal).first() {
            hold(player, *first);
        }
    }
    godot_warn!("Repaired empty arsenal for {}", whole(player, "player_id"));
}

pub(super) fn default_for(player: &mut Obj) {
    if PLAYER.own(player) & 16 != 0 || !PLAYER.extends(player) {
        player.call("give_default_loadout", &[]);
    } else {
        give_default(player);
    }
}

pub(super) fn bot_spawn(game: &mut Obj, player: &mut Obj, id: i64) -> bool {
    GAME.extends(game)
        && GAME.own(game) & 9 == 0
        && (player.has_meta("bot") || id >= whole(game, "BOT_SESSION_BASE"))
        && bot(game, player)
}
