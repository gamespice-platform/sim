//! A weapon hit announces dealt health and armour and credits players on the scoreboard.
use super::{GSSimFcWho, player_of};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new("fc_game_combat.gd", &["_on_damage_applied"]);
static DAMAGE: Stock = Stock::new("gs_damage.gd", &["is_headshot", "refuse", "scale_by"]);
static MATCH: Stock = Stock::new("gs_match.gd", &["report_damage"]);

#[godot_api(secondary)]
impl GSSimFcWho {
    #[func]
    fn damage_team(&self, entity: i64, mut game: Obj) -> i64 {
        player_of(&mut game, entity).map_or(0, |who| who.get("team").to())
    }

    #[func]
    fn drop_position(&self, entity: i64, mut game: Obj) -> Variant {
        player_of(&mut game, entity).map_or_else(Variant::nil, |who| who.get("global_position"))
    }

    #[func]
    fn damage_applied(&self, damage: Obj, mut game: Obj) {
        if GAME.own(&game) != 0 {
            game.call("_on_damage_applied", vslice![damage]);
        } else {
            Self::damage_stock(game, damage);
        }
    }

    #[func]
    fn damage_stock(mut game: Obj, mut damage: Obj) {
        let attacker = damage.get("attacker").to::<i64>();
        let victim = damage.get("victim").to::<i64>();
        let health = num(&damage, "health_lost");
        let taken = health + num(&damage, "armour_absorbed");
        if game.get("is_authority").booleanize()
            && attacker != 0
            && attacker != victim
            && player_of(&mut game, attacker).is_some()
            && taken > 0.0
        {
            let mut at = damage.get("point").to::<Vector3>();
            if at == Vector3::ZERO
                && let Some(body) = player_of(&mut game, victim)
                && let Some(state) =
                    obj(&body, "controller").and_then(|controller| obj(&controller, "state"))
            {
                at = state.get("position").to::<Vector3>() + Vector3::UP * 1.3;
            }
            let head = if !DAMAGE.extends(&damage) || DAMAGE.own(&damage) != 0 {
                damage.call("is_headshot", &[]).booleanize()
            } else {
                damage.get("hit_group").to::<StringName>() == "head"
            };
            game.emit_signal(
                "hit_confirmed",
                vslice![attacker, victim, taken, at, head, damage.get("lethal")],
            );
        }
        if player_of(&mut game, victim).is_none() {
            return;
        }
        let dealer = if player_of(&mut game, attacker).is_some() {
            GString::from(&attacker.to_string())
        } else {
            GString::new()
        };
        let target = GString::from(&victim.to_string());
        let Some(mut contest) = obj(&game, "match_node") else {
            return;
        };
        if !MATCH.extends(&contest) || MATCH.own(&contest) != 0 {
            contest.call("report_damage", vslice![dealer, target, health]);
        } else if let Some(mut board) = obj(&contest, "scoreboard") {
            #[cfg(feature = "match_state")]
            crate::match_state::damage::note(&mut board, &dealer, &target, health);
            #[cfg(not(feature = "match_state"))]
            board.call("note_damage", vslice![dealer, target, health]);
        }
    }

    #[func]
    fn effect_damage(
        &self,
        entity: i64,
        amount: f64,
        kind: StringName,
        source: i64,
        mut layer: Obj,
    ) {
        static EFFECTS: Stock = Stock::new("fc_effects.gd", &["_on_damaged", "_on_healed"]);
        if EFFECTS.own(&layer) & 1 != 0 {
            layer.call("_on_damaged", vslice![entity, amount, kind, source]);
        } else {
            Self::damage_effect_stock(layer, entity, amount, kind, source);
        }
    }

    #[func]
    fn damage_effect_stock(layer: Obj, entity: i64, amount: f64, kind: StringName, source: i64) {
        let Some(mut game) = obj(&layer, "game") else {
            return;
        };
        let Some(mut combat) = obj(&game, "combat") else {
            return;
        };
        let Some(mut health) = health(&mut combat, entity) else {
            return;
        };
        let mut damage_type = crate::gs_combat::direct::kind(&mut combat, kind.clone());
        if damage_type.is_nil() {
            let Ok(mut class) = godot::tools::try_load::<godot::classes::Script>(
                "res://addons/gs_combat/core/gs_damage_type.gd",
            ) else {
                return;
            };
            let Ok(mut created) = class.call("new", &[]).try_to::<Obj>() else {
                return;
            };
            created.set("id", &kind.to_variant());
            damage_type = created.to_variant();
        }
        let Some(mut damage) = crate::gs_combat::direct::make(source, entity, amount, damage_type)
        else {
            return;
        };
        static GAME: Stock = Stock::new("fc_game.gd", &["current_tick"]);
        let tick = if GAME.own(&game) != 0 {
            game.call("current_tick", &[])
        } else {
            game.get("_tick")
        };
        damage.set("tick", &tick);
        crate::gs_combat::resolve::bullets::health_hit(&mut health, &mut damage, entity);
        if damage.get("lethal").booleanize() {
            combat.emit_signal("entity_killed", vslice![entity, damage]);
        }
    }

    #[func]
    fn effect_heal(&self, entity: i64, amount: f64, overheal: bool, source: i64, mut layer: Obj) {
        static EFFECTS: Stock = Stock::new("fc_effects.gd", &["_on_healed"]);
        if EFFECTS.own(&layer) != 0 {
            layer.call("_on_healed", vslice![entity, amount, overheal, source]);
        } else {
            Self::heal_effect_stock(layer, entity, amount, overheal);
        }
    }

    #[func]
    fn heal_effect_stock(layer: Obj, entity: i64, amount: f64, overheal: bool) {
        let Some(mut combat) = obj(&layer, "game").and_then(|game| obj(&game, "combat")) else {
            return;
        };
        let Some(mut health) = health(&mut combat, entity) else {
            return;
        };
        crate::gs_combat::healths::heal(&mut health, amount, 0);
        if overheal && let Some(mut manager) = obj(&layer, "manager") {
            static MANAGER: Stock = Stock::new("gs_effect_manager.gd", &["grant_temp"]);
            if !MANAGER.extends(&manager) || MANAGER.own(&manager) != 0 {
                manager.call("grant_temp", vslice![entity, amount]);
                return;
            }
            let mut amounts = manager.get("_temp").to::<VarDictionary>();
            let previous = amounts
                .get(entity)
                .map_or(0.0, |v| crate::game_frame::float(&v));
            amounts.set(entity, previous + amount.max(0.0));
            manager
                .get("_temp_at")
                .to::<VarDictionary>()
                .set(entity, &manager.get("_tick"));
        }
    }

    #[func]
    fn adjust_damage(&self, damage: Option<Obj>, mut effects: Obj) {
        static EFFECTS: Stock = Stock::new("fc_effects.gd", &["adjust_damage"]);
        if EFFECTS.own(&effects) != 0 {
            effects.call("adjust_damage", vslice![damage]);
        } else {
            Self::adjust_stock(effects, damage);
        }
    }

    #[func]
    fn adjust_stock(effects: Obj, damage: Option<Obj>) {
        let (Some(mut damage), Some(mut manager), Some(mut game)) =
            (damage, obj(&effects, "manager"), obj(&effects, "game"))
        else {
            return;
        };
        let mut context = damage.get("context").to::<VarDictionary>();
        if context
            .get(&StringName::from("arena_admin_kill"))
            .is_some_and(|v| v.booleanize())
        {
            return;
        }
        let attacker = damage.get("attacker").to::<i64>();
        let victim = damage.get("victim").to::<i64>();
        let tick = damage.get("tick").to::<i64>();
        if !harm(&mut game, victim) {
            refuse(&mut damage, "loading");
            return;
        }
        if obj(&game, "match_node").is_some_and(|contest| contest.get("state").to::<i64>() == 1) {
            refuse(&mut damage, "warmup");
            return;
        }
        if state(&mut manager, victim, 1, "is_invulnerable", "_invulnerable").booleanize() {
            refuse(&mut damage, "invulnerable");
            return;
        }
        if protected(&game, attacker, victim, tick) {
            refuse(&mut damage, "spawn protection");
            return;
        }
        let dealt = state(
            &mut manager,
            attacker,
            2,
            "damage_dealt_scale",
            "_damage_dealt",
        );
        let taken = state(
            &mut manager,
            victim,
            4,
            "damage_taken_scale",
            "_damage_taken",
        );
        let scale = dealt.try_to_relaxed::<f64>().unwrap_or(1.0) * taken.try_to_relaxed::<f64>().unwrap_or(1.0);
        if (scale - 1.0).abs() < 0.00001 {
            return;
        }
        if !DAMAGE.extends(&damage) || DAMAGE.own(&damage) & 4 != 0 {
            damage.call("scale_by", vslice![scale, "effects"]);
            return;
        }
        let amount = num(&damage, "amount") * scale;
        damage.set("amount", &amount.to_variant());
        let mut scales = context
            .get("scales")
            .and_then(|v| v.try_to::<VarArray>().ok())
            .unwrap_or_default();
        scales.push(&format!("effects x{scale:.3}").to_variant());
        context.set("scales", &scales);
    }
}

fn refuse(damage: &mut Obj, why: &str) {
    if !DAMAGE.extends(damage) || DAMAGE.own(damage) & 2 != 0 {
        damage.call("refuse", vslice![why]);
    } else {
        damage.set("refused", &true.to_variant());
        damage.set("refusal", &why.to_variant());
        damage.set("amount", &0.0f64.to_variant());
    }
}

pub(crate) fn harm(game: &mut Obj, victim: i64) -> bool {
    static HARM: Stock = Stock::new("fc_game.gd", &["can_be_harmed"]);
    static ROSTER: Stock = Stock::new("gs_game_roster.gd", &["is_loading"]);
    if HARM.own(game) != 0 {
        return game.call("can_be_harmed", vslice![victim]).booleanize();
    }
    let loading = game.get("loading_fn").to::<Callable>();
    if !loading.is_valid() {
        return true;
    }
    if loading.method_name() == Some("is_loading".into())
        && let Some(roster) = loading.object()
        && ROSTER.extends(&roster)
        && ROSTER.own(&roster) == 0
    {
        return !roster
            .get("_loading")
            .to::<VarDictionary>()
            .contains_key(victim);
    }
    !loading.call(vslice![victim]).booleanize()
}

pub(crate) fn scales(manager: &mut Obj, id: i64) -> (f64, f64, bool) {
    let dealt = state(manager, id, 2, "damage_dealt_scale", "_damage_dealt")
        .try_to_relaxed()
        .unwrap_or(1.);
    let taken = state(manager, id, 4, "damage_taken_scale", "_damage_taken")
        .try_to_relaxed()
        .unwrap_or(1.);
    let invulnerable = state(manager, id, 1, "is_invulnerable", "_invulnerable").booleanize();
    (dealt, taken, invulnerable)
}

fn state(manager: &mut Obj, entity: i64, bit: u32, method: &str, field: &str) -> Variant {
    const METHODS: &[&str] = &[
        "is_invulnerable",
        "damage_dealt_scale",
        "damage_taken_scale",
    ];
    static MANAGER: Stock = Stock::new("gs_effect_manager.gd", METHODS);
    static STATE: Stock = Stock::new("gs_effect_state.gd", METHODS);
    if !MANAGER.extends(manager) || MANAGER.own(manager) & bit != 0 {
        return manager.call(method, vslice![entity]);
    }
    let Some(mut state) = manager
        .get("_states")
        .to::<VarDictionary>()
        .get(entity)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return Variant::nil();
    };
    if !STATE.extends(&state) || STATE.own(&state) & bit != 0 {
        return state.call(method, &[]);
    }
    state.get(field)
}

fn protected(game: &Obj, attacker: i64, victim: i64, tick: i64) -> bool {
    static STACK: Stock = Stock::new("fc_player_stack.gd", &["blocks_damage"]);
    static LEDGER: Stock = Stock::new("gs_spawn_protection.gd", &["blocks", "is_protected"]);
    let Some(mut stack) = obj(game, "player_stack") else {
        return false;
    };
    let dealer = GString::from(&attacker.to_string());
    let target = GString::from(&victim.to_string());
    if !STACK.extends(&stack) || STACK.own(&stack) != 0 {
        return stack
            .call(
                "blocks_damage",
                vslice![dealer, target, tick, attacker == 0],
            )
            .booleanize();
    }
    let Some(mut ledger) = obj(&stack, "spawns").and_then(|spawns| obj(&spawns, "protection"))
    else {
        return false;
    };
    if !LEDGER.extends(&ledger) || LEDGER.own(&ledger) != 0 {
        return ledger
            .call("blocks", vslice![dealer, target, tick, attacker == 0])
            .booleanize();
    }
    if attacker == victim {
        return false;
    }
    let until = ledger.get("_until").to::<VarDictionary>();
    if until.get(&target).is_none_or(|end| tick >= end.to::<i64>()) {
        return false;
    }
    attacker != 0
        || !obj(&ledger, "rules")
            .is_some_and(|rules| rules.get("world_damage_ignores_protection").booleanize())
}

fn health(combat: &mut Obj, entity: i64) -> Option<Obj> {
    static COMBAT: Stock = Stock::new("gs_combat_base.gd", &["health_of"]);
    if !COMBAT.extends(combat) || COMBAT.own(combat) != 0 {
        return combat.call("health_of", vslice![entity]).try_to().ok();
    }
    combat
        .get("_healths")
        .to::<VarDictionary>()
        .get(entity)?
        .try_to()
        .ok()
}
