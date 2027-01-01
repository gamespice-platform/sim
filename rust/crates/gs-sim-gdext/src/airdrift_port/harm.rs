//! `GSSimAirdriftHarm`: what gs-combat's resolver asks and tells on every hit and shot in Airdrift, connected by
//! `airdrift_combat.gd` and `airdrift_effects.gd` with themselves as the last argument.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::damage_gates::{protected, refuse};
use crate::stock::Stock;

type Obj = Gd<Object>;

const HEAD: &str = "head";

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimAirdriftHarm {}

fn child(of: &Obj, name: &str) -> Option<Obj> {
    of.get(name).try_to().ok()
}

fn whole(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to_relaxed().unwrap_or_default()
}

fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}

/// The stats feed of a game that keeps progress.
#[cfg(feature = "rank")]
fn feed(progress: &Obj) -> Option<Gd<crate::stat_feed::GSSimStatFeed>> {
    child(progress, "feed")?.get("native").try_to().ok()
}

#[godot_api]
impl GSSimAirdriftHarm {
    /// `GSDamageResolver.adjust`: refuses a hit on somebody inside their spawn window. gs-spawn's ledger answers about the
    /// pair, so somebody protected still takes their own rocket and a fall into a pit.
    #[func]
    fn adjust(damage: Option<Obj>, combat: Obj) {
        static STACK: Stock = Stock::new("airdrift_player_stack.gd", &["blocks_damage"]);
        crate::calls::hit("GSSimAirdriftHarm.adjust");
        let (Some(mut damage), Some(mut stack)) = (
            damage,
            child(&combat, "game").and_then(|game| child(&game, "player_stack")),
        ) else {
            return;
        };
        let attacker = whole(&damage, "attacker");
        let by = GString::from(&attacker.to_string());
        let to = GString::from(&whole(&damage, "victim").to_string());
        let tick = whole(&damage, "tick");
        if protected(&mut stack, &STACK, &by, &to, tick, attacker == 0) {
            refuse(&mut damage, "spawn protection");
        }
    }

    /// gs-combat's applied damage, filed by body zone and told as `hit_landed` for the player who fired.
    #[func]
    fn damage_applied(damage: Obj, mut combat: Obj) {
        crate::calls::hit("GSSimAirdriftHarm.damage_applied");
        let Some(game) = child(&combat, "game") else {
            return;
        };
        let lost: f64 = damage
            .get("health_lost")
            .try_to_relaxed()
            .unwrap_or_default();
        let (attacker, victim) = (whole(&damage, "attacker"), whole(&damage, "victim"));
        if !flag(&game, "authoritative")
            || flag(&damage, "refused")
            || lost <= 0.0
            || attacker == 0
            || attacker == victim
        {
            return;
        }
        let Some(mut entities) = child(&game, "entities") else {
            return;
        };
        let by = crate::gs_entity::key_for_id(&mut entities, attacker);
        let known = game
            .get("players")
            .try_to::<AnyDictionary>()
            .is_ok_and(|players| players.contains_key(&by.to_variant()));
        if by.is_empty() || !known {
            return;
        }
        #[cfg(feature = "rank")]
        if let Some(feed) = child(&game, "progress").and_then(|progress| feed(&progress)) {
            use crate::stat_feed::GSSimStatFeed;
            GSSimStatFeed::penetration_of(feed.clone(), damage.to_variant());
            GSSimStatFeed::zone_of(feed, damage.to_variant());
        }
        let head = damage.get("hit_group").stringify() == HEAD;
        combat.emit_signal(
            "hit_landed",
            vslice![
                by,
                victim,
                lost,
                damage.get("point"),
                flag(&damage, "lethal"),
                head
            ],
        );
    }

    /// The walls a player's round crossed and whether it landed, for the site's panels. Authority only.
    #[func]
    fn shot_resolved(shot: Obj, combat: Obj) {
        crate::calls::hit("GSSimAirdriftHarm.shot_resolved");
        let Some(game) = child(&combat, "game") else {
            return;
        };
        if !flag(&game, "authoritative") || whole(&shot, "attacker") == 0 {
            return;
        }
        #[cfg(feature = "rank")]
        if let Some(progress) = child(&game, "progress")
            && child(&progress, "stats").is_some()
            && let Some(feed) = feed(&progress)
        {
            use crate::stat_feed::GSSimStatFeed;
            GSSimStatFeed::walls_of(feed.clone(), shot.to_variant());
            GSSimStatFeed::outcome_of(feed, shot.to_variant());
        }
    }

    /// One pulse of an effect on somebody's health.
    #[func]
    fn effect_damage(entity: i64, amount: f64, kind: StringName, source: i64, effects: Obj) {
        crate::calls::hit("GSSimAirdriftHarm.effect_damage");
        let Some(game) = child(&effects, "game") else {
            return;
        };
        let Some(mut manager) = child(&game, "combat").and_then(|combat| child(&combat, "manager"))
        else {
            return;
        };
        let tick = game.get("_tick");
        crate::damage_gates::pulse(&mut manager, entity, amount, &kind, source, &tick);
    }
}
