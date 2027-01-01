//! A lethal damage event, including the unlag timestamp, match entry, medals and rewards.
use super::{GSSimFcWho, living, player_of};
mod delay;
mod reaction;
use crate::fc_tick::{awards::GSSimFcMedals, player_row::GSSimFcPlayerRow};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "fc_game_combat.gd",
    &[
        "_on_entity_killed",
        "_sync_award_config",
        "_kill_facts",
        "_reward_kill",
        "decide_death",
        "_reward_streak",
    ],
);
static PLAYER: Stock = Stock::new("fc_player_build.gd", &["make_dead"]);
static MEDALS: Stock = Stock::inner(
    "res://game/fc_awards.gd",
    "MedalBook",
    &["note_death", "judge"],
);
static DAMAGE: Stock = Stock::new("gs_damage.gd", &["is_headshot"]);

fn head(damage: &mut Obj) -> bool {
    if DAMAGE.own(damage) != 0 {
        damage.call("is_headshot", &[]).booleanize()
    } else {
        damage.get("hit_group").to::<StringName>() == "head"
    }
}

fn position(player: &Obj) -> Vector3 {
    obj(player, "controller")
        .and_then(|controller| obj(&controller, "state"))
        .map_or(Vector3::ZERO, |state| state.get("position").to())
}

fn marker(game: &Obj, medals: &Array<i64>) -> i64 {
    let mut total =
        obj(game, "config").map_or(0, |config| config.get("award_kill_points").to::<i64>());
    let table = game.get("_medal_points").to::<VarDictionary>();
    for id in medals.iter_shared() {
        if let Some(row) = table.get(id)
            && let Some(points) = crate::any_dict::element(&row).get("points")
        {
            total += points.to::<i64>();
        }
    }
    total
}

fn judge(game: &mut Obj, damage: &Obj, victim: &Obj, entry: &Obj, valid: bool) -> Array<i64> {
    let Some(mut book) = obj(game, "medals") else {
        return Array::new();
    };
    let native = GSSimFcMedals::new_gd();
    if !valid {
        let id = victim.get("player_id").to::<i64>();
        if MEDALS.own(&book) & 1 != 0 {
            book.call("note_death", vslice![id]);
        } else {
            native.bind().note_death(book, id);
        }
        return Array::new();
    }
    let hooks = GAME.own(game);
    if hooks & 2 != 0 {
        game.call("_sync_award_config", &[]);
    } else {
        GSSimFcWho::sync_awards(game.clone());
    }
    let facts = if hooks & 4 != 0 {
        game.call("_kill_facts", vslice![*damage, *victim, *entry])
            .try_to()
            .ok()
    } else {
        GSSimFcWho::kill_facts(game.clone(), damage.clone(), victim.clone(), entry.clone())
    };
    let Some(facts) = facts else {
        return Array::new();
    };
    if MEDALS.own(&book) & 2 != 0 {
        return book.call("judge", vslice![facts]).to();
    }
    let tags = varray![
        &StringName::from("melee"),
        &StringName::from("thrown"),
        &StringName::from("explosive"),
        &StringName::from("scoped")
    ];
    native.bind().judge(book, facts, tags)
}

#[godot_api(secondary)]
impl GSSimFcWho {
    #[func]
    fn damaged(&self, _damage: Obj, mut player: Obj) {
        player.set("_told_of_damage", &true.to_variant());
        if living(&mut player)
            && let Some(mut figure) = obj(&player, "figure")
        {
            #[cfg(feature = "figure")]
            crate::figure_strike::flinch(&mut figure);
            #[cfg(not(feature = "figure"))]
            figure.call("flinch", &[]);
        }
    }

    #[func]
    fn died(&self, damage: Obj, mut player: Obj) {
        if let Ok(before) = player.get("before_death").try_to::<Callable>()
            && before.is_valid()
        {
            before.call(&[]);
        }
        if !PLAYER.extends(&player) || PLAYER.own(&player) != 0 {
            player.call("make_dead", &[]);
        } else {
            Self::make_dead(player.clone());
        }
        player.emit_signal("died", vslice![damage]);
    }

    #[func]
    fn drop_for_death(&self, mut game: Obj, mut player: Obj) {
        super::super::drop_input::death::drop_gear(&mut game, &mut player);
    }

    /// Drops the flag [param player] carries, when the rules let them.
    #[func]
    fn drop_flag(&self, carry: Obj, game: Obj, id: i64, player: Obj) -> bool {
        super::super::flags::try_drop(&carry, &game, id, &player)
    }

    /// Whether [param player] holds a grenade with its pin pulled.
    #[func]
    fn pin_held(&self, player: Obj) -> bool {
        super::super::drop_input::pin_held(&player)
    }

    #[func]
    fn rewind_owner(&self, owner: i64, mut game: Obj) {
        game.set("_unlag_shooter", &owner.to_variant());
    }

    #[func]
    fn entity_killed(&self, entity: i64, damage: Obj, mut game: Obj) {
        if GAME.own(&game) & 1 != 0 {
            game.call("_on_entity_killed", vslice![entity, damage]);
        } else {
            Self::kill_stock(game, entity, damage);
        }
    }

    #[func]
    fn kill_stock(mut game: Obj, entity: i64, mut damage: Obj) {
        let Some(mut victim) = player_of(&mut game, entity) else {
            game.emit_signal("non_player_killed", vslice![entity, damage]);
            return;
        };
        if !PLAYER.extends(&victim) || PLAYER.own(&victim) != 0 {
            victim.call("make_dead", &[]);
        } else {
            Self::make_dead(victim.clone());
        }
        let tick = game.get("_tick").to::<i64>();
        let fired = game.get("_unlag_fired_tick").to::<i64>();
        let death = if !game.get("_resolving_shot").is_nil() && fired >= 0 {
            fired
        } else {
            tick
        };
        let mut died = game.get("_died_tick").to::<VarDictionary>();
        died.set(entity, death);
        let attacker = damage.get("attacker").to::<i64>();
        let dealer = if attacker == 0 {
            GString::new()
        } else {
            GString::from(&attacker.to_string())
        };
        let target = GString::from(&entity.to_string());
        let mut cause = damage.get("weapon_id").to::<StringName>();
        if cause.is_empty()
            && let Some(kind) = obj(&damage, "type")
        {
            cause = kind.get("id").to();
        }
        let headshot = head(&mut damage);
        let Some(mut contest) = obj(&game, "match_node") else {
            return;
        };
        #[cfg(feature = "rank")]
        let report =
            crate::match_tick::score::report(&mut contest, dealer, target, cause, tick, headshot);
        #[cfg(not(feature = "rank"))]
        let report = contest.call(
            "report_kill",
            vslice![dealer, target, cause, tick, headshot],
        );
        let Ok(mut entry) = report.try_to::<Obj>() else {
            return;
        };
        let authority = game.get("is_authority").booleanize();
        if authority {
            delay::queue(&mut game, entity);
        }
        let critical = damage.get("critical");
        entry.set_meta("critical", &critical);
        if authority {
            let fall = if GAME.own(&game) & 16 != 0 {
                game.call("decide_death", vslice![entity, damage])
            } else {
                reaction::decide(&mut game, entity, &victim, &damage, headshot).to_variant()
            };
            entry.set_meta("death", &fall);
        }
        let credit = authority && attacker != 0 && attacker != entity;
        let valid = credit && player_of(&mut game, attacker).is_some();
        let medals = if authority {
            judge(&mut game, &damage, &victim, &entry, valid)
        } else {
            Array::new()
        };
        let mut streaks = game.get("streaks").to::<VarDictionary>();
        streaks.set(entity, 0i64);
        if credit {
            let streak = streaks.get(attacker).map_or(0, |value| value.to::<i64>()) + 1;
            streaks.set(attacker, streak);
            if let Some(reward) = game.get("streak_rewards").to::<VarDictionary>().get(streak) {
                if GAME.own(&game) & 32 != 0 {
                    game.call(
                        "_reward_streak",
                        vslice![attacker, streak, reward.stringify()],
                    );
                } else {
                    Self::reward_streak(game.clone(), attacker, streak, reward.stringify());
                }
            }
            if GAME.own(&game) & 8 != 0 {
                game.call("_reward_kill", vslice![attacker, headshot]);
            } else {
                Self::reward_kill(game.clone(), attacker, headshot);
            }
        }
        if authority
            && attacker != 0
            && obj(&game, "mode")
                .is_some_and(|mode| !mode.get("gun_game").to::<PackedStringArray>().is_empty())
            && let Some(mut killer) = player_of(&mut game, attacker)
            && killer != victim
        {
            #[cfg(feature = "weapon")]
            crate::fc_tick::kit::arm::gun_game(&mut game, &damage, &mut killer);
            #[cfg(not(feature = "weapon"))]
            {
                game.call("_on_picked_up_level_kill", vslice![damage, killer]);
                game.call("arm_for_mode", vslice![killer]);
                game.call("_demote_for_melee", vslice![damage, killer]);
            }
        }
        if authority && let Some(mut drops) = obj(&game, "drops") {
            crate::fc_tick::drops::on_kill(
                &mut drops,
                position(&victim),
                critical.booleanize(),
                tick,
                entity.wrapping_mul(7919).wrapping_add(tick),
            );
        }
        game.emit_signal("player_killed", vslice![entry]);
        if valid && player_of(&mut game, attacker).is_some() {
            let points = marker(&game, &medals);
            let streak = streaks.get(attacker).map_or(0, |value| value.to::<i64>());
            game.emit_signal(
                "medals_awarded",
                vslice![attacker, entity, medals, points, streak],
            );
        }
    }

    #[func]
    fn respawn_delay(mut game: Obj, entity: i64, warmup: bool) {
        delay::apply(&mut game, entity, warmup);
    }

    #[func]
    fn decide_death(mut game: Obj, entity: i64, mut damage: Obj) -> Option<Obj> {
        let victim = player_of(&mut game, entity)?;
        let headshot = head(&mut damage);
        reaction::decide(&mut game, entity, &victim, &damage, headshot)
    }

    #[func]
    fn make_dead(player: Obj) {
        if let Some(mut arsenal) = obj(&player, "arsenal") {
            arsenal.set("disabled", &true.to_variant());
        }
        if let Some(mut health) = obj(&player, "health") {
            health.set("alive", &false.to_variant());
        }
        if let Ok(row) = player.get("state_row").try_to::<Gd<GSSimFcPlayerRow>>() {
            GSSimFcPlayerRow::push_vitals(row);
        }
        if let Some(mut boxes) = obj(&player, "hitboxes") {
            boxes.set("enabled", &false.to_variant());
        }
        if let Ok(mut world) = player
            .get("hull_world")
            .try_to::<Gd<crate::hulls::GSSimHullWorld>>()
        {
            world
                .bind_mut()
                .set_alive(player.get("hull_slot").to(), false);
        }
    }

    #[func]
    fn sync_awards(game: Obj) {
        let (Some(mut book), Some(config)) = (obj(&game, "medals"), obj(&game, "config")) else {
            return;
        };
        for key in [
            "multi_window_sec",
            "shutdown_at",
            "point_blank_m",
            "long_shot_m",
            "nemesis_at",
        ] {
            book.set(key, &config.get(format!("award_{key}").as_str()));
        }
    }

    #[func]
    fn kill_facts(mut game: Obj, mut damage: Obj, victim: Obj, entry: Obj) -> Option<Obj> {
        let attacker = damage.get("attacker").to::<i64>();
        let killer = player_of(&mut game, attacker)?;
        let mut facts = obj(&game, "_kill_facts_type")?
            .call("new", &[])
            .try_to::<Obj>()
            .ok()?;
        let victim_id = victim.get("player_id");
        let streaks = game.get("streaks").to::<VarDictionary>();
        facts.set("killer", &attacker.to_variant());
        facts.set("victim", &victim_id);
        facts.set("tick", &game.get("_tick"));
        facts.set("tick_rate", &game.get("tick_rate"));
        facts.set("headshot", &head(&mut damage).to_variant());
        facts.set(
            "victim_streak",
            &streaks.get(&victim_id).unwrap_or_else(|| 0i64.to_variant()),
        );
        facts.set("team_kill", &entry.get("team_kill"));
        facts.set(
            "distance",
            &position(&killer)
                .distance_to(position(&victim))
                .to_variant(),
        );
        facts.set("aiming", &killer.get("aiming"));
        let id = damage.get("weapon_id").to::<StringName>();
        if id.is_empty() {
            facts.set("tags", &game.get("_thrown_tags"));
        } else if let Some(def) = obj(&killer, "arsenal")
            .and_then(|arsenal| crate::gs_weapon::inventory::definition(&arsenal, &id))
        {
            facts.set("tags", &def.get("tags"));
        }
        Some(facts)
    }

    #[func]
    fn reward_streak(mut game: Obj, id: i64, streak: i64, reward: GString) {
        let Some(mut player) = player_of(&mut game, id) else {
            return;
        };
        if !living(&mut player) {
            return;
        }
        match reward.to_string().as_str() {
            "heal" => {
                if let Some(mut health) = obj(&player, "health") {
                    let max = num(&health, "max_health");
                    crate::gs_combat::healths::heal(&mut health, max, 0);
                }
            }
            "armour" => {
                if let Some(mut health) = obj(&player, "health") {
                    let max = num(&health, "max_armour");
                    crate::gs_combat::healths::armour(&mut health, max);
                }
            }
            "haste" | "empowered" => {
                if let Some(mut effects) = obj(&game, "effects") {
                    let effect = if reward == "haste" {
                        "arena_haste"
                    } else {
                        "arena_empowered"
                    };
                    crate::effects::apply::reward(&mut effects, effect, id);
                }
            }
            _ => return,
        }
        game.emit_signal("streak_reward", vslice![id, streak, reward]);
    }

    #[func]
    fn reward_kill(mut game: Obj, id: i64, headshot: bool) {
        let Some(mut killer) = player_of(&mut game, id).filter(|p| p.is_instance_valid()) else {
            return;
        };
        if !living(&mut killer) {
            return;
        }
        let (Some(mut health), Some(config)) = (obj(&killer, "health"), obj(&game, "config"))
        else {
            return;
        };
        let heal = num(&config, "headshot_heal");
        if headshot && heal > 0.0 {
            let limit = num(&config, "max_health_cap");
            let cap = if limit > 0.0 { limit } else { 1.0e9 };
            let was = health.get("overheal_cap");
            let limit = cap.max(num(&health, "max_health"));
            health.set("overheal_cap", &limit.to_variant());
            crate::gs_combat::healths::heal(&mut health, heal, id);
            health.set("overheal_cap", &was);
        }
        let amount = num(&config, "kill_reward_heal");
        if amount > 0.0 {
            crate::gs_combat::healths::heal(&mut health, amount, id);
        }
        let armour = num(&config, "kill_reward_armour");
        if armour > 0.0 {
            crate::gs_combat::healths::armour(&mut health, armour);
        }
        if let Some(mut effects) = obj(&game, "effects") {
            for (key, effect) in [
                ("kill_reward_haste", "arena_haste"),
                ("kill_reward_empowered", "arena_empowered"),
            ] {
                if config.get(key).booleanize() {
                    crate::effects::apply::reward(&mut effects, effect, id);
                }
            }
        }
    }
}
