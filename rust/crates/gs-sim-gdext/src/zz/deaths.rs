//! Damage reactions and the synchronous aftermath of a zombie's death.
use super::hazards::landing;
use crate::{
    game_frame::{num, obj},
    stock::Stock,
    zz_asks::{dict, list, now, player, player_for_entity},
    zz_tick::{GSSimZzTick, Obj, as_obj, flag, int},
};
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

fn roll_seed(subject: i64, tick: i64) -> i64 {
    let h = subject
        .wrapping_mul(0x9e3779b1)
        .wrapping_add(tick.wrapping_mul(0x85ebca77))
        & 0x7fffffff;
    let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b3c6d) & 0x7fffffff;
    h ^ (h >> 12)
}

pub(crate) fn weapon(game: &Obj, id: &Variant) -> Option<Obj> {
    if id.to_string().is_empty() {
        return None;
    }
    let mut table = game
        .get_script()?
        .get_script_constant_map()
        .get("ZzWeapons")
        .and_then(|v| as_obj(&v))?;
    let mut defs = dict(&table, "_by_id");
    if defs.is_empty() {
        table.call("all_defs", &[]);
        defs = dict(&table, "_by_id");
    }
    as_obj(&defs.get(id)?)
}

fn choose(
    mut reactions: Obj,
    headshot: bool,
    power: f64,
    amount: f64,
    asked: StringName,
    seed: i64,
) -> StringName {
    static RULES: Stock = Stock::new("gs_player_death_reactions.gd", &["pick", "find"]);
    static REACTION: Stock = Stock::new("gs_player_death_reaction.gd", &["qualifies"]);
    if !RULES.extends(&reactions) || RULES.own(&reactions) != 0 {
        return reactions
            .call("pick", vslice![headshot, power, amount, asked, seed])
            .to();
    }
    let mut total = 0.;
    let mut candidates = Vec::new();
    for entry in list(&reactions, "_list").iter_shared() {
        let Some(mut entry) = as_obj(&entry) else {
            continue;
        };
        let weight = num(&entry, "weight");
        if weight <= 0. {
            continue;
        }
        let id = entry.get("id").to::<StringName>();
        let named = !asked.is_empty() && asked == id;
        let allows = if !REACTION.extends(&entry) || REACTION.own(&entry) != 0 {
            entry
                .call("qualifies", vslice![headshot, power, amount, named])
                .booleanize()
        } else {
            (!flag(&entry, "needs_headshot") || headshot)
                && (named || !flag(&entry, "needs_power") || power >= num(&entry, "min_power"))
                && amount >= num(&entry, "min_damage")
        };
        if !allows {
            continue;
        }
        if named {
            return id;
        }
        total += weight;
        candidates.push((id, weight));
    }
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed(seed as u64);
    let mut roll = f64::from(rng.randf()) * total;
    let mut choice = StringName::from("limp");
    for (id, weight) in candidates {
        choice = id;
        roll -= weight;
        if roll < 0. {
            break;
        }
    }
    choice
}

fn reaction(
    game: &Obj,
    reactions: Option<Obj>,
    subject: i64,
    damage: Option<&Obj>,
    direction: Vector3,
) -> Variant {
    let Some(mut script) = crate::zz_tick::global("GSPlayerDeath") else {
        return Variant::nil();
    };
    let Some(mut death) = as_obj(&script.call("new", &[])) else {
        return Variant::nil();
    };
    let seed = roll_seed(subject, int(game, "_tick"));
    let amount = damage.map_or(0., |d| num(d, "amount"));
    let amount = if amount.is_finite() {
        amount.max(0.)
    } else {
        0.
    };
    let head = damage.is_some_and(|d| d.get("hit_group").to_string() == "head");
    let dir = if direction.is_finite() && direction.length_squared() > 0.0001 {
        direction.normalized()
    } else {
        Vector3::ZERO
    };
    death.set("roll_seed", &seed.to_variant());
    death.set("headshot", &head.to_variant());
    death.set("damage", &amount.to_variant());
    death.set("direction", &dir.to_variant());
    if let Some(reactions) = reactions {
        let def = damage.and_then(|d| weapon(game, &d.get("weapon_id")));
        let power = def
            .as_ref()
            .and_then(|d| dict(d, "params").get("death_power"))
            .map_or(0., |v| crate::game_frame::float(&v))
            .clamp(0., 1.);
        let named = def
            .and_then(|d| dict(&d, "params").get("death_reaction"))
            .map_or_else(StringName::new, |v| {
                StringName::from(v.to_string().as_str())
            });
        death.set(
            "reaction",
            &choose(reactions, head, power, amount, named, seed).to_variant(),
        );
    }
    death.to_variant()
}

pub(super) fn player_reaction(game: &mut Obj, player: &Obj, damage: Option<&Obj>) -> Variant {
    static GAME: Stock = Stock::new("zz_game.gd", &["decide_death"]);
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game.call(
            "decide_death",
            vslice![player, damage.map(ToGodot::to_variant).unwrap_or_default()],
        );
    }
    let mut dir = damage.map_or(Vector3::ZERO, |d| d.get("direction").to());
    let horde = obj(game, "horde");
    if let Some(d) = damage
        && dir.length_squared() < 0.0001
        && int(d, "attacker") != 0
    {
        let id = int(d, "attacker");
        let from = player_for_entity(game, id)
            .filter(|p| p != player)
            .map(|p| crate::zz_survivor::feet(&p))
            .or_else(|| {
                horde
                    .as_ref()
                    .and_then(|h| dict(h, "_by_entity").get(id))
                    .and_then(|v| as_obj(&v))
                    .map(|npc| crate::gs_npc_ai::npc::position(&npc))
            });
        if let Some(from) = from
            && from != Vector3::INF
        {
            dir = crate::zz_survivor::feet(player) - from;
            dir.y = 0.;
        }
    }
    let rules = horde.and_then(|h| obj(&h, "death_reactions")).or_else(|| {
        obj(game, "ragdoll_rules").and_then(|mut rules| as_obj(&rules.call("reactions", &[])))
    });
    reaction(game, rules, int(player, "entity_id"), damage, dir)
}

fn mob(horde: &mut Obj, victim: &StringName) {
    #[cfg(all(
        feature = "threat",
        feature = "brain",
        feature = "crowd",
        feature = "npc_director",
        feature = "senses"
    ))]
    {
        use crate::zz_horde_tick::ground;
        let size = ground::mob_size(horde);
        ground::mob(horde, (size as f64 * 0.8).round() as i64, victim);
    }
    #[cfg(not(all(
        feature = "threat",
        feature = "brain",
        feature = "crowd",
        feature = "npc_director",
        feature = "senses"
    )))]
    {
        let size = horde.call("_mob_size", &[]).to::<i64>();
        horde.call(
            "spawn_mob",
            vslice![(size as f64 * 0.8).round() as i64, victim],
        );
    }
}

pub(crate) fn forced(brain: &mut Obj, victim: &StringName) -> bool {
    static COMMON: Stock = Stock::new("zz_common_brain.gd", &["force_target", "_begin_alert"]);
    static PACK: Stock = Stock::new("zz_pack_brains.gd", &["force_target"]);
    if PACK.extends(brain) && PACK.own(brain) == 0 {
        if let Some(mut npc) = obj(brain, "npc") {
            brain.set("_forced", &victim.to_variant());
            brain.set("lure", &Vector3::INF.to_variant());
            npc.set("target_id", &victim.to_variant());
        }
        return true;
    }
    #[cfg(all(feature = "brain", feature = "crowd", feature = "threat"))]
    if COMMON.extends(brain) && COMMON.own(brain) == 0 {
        return super::brains_common::force_target(brain, victim);
    }
    false
}

fn bile_on(horde: &mut Obj, victim: &StringName, seconds: f64) {
    static HORDE: Stock = Stock::new(
        "zz_horde.gd",
        &["bile_on", "survivor_position", "_heeds_lures"],
    );
    if !HORDE.extends(horde) || HORDE.own(horde) & 1 != 0 {
        horde.call("bile_on", vslice![victim, seconds]);
        return;
    }
    let at = if HORDE.own(horde) & 2 != 0 {
        horde.call("survivor_position", vslice![victim]).to()
    } else {
        dict(horde, "_survivors")
            .get(victim)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .filter(|row| row.get("alive").is_some_and(|v| v.booleanize()))
            .and_then(|row| row.get("position"))
            .map_or(Vector3::INF, |v| v.to())
    };
    if at == Vector3::INF {
        return;
    }
    let Some(cfg) = obj(horde, "config") else {
        return;
    };
    let mut bile = dict(horde, "_bile");
    let fresh = !bile.contains_key(victim);
    let until = bile
        .get(victim)
        .map_or(0., |v| crate::game_frame::float(&v))
        .max(num(horde, "_time") + seconds);
    bile.set(victim, until);
    for npc in landing::near(horde, at, num(&cfg, "bile_radius")) {
        let (Some(def), Some(mut brain)) = (obj(&npc, "def"), obj(&npc, "brain")) else {
            continue;
        };
        let kind = def.get("id");
        let common = kind.to_string() == "common";
        if HORDE.own(horde) & 4 != 0 && !horde.call("_heeds_lures", vslice![kind]).booleanize() {
            continue;
        }
        if !forced(&mut brain, victim)
            && (common || horde.call("_heeds_lures", vslice![kind]).booleanize())
        {
            brain.call("force_target", vslice![victim]);
        }
        if common && let Some(mut body) = obj(&npc, "node") {
            if crate::zz_own::says_again(&body, &["set_flag"]) {
                body.call("set_flag", vslice![4i64, true]);
            } else {
                body.set("flags", &(int(&body, "flags") | 4).to_variant());
            }
        }
    }
    if fresh {
        mob(horde, victim);
    }
}

pub(crate) fn bile_survivor(game: &mut Obj, victim: &StringName, seconds: f64, owner: i64) {
    static GAME: Stock = Stock::new("zz_game.gd", &["bile_survivor", "player_by_id"]);
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        game.call("bile_survivor", vslice![victim, seconds, owner]);
        return;
    }
    let player = if GAME.own(game) & 2 != 0 {
        as_obj(&game.call("player_by_id", vslice![victim]))
    } else {
        player(game, &victim.to_variant())
    };
    let Some(mut player) = player.filter(crate::zz_survivor::is_alive) else {
        return;
    };
    let until = num(&player, "biled_until").max(now(game) + seconds);
    player.set("biled_until", &until.to_variant());
    player.set("biled", &true.to_variant());
    if let Some(mut horde) = obj(game, "horde") {
        bile_on(&mut horde, victim, seconds);
    }
    game.emit_signal("player_biled", vslice![victim, seconds]);
}

fn killed(game: &mut Obj, npc: &Obj, killer: StringName, damage: Option<Obj>) {
    let Some(def) = obj(npc, "def") else { return };
    let kind = def.get("id").to::<StringName>();
    let name = kind.to_string();
    let at = crate::gs_npc_ai::npc::position(npc);
    let head = damage.is_some_and(|damage| damage.get("hit_group").to_string() == "head");
    if let Some(mut player) = player(game, &killer.to_variant()) {
        let (count, points) = match name.as_str() {
            "common" => ("commons_killed", 1),
            "brute" => ("specials_killed", 25),
            _ => ("specials_killed", 5),
        };
        player.set(count, &(int(&player, count) + 1).to_variant());
        player.set("points", &(int(&player, "points") + points).to_variant());
        if let Some(mut progress) = obj(game, "progress") {
            super::progress::killed(&mut progress, &player.get("player_id"), &kind, head);
        }
    }
    if name == "bloater" {
        let meta = dict(&def, "meta");
        let value = |field: &str, fallback: f64| {
            meta.get(field)
                .map_or(fallback, |v| crate::game_frame::float(&v))
        };
        let reach = value("burst_radius", 3.6);
        for victim in super::hazards::survivors_within(game, at, reach, 2.)
            .iter_shared()
            .filter_map(|v| as_obj(&v))
        {
            bile_survivor(
                game,
                &victim.get("player_id").to(),
                value("bile_seconds", 15.),
                0,
            );
        }
        if let Some(mut horde) = obj(game, "horde") {
            landing::blast(&mut horde, at, reach);
        }
        game.emit_signal("exploded", vslice![at, reach, StringName::from("bile")]);
    } else if name == "spitter"
        && let Some(mut hazards) = obj(game, "hazards")
    {
        landing::add(&mut hazards, "acid".into(), at, 1.6, 4., 3., 0, 0.);
    }
    if let Some(mut drops) = obj(game, "drops") {
        super::loot::on_kill(&mut drops, &kind, at);
    }
    if let Some(mut boxes) = obj(game, "boxes")
        && obj(game, "config").is_some_and(|c| flag(&c, "boxes_enabled"))
    {
        super::loot::maybe_drop(&mut boxes, &kind, at);
    }
    game.emit_signal("zombie_killed", vslice![kind, killer, head]);
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func(gd_self)]
    fn connect_zombie_deaths(this: Gd<Self>, game: Obj, mut horde: Obj) {
        horde.connect(
            "zombie_died",
            &this.callable("zombie_died").bindv(&varray![game]),
        );
    }

    #[func]
    fn zombie_died(&self, npc: Obj, killer: StringName, damage: Option<Obj>, mut game: Obj) {
        killed(&mut game, &npc, killer, damage);
    }

    #[func]
    fn player_reaction(&self, mut game: Obj, player: Obj, damage: Option<Obj>) -> Variant {
        player_reaction(&mut game, &player, damage.as_ref())
    }

    #[func]
    pub(crate) fn zombie_reaction(horde: Obj, npc: Obj, damage: Option<Obj>) -> Variant {
        let dir = damage
            .as_ref()
            .map_or(Vector3::ZERO, |d| d.get("direction").to());
        let game = obj(&horde, "game").unwrap_or_else(|| horde.clone());
        reaction(
            &game,
            obj(&horde, "death_reactions"),
            int(&npc, "seed"),
            damage.as_ref(),
            dir,
        )
    }

    #[func]
    fn bile_survivor(&self, mut game: Obj, victim: StringName, seconds: f64, owner: i64) {
        bile_survivor(&mut game, &victim, seconds, owner);
    }

    #[func]
    fn bile_on(mut horde: Obj, victim: StringName, seconds: f64) {
        bile_on(&mut horde, &victim, seconds);
    }

    #[func]
    fn blast(mut horde: Obj, at: Vector3, radius: f64) {
        landing::blast(&mut horde, at, radius);
    }
}
