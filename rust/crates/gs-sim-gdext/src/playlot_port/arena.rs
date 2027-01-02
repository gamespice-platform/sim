//! The arena's one way to hurt a player. A soldier's shot, a blast, a barrel and lava all end here, and so do an operator's
//! slay and slap. What the damage is worth is gs-combat's decision, not this file's.

use godot::prelude::*;

use super::server::GSSimPlaylotArenaNode;
use super::{child, flag, object};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;

type Obj = Gd<Object>;

const CHANNEL: &str = "playlot.arena";
/// The arena's one kind of damage.
const KIND: &str = "kinetic";
const CHEST: &str = "chest";

static ARENA: Stock = Stock::new("playlot_arena.gd", &["hurt", "health_of", "entity_id_of"]);

/// One hit, before anybody has judged it.
pub(super) struct Hit<'a> {
    pub(super) attacker: &'a StringName,
    pub(super) victim: &'a StringName,
    pub(super) amount: f64,
    pub(super) distance: f64,
}

impl Hit<'_> {
    fn told(&self) -> [Variant; 4] {
        [
            self.attacker.to_variant(),
            self.victim.to_variant(),
            self.amount.to_variant(),
            self.distance.to_variant(),
        ]
    }
}

fn entity(arena: &mut Obj, id: &StringName) -> i64 {
    if ARENA.own(arena) & 4 != 0 {
        let asked = arena.call("entity_id_of", &[id.to_variant()]);
        return asked.try_to_relaxed().unwrap_or(0);
    }
    child(arena, "game")
        .and_then(|game| child(&game, "entity_table"))
        .map_or(0, |mut table| crate::gs_entity::id_for_key(&mut table, id))
}

pub(super) fn health(arena: &mut Obj, id: &StringName) -> Option<Obj> {
    if ARENA.own(arena) & 2 != 0 {
        return object(&arena.call("health_of", &[id.to_variant()]));
    }
    let table = arena.get("_health").try_to::<AnyDictionary>().ok()?;
    object(&table.get(&id.to_variant())?)
}

/// Whether the client of player `u<number>` is still behind its loading cover. It froze itself and cannot see.
fn loading(arena: &Obj, id: &StringName) -> bool {
    let id = id.to_string();
    let Some(seat) = id.strip_prefix('u') else {
        return false;
    };
    let Ok(asks) = arena.get("loading_fn").try_to::<Callable>() else {
        return false;
    };
    let seat = seat.parse::<i64>().unwrap_or(0);
    crate::port_gs_game::loading::is_loading(&asks, &seat.to_variant())
}

fn say_refused(victim: &StringName) {
    let Some(mut log) = crate::zz_tick::global("GSLog") else {
        return;
    };
    let mut more = VarDictionary::new();
    more.set("why", "loading");
    more.set("victim", victim.to_string());
    log.call(
        "debug",
        &[
            CHANNEL.to_variant(),
            "a hit was refused".to_variant(),
            more.to_variant(),
        ],
    );
}

/// The stock hit. None while the arena is off, or for somebody it holds no health for. A damage refused because the victim
/// is still loading is returned, not None: None reads as "the arena is off" and lava would send the player to the spawn.
/// An `admin` hit is the operator's and passes the cover.
fn deal(arena: &mut Obj, hit: &Hit, group: &StringName, admin: bool) -> Option<Obj> {
    if !flag(arena, "enabled") {
        return None;
    }
    health(arena, hit.victim)?;
    let mut combat = child(arena, "combat")?;
    let covered = !admin && loading(arena, hit.victim);
    let by = entity(arena, hit.attacker);
    let to = entity(arena, hit.victim);
    let kind = crate::gs_combat::direct::kind(&mut combat, KIND.into());
    let mut damage = crate::gs_combat::direct::make(by, to, hit.amount, kind)?;
    if covered {
        damage.set("refused", &true.to_variant());
        damage.set("refusal", &"loading".to_variant());
        damage.set("amount", &0.0.to_variant());
        say_refused(hit.victim);
        return Some(damage);
    }
    damage.set("distance", &hit.distance.to_variant());
    damage.set("hit_group", &group.to_variant());
    // Without its tick a damage is at 0, and spawn protection refuses it for ever.
    damage.set("tick", &arena.get("_tick"));
    crate::gs_combat::direct::apply(&mut combat, damage.clone());
    Some(damage)
}

/// `game.arena`'s hit, or its script's where a class declares its own `hurt`.
fn strike(game: &Obj, hit: &Hit) -> Option<Obj> {
    let mut arena = child(game, "arena")?;
    if ARENA.own(&arena) & 1 != 0 {
        return object(&arena.call("hurt", &hit.told()));
    }
    deal(&mut arena, hit, &CHEST.into(), false)
}

fn hook(game: &Obj, name: &str) -> Option<Callable> {
    let set = game.get(name).try_to::<Callable>().ok()?;
    set.is_valid().then_some(set)
}

/// Whether a hit on a player can land anywhere: a hook is set, or the game has an arena.
pub(super) fn ready(game: &Obj) -> bool {
    hook(game, "arena_hurt").is_some() || child(game, "arena").is_some()
}

/// A shot or a blast hurts a player. `game.arena_hurt` answers instead where somebody set it.
pub(super) fn hurt(game: &Obj, hit: &Hit) {
    if let Some(own) = hook(game, "arena_hurt") {
        own.call(&hit.told());
        return;
    }
    strike(game, hit);
}

/// A hazard hurts a player; false when it could not and the player goes back to the spawn. `game.hazard_hurt` answers
/// instead where somebody set it.
pub(super) fn burn(game: &Obj, victim: &StringName, amount: f64) -> bool {
    if let Some(own) = hook(game, "hazard_hurt") {
        return own
            .call(&[victim.to_variant(), amount.to_variant()])
            .booleanize();
    }
    let hit = Hit {
        attacker: &StringName::default(),
        victim,
        amount,
        distance: 0.0,
    };
    strike(game, &hit).is_some()
}

#[godot_api(secondary)]
impl GSSimPlaylotArenaNode {
    /// Hurts `victim` and returns the `GSDamage`, judged and applied; null while the arena is off or for somebody it holds
    /// no health for. `admin` (slay, slap) also hurts a player who is still loading.
    #[func(gd_self)]
    fn hurt(
        this: Gd<Self>,
        attacker: StringName,
        victim: StringName,
        amount: f64,
        distance: f64,
        #[opt(default=&StringName::from(CHEST))] group: StringName,
        #[opt(default = false)] admin: bool,
    ) -> Option<Obj> {
        crate::calls::hit("GSSimPlaylotArenaNode.hurt");
        let hit = Hit {
            attacker: &attacker,
            victim: &victim,
            amount,
            distance,
        };
        deal(&mut this.upcast(), &hit, &group, admin)
    }
}
