//! A Fatal Contact gunner's shot (`FcHorde.npc_shoot`): resolved by GameSpice Combat like a player's, and heard by the
//! rest of the horde.

use godot::classes::Script;
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// The service `FcHorde` registers itself as.
pub(crate) const SERVICE: &str = "arena_horde";
pub(crate) static HORDE: Stock = Stock::new("fc_horde.gd", &["npc_shoot", "entity_id_for"]);
static COMBAT: Stock = Stock::new("gs_combat_base.gd", &["damage_type"]);
static SPAWNER: Stock = Stock::new("gs_npc_spawner.gd", &["now"]);

const SHOOT: u32 = 1;
const ENTITY: u32 = 1 << 1;

/// `FcHorde.GUNNER_RANGE` and `GUNFIRE_RADIUS`, metres; how long a shot is heard, seconds; `GSNpcAiSounds.Kind.COMBAT`.
const RANGE: f64 = 60.0;
const HEARD: f64 = 32.0;
const HEARD_FOR: f64 = 0.5;
const COMBAT_SOUND: i64 = 2;

names!(Keys {
    attacker,
    combat,
    config,
    damage,
    damage_type,
    damage_types,
    def,
    default_damage_type,
    direction,
    entities,
    entity_id_for,
    game,
    id,
    max_range,
    node,
    now,
    now_held = "_now",
    npc_shoot,
    origin,
    pellets,
    sounds,
    spawner,
    tick,
    weapon_id,
});

thread_local! {
    static KEYS: Keys = Keys::default();
    static SHOT: Option<Gd<Script>> = try_load("res://addons/gs_combat/core/gs_shot.gd").ok();
}

/// `horde.npc_shoot(npc, from, at, amount)`, by the override where there is one.
pub(crate) fn fire(horde: &mut Obj, npc: &Obj, from: Vector3, at: Vector3, amount: f64) {
    if HORDE.own(horde) & SHOOT != 0 {
        KEYS.with(|k| {
            horde.call(
                &k.npc_shoot,
                &[
                    npc.to_variant(),
                    from.to_variant(),
                    at.to_variant(),
                    amount.to_variant(),
                ],
            );
        });
        return;
    }
    shoot(horde, npc, from, at, amount);
}

/// The stock shot; `None` when none was taken.
fn shoot(horde: &mut Obj, npc: &Obj, from: Vector3, at: Vector3, amount: f64) -> Option<Obj> {
    KEYS.with(|k| {
        let mut game = held::<Object>(horde, &k.game)?;
        let combat = held::<Object>(&game, &k.combat)?;
        if !crate::gs_npc_ai::npc::is_alive(npc) {
            return None;
        }
        let kind = bullet(k, &combat)?;
        let way = at - from;
        if way.length_squared() < 0.0001 {
            return None;
        }
        let way = way.normalized();
        let weapon = held::<Object>(npc, &k.def)
            .map_or_else(|| StringName::from("monster"), |d| read(&d, &k.id));
        let attacker = entity(k, horde, &game, npc);
        let tick = crate::fc_tick::who::tick(&mut game);

        let mut shot = SHOT
            .with(Clone::clone)?
            .call("new", &[])
            .try_to::<Obj>()
            .ok()?;
        write(&mut shot, &k.weapon_id, weapon);
        write(&mut shot, &k.attacker, attacker);
        write(&mut shot, &k.tick, tick);
        write(&mut shot, &k.origin, from);
        write(&mut shot, &k.direction, way);
        write(&mut shot, &k.damage, amount);
        write(&mut shot, &k.damage_type, kind);
        write(&mut shot, &k.max_range, RANGE);
        // One pellet without spread goes where it is aimed; the combat manager traces pellets, not the direction.
        shot.get(&k.pellets)
            .try_to::<Array<Vector3>>()
            .ok()?
            .push(way);
        crate::gs_combat::resolve::resolve_all(&combat, &varray![&shot]);

        if let Some(mut spawner) = held::<Object>(horde, &k.spawner)
            && let Some(mut sounds) = held::<Object>(horde, &k.sounds)
        {
            let now: f64 = if SPAWNER.own(&spawner) != 0 {
                spawner
                    .call(&k.now, &[])
                    .try_to_relaxed()
                    .unwrap_or_default()
            } else {
                read(&spawner, &k.now_held)
            };
            crate::npc_ai_world::sound(
                &mut sounds,
                COMBAT_SOUND,
                from,
                HEARD,
                now,
                HEARD_FOR,
                StringName::default(),
                -1.0,
            );
        }
        Some(shot)
    })
}

/// `combat.damage_type(&"bullet")`.
fn bullet(k: &Keys, combat: &Obj) -> Option<Obj> {
    if COMBAT.own(combat) != 0 {
        return combat
            .clone()
            .call(&k.damage_type, &[StringName::from("bullet").to_variant()])
            .try_to()
            .ok();
    }
    let types: VarDictionary = read(combat, &k.damage_types);
    let of = |id: StringName| types.get(&id).and_then(|v| v.try_to::<Obj>().ok());
    of(StringName::from("bullet")).or_else(|| {
        let config = held::<Object>(combat, &k.config)?;
        of(read(&config, &k.default_damage_type))
    })
}

fn entity(k: &Keys, horde: &mut Obj, game: &Obj, npc: &Obj) -> i64 {
    if HORDE.own(horde) & ENTITY != 0 {
        return horde
            .call(&k.entity_id_for, &[npc.to_variant()])
            .try_to()
            .unwrap_or(0);
    }
    match (
        held::<Object>(game, &k.entities),
        held::<Object>(npc, &k.node),
    ) {
        (Some(mut table), Some(node)) => crate::gs_entity::id_for_node(&mut table, &node),
        _ => 0,
    }
}

/// Fatal Contact's gunner shots, for its scripts.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcNpcShot {}

#[godot_api]
impl GSSimFcNpcShot {
    /// The stock `FcHorde.npc_shoot` of [param horde]: the resolved shot, or null when none was taken.
    #[func]
    fn shoot(
        mut horde: Obj,
        npc: Option<Obj>,
        from: Vector3,
        at: Vector3,
        amount: f64,
    ) -> Option<Obj> {
        crate::calls::hit("GSSimFcNpcShot.shoot");
        shoot(&mut horde, &npc?, from, at, amount)
    }
}
