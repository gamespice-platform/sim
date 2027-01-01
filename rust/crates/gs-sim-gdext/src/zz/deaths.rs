//! Damage reactions and the synchronous aftermath of a zombie's death.
use crate::any_dict::AnySet as _;
use super::hazards::landing;
use crate::gs_player::death;
use crate::{
    game_frame::{num, obj},
    stock::Stock,
    zz_asks::{constant, dict, list, now, player, player_for_entity},
    zz_tick::{GSSimZzTick, Obj, as_obj, flag, int},
};
use godot::prelude::*;

pub(crate) fn weapon(game: &Obj, id: &Variant) -> Option<Obj> {
    if id.to_string().is_empty() {
        return None;
    }
    let mut table = as_obj(&constant(game, "ZzWeapons")?)?;
    let mut defs = dict(&table, "_by_id");
    if defs.is_empty() {
        table.call("all_defs", &[]);
        defs = dict(&table, "_by_id");
    }
    as_obj(&defs.get(id)?)
}

fn reaction(
    game: &Obj,
    reactions: Option<Obj>,
    subject: i64,
    damage: Option<&Obj>,
    direction: Vector3,
) -> Variant {
    let amount = damage.map_or(0., |d| num(d, "amount"));
    let head = damage.is_some_and(|d| d.get("hit_group").to_string() == "head");
    let def = damage.and_then(|d| weapon(game, &d.get("weapon_id")));
    let Some(death) = death::decide(
        crate::zz_tick::global("GSPlayerDeath"),
        reactions,
        head,
        amount,
        direction,
        subject,
        int(game, "_tick"),
        def.as_ref(),
    ) else {
        return Variant::nil();
    };
    death.to_variant()
}

pub(super) fn player_reaction(game: &mut Obj, player: &Obj, damage: Option<&Obj>) -> Variant {
    static GAME: Stock = Stock::new("zz_game.gd", &["decide_death"]);
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game.call(
            "decide_death",
            vslice![*player, damage.map(ToGodot::to_variant).unwrap_or_default()],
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
    let rules = horde
        .and_then(|h| obj(&h, "death_reactions"))
        .or_else(|| death::reactions(game));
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
            vslice![(size as f64 * 0.8).round() as i64, *victim],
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
        horde.call("bile_on", vslice![*victim, seconds]);
        return;
    }
    let at = if HORDE.own(horde) & 2 != 0 {
        horde.call("survivor_position", vslice![*victim]).to()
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
        if !landing::heeds(horde, &kind) {
            continue;
        }
        if !forced(&mut brain, victim) {
            brain.call("force_target", vslice![*victim]);
        }
        if common && let Some(mut body) = obj(&npc, "node") {
            if crate::zz_own::says_again(&body, &["set_flag"]) {
                body.call("set_flag", vslice![4i64, true]);
            } else {
                let flags = (int(&body, "flags") | 4).to_variant();
                body.set("flags", &flags);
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
        game.call("bile_survivor", vslice![*victim, seconds, owner]);
        return;
    }
    let player = if GAME.own(game) & 2 != 0 {
        as_obj(&game.call("player_by_id", vslice![*victim]))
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
    game.emit_signal("player_biled", vslice![*victim, seconds]);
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
        let raised = (int(&player, count) + 1).to_variant();
        player.set(count, &raised);
        let points_now = (int(&player, "points") + points).to_variant();
        player.set("points", &points_now);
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
            &this.callable("zombie_died").bindv(&varray![&game]),
        );
    }

    #[func]
    fn zombie_died(&self, npc: Obj, killer: StringName, damage: Option<Obj>, mut game: Obj) {
        killed(&mut game, &npc, killer, damage);
    }

    #[func]
    fn player_reaction(&self, mut game: Obj, player: Obj, damage: Option<Obj>) -> Variant {
        let _entered = crate::stock::entered(&game, "decide_death");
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
        let _entered = crate::stock::entered(&game, "bile_survivor");
        bile_survivor(&mut game, &victim, seconds, owner);
    }

    #[func]
    fn bile_on(mut horde: Obj, victim: StringName, seconds: f64) {
        let _entered = crate::stock::entered(&horde, "bile_on");
        bile_on(&mut horde, &victim, seconds);
    }

    #[func]
    fn blast(mut horde: Obj, at: Vector3, radius: f64) {
        let _entered = crate::stock::entered(&horde, "blast");
        landing::blast(&mut horde, at, radius);
    }
}
