//! What a judged hit does in Playlot, and what may veto it: the arena's `adjust` and `damage_applied`, and the effects' pulses
//! on somebody who is down. Nothing is borrowed across a call, as every listener can hurt somebody else.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::server::{GSSimPlaylotArenaNode, GSSimPlaylotDownsNode};
use super::{child, flag, object, state_of, vector};
use crate::damage_gates::{protected, refuse};
use crate::stock::Stock;

type Obj = Gd<Object>;

const HEAD: &str = "head";
const GENERIC: &str = "generic";

fn whole(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to_relaxed().unwrap_or_default()
}

fn player(game: &Obj, id: &StringName) -> Option<Obj> {
    let players: AnyDictionary = game.get("players").try_to().ok()?;
    object(&players.get(&id.to_variant())?)
}

/// `Playlot.is_creative`.
fn creative(game: &mut Obj, id: &StringName) -> bool {
    static GAME: Stock = Stock::new("playlot.gd", &["is_creative"]);
    if GAME.own(game) != 0 {
        return game.call("is_creative", vslice![*id]).booleanize();
    }
    player(game, id).is_some_and(|player| flag(&player, "creative"))
}

/// `GSMatch.report_damage`.
fn report(contest: &mut Obj, dealer: &StringName, victim: &StringName, amount: f64) {
    static MATCH: Stock = Stock::new("gs_match.gd", &["report_damage"]);
    let (dealer, victim) = (GString::from(dealer), GString::from(victim));
    if !MATCH.extends(contest) || MATCH.own(contest) != 0 {
        contest.call("report_damage", vslice![dealer, victim, amount]);
    } else if let Some(mut board) = child(contest, "scoreboard") {
        #[cfg(feature = "match_state")]
        crate::match_state::damage::note(&mut board, &dealer, &victim, amount);
        #[cfg(not(feature = "match_state"))]
        board.call("note_damage", vslice![dealer, victim, amount]);
    }
}

/// Files a landed hit by body zone. A trace that met no hitbox has no zone.
fn file(progress: &mut Obj, attacker: &StringName, victim: &StringName, damage: &Obj) {
    static PROGRESS: Stock = Stock::new("playlot_progress.gd", &["report_hit"]);
    if PROGRESS.own(progress) != 0 {
        progress.call("report_hit", vslice![*attacker, *victim, *damage]);
        return;
    }
    let group = damage.get("hit_group");
    if group.stringify() == GENERIC {
        return;
    }
    #[cfg(feature = "rank")]
    if let Some(feed) = child(progress, "feed")
        && let Ok(native) = feed
            .get("native")
            .try_to::<Gd<crate::stat_feed::GSSimStatFeed>>()
    {
        let side = damage
            .get("context")
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|context| context.get(&"hit_side".to_variant()))
            .map_or_else(GString::new, |side| side.stringify());
        crate::stat_feed::GSSimStatFeed::hit(
            native,
            attacker.to_variant(),
            victim.to_variant(),
            damage.get("weapon_id").stringify().to_variant(),
            group,
            damage.get("health_lost"),
            flag(damage, "lethal"),
            StringName::from(&side).to_variant(),
        );
    }
}

/// Who a damage is from and to, by player id; empty for the world and for what is not a player.
fn pair(game: &Obj, damage: &Obj) -> Option<(StringName, StringName)> {
    let mut table = child(game, "entity_table")?;
    let by = crate::gs_entity::key_for_id(&mut table, whole(damage, "attacker"));
    let to = crate::gs_entity::key_for_id(&mut table, whole(damage, "victim"));
    Some((by, to))
}

#[godot_api(secondary)]
impl GSSimPlaylotArenaNode {
    /// Refuses a hit to or from a builder, and one on somebody inside their spawn window. A fall or a pit still reaches a
    /// builder. Without the refusal both ways a builder could stand in a fight, unkillable.
    #[func(gd_self)]
    fn _adjust_damage(this: Gd<Self>, damage: Option<Obj>) {
        static STACK: Stock = Stock::new("playlot_player_stack.gd", &["blocks_damage"]);
        crate::calls::hit("GSSimPlaylotArenaNode._adjust_damage");
        let Some(mut damage) = damage else {
            return;
        };
        let Some(mut game) = child(&this.upcast(), "game") else {
            return;
        };
        let Some(mut stack) = child(&game, "player_stack") else {
            return;
        };
        let Some((by, to)) = pair(&game, &damage) else {
            return;
        };
        let attacker = whole(&damage, "attacker");
        let world = attacker == 0;
        if !world
            && attacker != whole(&damage, "victim")
            && (creative(&mut game, &to) || creative(&mut game, &by))
        {
            refuse(&mut damage, "creative mode");
            return;
        }
        let (by, to) = (GString::from(&by), GString::from(&to));
        let tick = whole(&damage, "tick");
        if protected(&mut stack, &STACK, &by, &to, tick, world) {
            refuse(&mut damage, "spawn protection");
        }
    }

    /// Tells what a judged hit did: the victim's new health, the match's damage board, and for a hit on somebody else the
    /// stats and the shooter's marker.
    #[func(gd_self)]
    fn _on_damage(this: Gd<Self>, damage: Obj) {
        crate::calls::hit("GSSimPlaylotArenaNode._on_damage");
        let mut arena: Obj = this.upcast();
        let Some(game) = child(&arena, "game") else {
            return;
        };
        let Some((by, to)) = pair(&game, &damage) else {
            return;
        };
        if to.is_empty() {
            return;
        }
        let Some(health) = super::arena::health(&mut arena, &to) else {
            return;
        };
        arena.emit_signal(
            "health_changed",
            vslice![to, health.get("health"), health.get("armour"), by],
        );
        let lost = super::number(&damage.get("health_lost")).unwrap_or_default();
        if let Some(mut contest) = child(&arena, "match_node") {
            report(&mut contest, &by, &to, lost);
        }
        if by == to || flag(&damage, "refused") {
            return;
        }
        arena.emit_signal("damage_landed", vslice![by, to, damage]);
        let mut at = vector(&damage, "point");
        if at == Vector3::ZERO
            && let Some(state) = player(&game, &to).and_then(|player| state_of(&player))
        {
            at = crate::fps_state::value::<Vector3>(&state, "position") + Vector3::UP * 1.5;
        }
        super::harm::confirm_hit(
            &game,
            &by,
            whole(&damage, "victim"),
            lost,
            at,
            flag(&damage, "lethal"),
            damage.get("hit_group").stringify() == HEAD,
        );
    }

    /// `damage_landed` into the stats of `module`, which are made after the arena.
    #[func]
    fn file_hit(attacker: StringName, victim: StringName, damage: Option<Obj>, module: Obj) {
        crate::calls::hit("GSSimPlaylotArenaNode.file_hit");
        if let (Some(damage), Some(mut progress)) = (damage, child(&module, "progress")) {
            file(&mut progress, &attacker, &victim, &damage);
        }
    }
}

#[godot_api(secondary)]
impl GSSimPlaylotDownsNode {
    /// One pulse of an effect on somebody's health.
    #[func(gd_self)]
    fn _on_damaged(this: Gd<Self>, entity: i64, amount: f64, _kind: StringName, _source: i64) {
        crate::calls::hit("GSSimPlaylotDownsNode._on_damaged");
        let downs: Obj = this.upcast();
        let Some(mut arena) = child(&downs, "arena") else {
            return;
        };
        let Some(mut table) = child(&downs, "game").and_then(|game| child(&game, "entity_table"))
        else {
            return;
        };
        let id = crate::gs_entity::key_for_id(&mut table, entity);
        if let Some(mut health) = super::arena::health(&mut arena, &id) {
            crate::gs_combat::healths::heal(&mut health, -amount, 0);
        }
    }
}
