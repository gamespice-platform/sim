//! What a hit asks the game it lands in, answered without a script: whether the seat behind a player is still loading, which
//! side an entity is on, and whether the victim may be hurt at all. A game connects these as the `adjust` and `team_of` of its
//! damage resolver and as its own `harm_gate`. A script's own rule still wins where a class overrides the stock one.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::game_frame::obj;
use crate::stock::Stock;

type Obj = Gd<Object>;

static MODULE: Stock = Stock::new(
    "gs_game_module.gd",
    &["can_peer_be_harmed", "can_be_harmed", "is_loading"],
);
static ROSTER: Stock = Stock::new("gs_game_roster.gd", &["seat_of_peer", "is_loading"]);
static DAMAGE: Stock = Stock::new("gs_damage.gd", &["refuse"]);
static LEDGER: Stock = Stock::new("gs_spawn_protection.gd", &["blocks", "is_protected"]);

/// The bridges whose `peer_for_player` is a script's table lookup; every other one is native and is asked.
static BRIDGES: [Stock; 2] = [
    Stock::new("wo_net_bridge.gd", &["peer_for_player"]),
    Stock::new("sc_net_bridge_repl.gd", &["peer_for_player"]),
];
static DRIVERS: Stock = Stock::new("dd_net_bridge.gd", &["peer_of"]);

/// The games whose `can_be_harmed` is their `harm_gate` and nothing else.
static HARMED: [Stock; 5] = [
    Stock::new("dr_game.gd", &["can_be_harmed"]),
    Stock::new("ph_game.gd", &["can_be_harmed"]),
    Stock::new("mm_game_world.gd", &["can_be_harmed"]),
    Stock::new("wo_game_io.gd", &["can_be_harmed"]),
    Stock::new("dd_game.gd", &["can_be_harmed"]),
];
/// The games whose `team_of` is a row of their `sides`.
static SIDED: [Stock; 2] = [
    Stock::new("dr_game.gd", &["team_of"]),
    Stock::new("wo_game.gd", &["team_of"]),
];

/// Whether one of `known` answers for `of`, with no override between.
fn stock(known: &[Stock], of: &Obj) -> bool {
    known
        .iter()
        .any(|file| file.extends(of) && file.own(of) == 0)
}

fn table(of: &Obj, field: &str) -> Option<AnyDictionary> {
    of.get(field).try_to().ok()
}

fn number(value: &Variant) -> i64 {
    value.try_to_relaxed().unwrap_or_default()
}

pub(crate) fn refuse(damage: &mut Obj, why: &str) {
    if !DAMAGE.extends(damage) || DAMAGE.own(damage) != 0 {
        damage.call("refuse", vslice![why]);
        return;
    }
    damage.set("refused", &true.to_variant());
    damage.set("refusal", &why.to_variant());
    damage.set("amount", &0.0_f64.to_variant());
}

/// `GSCombatManager.health_of`.
pub(crate) fn health_of(combat: &mut Obj, entity: i64) -> Option<Obj> {
    static COMBAT: Stock = Stock::new("gs_combat_base.gd", &["health_of"]);
    if !COMBAT.extends(combat) || COMBAT.own(combat) != 0 {
        return combat.call("health_of", vslice![entity]).try_to().ok();
    }
    table(combat, "_healths")?
        .get(&entity.to_variant())?
        .try_to()
        .ok()
}

/// One pulse of a damaging effect on an entity's health, past the resolver: an effect was judged when it was put on. A kind
/// `combat` does not know is made up with that id. A lethal pulse is told as `entity_killed`.
pub(crate) fn pulse(
    combat: &mut Obj,
    entity: i64,
    amount: f64,
    kind: &StringName,
    source: i64,
    tick: &Variant,
) {
    let Some(mut health) = health_of(combat, entity) else {
        return;
    };
    let mut damage_type = crate::gs_combat::direct::kind(combat, kind.clone());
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
    damage.set("tick", tick);
    crate::gs_combat::resolve::bullets::health_hit(&mut health, &mut damage, entity);
    if damage.get("lethal").booleanize() {
        combat.emit_signal("entity_killed", vslice![entity, damage]);
    }
}

/// `GSGameModule.can_peer_be_harmed`.
fn peer_harmed(module: &mut Obj, peer: i64) -> bool {
    if MODULE.own(module) != 0 {
        return module
            .call("can_peer_be_harmed", vslice![peer])
            .booleanize();
    }
    let Some(mut roster) = obj(module, "roster") else {
        return true;
    };
    if !ROSTER.extends(&roster) || ROSTER.own(&roster) != 0 {
        let seat = number(&roster.call("seat_of_peer", vslice![peer]));
        return seat < 0 || !roster.call("is_loading", vslice![seat]).booleanize();
    }
    let seat = table(&roster, "_peer_seat")
        .and_then(|seats| seats.get(&peer.to_variant()))
        .map_or(-1, |seat| seat.try_to_relaxed().unwrap_or(-1));
    seat < 0
        || table(&roster, "_loading")
            .is_none_or(|loading| !loading.contains_key(&seat.to_variant()))
}

/// The module and its bridge; `None` while there is nobody to ask, which harms everybody.
fn wired(module: &Variant) -> Option<(Obj, Obj)> {
    let module = module.try_to::<Obj>().ok()?;
    let bridge = obj(&module, "bridge")?;
    Some((module, bridge))
}

fn key_of(game: &Obj, field: &str, entity: i64) -> StringName {
    obj(game, field).map_or_else(StringName::default, |mut table| {
        crate::gs_entity::key_for_id(&mut table, entity)
    })
}

/// A game's `can_be_harmed`.
pub(crate) fn harmed(game: &mut Obj, id: &Variant) -> bool {
    if !stock(&HARMED, game) {
        return game
            .call("can_be_harmed", std::slice::from_ref(id))
            .booleanize();
    }
    game.get("harm_gate")
        .try_to::<Callable>()
        .ok()
        .is_none_or(|gate| !gate.is_valid() || gate.call(std::slice::from_ref(id)).booleanize())
}

fn refuse_loading(damage: &mut Obj, game: &mut Obj) {
    let victim = key_of(game, "entities", number(&damage.get("victim"))).to_variant();
    if !harmed(game, &victim) {
        refuse(damage, "still loading");
    }
}

fn context(damage: &Obj, key: &str) -> Option<Variant> {
    table(damage, "context")?.get(&key.to_variant())
}

/// Whether spawn protection holds off `attacker`'s hit on `victim`: `blocks_damage` of a game's player stack, whose stock
/// script `file` only forwards it to the ledger of its `spawns`. An entity 0 attacker is the world.
pub(crate) fn protected(
    stack: &mut Obj,
    file: &Stock,
    attacker: &GString,
    victim: &GString,
    tick: i64,
    world: bool,
) -> bool {
    if !file.extends(stack) || file.own(stack) != 0 {
        return stack
            .call("blocks_damage", vslice![*attacker, *victim, tick, world])
            .booleanize();
    }
    let Some(mut ledger) = obj(stack, "spawns").and_then(|spawns| obj(&spawns, "protection"))
    else {
        return false;
    };
    if !LEDGER.extends(&ledger) || LEDGER.own(&ledger) != 0 {
        return ledger
            .call("blocks", vslice![*attacker, *victim, tick, world])
            .booleanize();
    }
    if attacker == victim {
        return false;
    }
    let until = table(&ledger, "_until").and_then(|until| until.get(&victim.to_variant()));
    if until.is_none_or(|end| tick >= number(&end)) {
        return false;
    }
    !world
        || !obj(&ledger, "rules")
            .is_some_and(|rules| rules.get("world_damage_ignores_protection").booleanize())
}

#[derive(GodotClass)]
#[class(base = RefCounted, no_init)]
pub struct GSSimDamageGates {}

#[godot_api]
impl GSSimDamageGates {
    /// A game's `harm_gate`, bound to its module: false while the client of player `u<session>` is behind its loading cover.
    #[func]
    fn seat_harmed(player_id: StringName, module: Variant) -> bool {
        crate::calls::hit("GSSimDamageGates.seat_harmed");
        let Some((mut module, mut bridge)) = wired(&module) else {
            return true;
        };
        let id = player_id.to_string();
        let session = GString::from(id.strip_prefix('u').unwrap_or(&id)).to_int();
        let peer = if stock(&BRIDGES, &bridge) {
            table(&bridge, "_peer_of_player")
                .and_then(|peers| peers.get(&session.to_variant()))
                .map_or(0, |peer| number(&peer))
        } else {
            number(&bridge.call("peer_for_player", vslice![session]))
        };
        peer <= 0 || peer_harmed(&mut module, peer)
    }

    /// The same for Dangerous Delivery, whose drivers go by a key the bridge keeps the peer of.
    #[func]
    fn driver_seat_harmed(key: StringName, module: Variant) -> bool {
        crate::calls::hit("GSSimDamageGates.driver_seat_harmed");
        let Some((mut module, mut bridge)) = wired(&module) else {
            return true;
        };
        let peer = if DRIVERS.extends(&bridge) && DRIVERS.own(&bridge) == 0 {
            table(&bridge, "_peer_of_key")
                .and_then(|peers| peers.get(&key.to_variant()))
                .map_or(0, |peer| number(&peer))
        } else {
            number(&bridge.call("peer_of", vslice![key]))
        };
        peer <= 0 || peer_harmed(&mut module, peer)
    }

    /// The `harm_gate` of one driver's truck or trailer.
    #[func]
    fn driver_harmed(game: Variant, key: Variant) -> bool {
        crate::calls::hit("GSSimDamageGates.driver_harmed");
        game.try_to::<Obj>()
            .is_ok_and(|mut game| harmed(&mut game, &key))
    }

    /// A resolver's `team_of`, bound to the game: the side of whoever `entity` is, 0 for none.
    #[func]
    fn side_of(entity: i64, mut game: Obj) -> i64 {
        crate::calls::hit("GSSimDamageGates.side_of");
        let id = key_of(&game, "entities", entity).to_variant();
        if !stock(&SIDED, &game) {
            return number(&game.call("team_of", &[id]));
        }
        table(&game, "sides")
            .and_then(|sides| sides.get(&id))
            .map_or(0, |side| number(&side))
    }

    /// A resolver's `adjust`, bound to the game: nobody behind a loading cover is hurt. An admin's slay or slap passes.
    #[func]
    fn covered(mut damage: Obj, mut game: Obj) {
        crate::calls::hit("GSSimDamageGates.covered");
        if !context(&damage, "admin").is_some_and(|admin| admin.booleanize()) {
            refuse_loading(&mut damage, &mut game);
        }
    }

    /// `covered` where an admin's word does not pass either.
    #[func]
    fn covered_from_all(mut damage: Obj, mut game: Obj) {
        crate::calls::hit("GSSimDamageGates.covered_from_all");
        refuse_loading(&mut damage, &mut game);
    }

    /// `covered` where a hit whose context says `why` passes as well: a fall that only respawns.
    #[func]
    fn covered_unless(mut damage: Obj, mut game: Obj, why: StringName) {
        crate::calls::hit("GSSimDamageGates.covered_unless");
        let passes = context(&damage, "admin").is_some_and(|admin| admin.booleanize())
            || context(&damage, "why").is_some_and(|told| told.stringify() == GString::from(&why));
        if !passes {
            refuse_loading(&mut damage, &mut game);
        }
    }
}

/// One tick of a game's `GSEffectManager`. A manager of a game's own class is asked in script.
#[cfg(any(feature = "playlot", feature = "airdrift"))]
pub(crate) fn effects_tick(manager: &mut Obj, tick: i64) {
    #[cfg(any(feature = "motor", feature = "players"))]
    {
        static EFFECTS: Stock = Stock::new("gs_effect_manager.gd", &["advance"]);
        if EFFECTS.extends(manager) && EFFECTS.own(manager) == 0 {
            manager.set("_tick", &tick.to_variant());
            if manager.get("authoritative").booleanize()
                && let Ok(native) = manager
                    .get("_native")
                    .try_to::<Gd<crate::effects::GSSimEffects>>()
            {
                native.bind().advance(manager.clone(), tick);
            }
            return;
        }
    }
    manager.call("advance", &[tick.to_variant()]);
}
