//! The armed NPC's tick (`npc_soldier.gd` `_entity_tick` and `_drive_weapon`): what its brain is handed, its trigger and
//! the weapon context. The script is called for the brain, the weapon rig, the game's hooks, and for a method a class of
//! its own overrides.

use std::cell::Cell;

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

use super::object;
use crate::names::{alive, names, read, write};
use crate::stock::Stock;

static SOLDIER: Stock = Stock::new(
    "npc_soldier.gd",
    &[
        "_entity_tick",
        "_drive_weapon",
        "_sensed_in",
        "is_armed",
        "holds_melee",
        "muzzle",
        "_refresh_rig",
        "_fresh_context",
        "_top_up",
    ],
);
const ENTITY_TICK: u32 = 1;
const DRIVE: u32 = 2;
const SENSED_IN: u32 = 4;
const IS_ARMED: u32 = 8;
const HOLDS_MELEE: u32 = 16;
const MUZZLE: u32 = 32;
const REFRESH_RIG: u32 = 64;
const FRESH_CONTEXT: u32 = 128;
const TOP_UP: u32 = 256;

static ARSENAL: Stock = Stock::new("gs_weapon_arsenal.gd", &["current"]);
static SLOT: Stock = Stock::new("gs_weapon_slot.gd", &["magazine_empty"]);
static AMMO: Stock = Stock::new("gs_weapon_ammo.gd", &["count"]);

/// `GSWeaponDef.Fire`.
const AUTO: i64 = 1;
const HOLD: i64 = 4;
/// `GSWeaponCommand`'s buttons.
const ATTACK: i64 = 1;
const RELOAD: i64 = 1 << 2;
/// The reserve is topped back up under this many rounds, by this many.
const RESERVE_LOW: i64 = 60;
const RESERVE_ADD: i64 = 120;

names!(Keys {
    add_ammo,
    aim_at,
    ammo_pool = "_ammo",
    ammo_type,
    armed,
    arsenal = "_arsenal",
    authority,
    brain,
    buttons,
    command = "_command",
    cost_per_use,
    ctx = "_ctx",
    current,
    current_slot = "_current",
    current_tick,
    dead = "_dead",
    def,
    direction,
    drive = "_drive_weapon",
    drive_rig = "_drive_rig",
    entity,
    fire_mode,
    fresh_context = "_fresh_context",
    hands = "_hands",
    held_trigger = "_held_trigger",
    holds_melee,
    idle_rig_ticks,
    idle_ticks,
    is_armed,
    magazine,
    magazine_empty,
    melee,
    muzzle,
    named_rig = "_named_rig",
    npc,
    npc_candidates_all,
    npc_entity_id,
    npc_senses,
    npc_shots_fired,
    origin,
    pools = "_pools",
    count,
    refresh_rig = "_refresh_rig",
    resolved_for = "_resolved_for",
    senses_now = "_senses_now",
    sensed_at = "_sensed_at",
    sensed_in = "_sensed_in",
    simulate_tick,
    slot,
    slots = "_slots",
    tags,
    think,
    tick,
    top_up = "_top_up",
    update_target,
    used,
    wants_fire,
    would_idle,
    zee_rig,
    game,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Whether `entity` is a soldier whose tick is the stock one, so it is run here without the script.
pub(super) fn stock_tick(entity: &Gd<Object>) -> bool {
    SOLDIER.extends(entity) && SOLDIER.own(entity) & ENTITY_TICK == 0
}

/// The game's `current_tick`, asked once a pass.
fn now_tick(game: &mut Gd<Object>, tick: &Cell<Option<i64>>, k: &Keys) -> i64 {
    tick.get().unwrap_or_else(|| {
        let at = game.call(&k.current_tick, &[]).try_to().unwrap_or(0);
        tick.set(Some(at));
        at
    })
}

fn is_armed(entity: &mut Gd<Object>, own: u32, k: &Keys) -> bool {
    if own & IS_ARMED != 0 {
        entity.call(&k.is_armed, &[]).booleanize()
    } else {
        alive::<Object>(entity, &k.zee_rig).is_some()
    }
}

/// `_refresh_rig`, called only when the rig in hand is not the one last resolved.
fn refresh_rig(entity: &mut Gd<Object>, own: u32, k: &Keys) {
    if own & REFRESH_RIG == 0 {
        let rig = alive::<Object>(entity, &k.zee_rig).map(|r| r.instance_id());
        let last = alive::<Object>(entity, &k.resolved_for).map(|r| r.instance_id());
        let unresolved = || {
            alive::<Object>(entity, &k.arsenal).is_none()
                && alive::<Object>(entity, &k.drive_rig).is_none()
                && alive::<Object>(entity, &k.named_rig).is_none()
        };
        if rig == last && (rig.is_some() || unresolved()) {
            return;
        }
    }
    entity.call(&k.refresh_rig, &[]);
}

/// `arsenal.current()`.
fn current_slot(arsenal: &mut Gd<Object>, k: &Keys) -> Option<Gd<Object>> {
    if ARSENAL.own(arsenal) != 0 {
        return object(&arsenal.call(&k.current, &[]));
    }
    let slots: AnyDictionary = arsenal.get(&k.slots).try_to().ok()?;
    object(&slots.get(&arsenal.get(&k.current_slot))?)
}

/// `arsenal.current_def().slot`, 0 with nothing in hand.
#[cfg(all(feature = "net_pull_batch", feature = "volumes"))]
pub(super) fn slot_in_hand(arsenal: &mut Gd<Object>) -> i64 {
    KEYS.with(|k| {
        current_slot(arsenal, k)
            .and_then(|slot| alive::<Object>(&slot, &k.def))
            .map_or(0, |def| read(&def, &k.slot))
    })
}

/// Whether the arsenal's definition in hand is a melee one (`holds_melee`, armed).
pub(super) fn holds_melee(mut entity: Gd<Object>) -> bool {
    KEYS.with(|k| {
        let own = SOLDIER.own(&entity);
        if !is_armed(&mut entity, own, k) {
            return false;
        }
        melee_in_hand(&mut entity, own, k)
    })
}

fn melee_in_hand(entity: &mut Gd<Object>, own: u32, k: &Keys) -> bool {
    refresh_rig(entity, own, k);
    let Some(mut arsenal) = alive::<Object>(entity, &k.arsenal) else {
        return false;
    };
    let Some(def) = current_slot(&mut arsenal, k).and_then(|slot| alive::<Object>(&slot, &k.def))
    else {
        return false;
    };
    def.get(&k.tags)
        .call("has", &[StringName::from("melee").to_variant()])
        .booleanize()
}

/// `magazine_empty()` of the slot.
fn magazine_empty(slot: &mut Gd<Object>, def: &Gd<Object>, k: &Keys) -> bool {
    if SLOT.own(slot) != 0 {
        return slot.call(&k.magazine_empty, &[]).booleanize();
    }
    read::<i64>(def, &k.magazine) > 0
        && read::<i64>(slot, &k.magazine) < read::<i64>(def, &k.cost_per_use)
}

/// An endless reserve: an NPC that ran dry and stood there would read as broken.
fn top_up(entity: &mut Gd<Object>, own: u32, def: Option<&Gd<Object>>, k: &Keys) {
    let arsenal = alive::<Object>(entity, &k.arsenal);
    if own & TOP_UP != 0 {
        let args = [
            arsenal.to_variant(),
            def.map_or_else(Variant::nil, ToGodot::to_variant),
        ];
        entity.call(&k.top_up, &args);
        return;
    }
    let (Some(mut arsenal), Some(def)) = (arsenal, def) else {
        return;
    };
    let pool: StringName = read(def, &k.ammo_type);
    if pool.is_empty() {
        return;
    }
    let Some(mut ammo) = alive::<Object>(&arsenal, &k.ammo_pool) else {
        return;
    };
    let count: i64 = if AMMO.own(&ammo) != 0 {
        ammo.call(&k.count, &[pool.to_variant()])
            .try_to()
            .unwrap_or(0)
    } else {
        ammo.get(&k.pools)
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|pools| pools.get(&pool.to_variant()))
            .and_then(|n| n.try_to().ok())
            .unwrap_or(0)
    };
    if count < RESERVE_LOW {
        arsenal.call(&k.add_ammo, &[pool.to_variant(), RESERVE_ADD.to_variant()]);
    }
}

/// Sets a weapon context back to a new one's values.
pub(super) fn reset_context(mut ctx: Gd<Object>) -> Gd<Object> {
    ctx.set("index", &0_i64.to_variant());
    ctx.set("charge", &1.0_f64.to_variant());
    ctx.set("held_ticks", &0_i64.to_variant());
    ctx.set("speed", &0.0_f64.to_variant());
    ctx.set("hurt_tick", &(-1_i64).to_variant());
    for flag in [
        "airborne",
        "crouched",
        "sliding",
        "sprinting",
        "wall_running",
        "sprint_blocks_aim",
        "sprint_blocks_fire",
        "sprint_shot_follows_barrel",
        "aiming",
        "replayed",
    ] {
        ctx.set(flag, &false.to_variant());
    }
    let extra = ctx.get("extra");
    if extra.booleanize() {
        extra.clone().call("clear", &[]);
    }
    ctx
}

/// This soldier's one weapon context, reset.
fn context(entity: &mut Gd<Object>, own: u32, k: &Keys) -> Option<Gd<Object>> {
    if own & FRESH_CONTEXT == 0
        && let Some(ctx) = alive::<Object>(entity, &k.ctx)
    {
        return Some(reset_context(ctx));
    }
    object(&entity.call(&k.fresh_context, &[]))
}

/// `_drive_weapon`: the trigger held or let go, then one tick of the rig.
pub(super) fn drive_weapon(mut entity: Gd<Object>, tick: &Cell<Option<i64>>) {
    KEYS.with(|k| {
        let own = SOLDIER.own(&entity);
        drive(&mut entity, own, tick, k);
    });
}

fn drive(entity: &mut Gd<Object>, own: u32, tick: &Cell<Option<i64>>, k: &Keys) {
    refresh_rig(entity, own, k);
    let drive_rig = alive::<Object>(entity, &k.drive_rig);
    let idle_path = drive_rig.is_some();
    let Some(mut rig) = drive_rig.or_else(|| alive::<Object>(entity, &k.named_rig)) else {
        return;
    };
    let (Some(mut game), Some(brain), Some(mut command)) = (
        alive::<Object>(entity, &k.game),
        alive::<Object>(entity, &k.brain),
        alive::<Object>(entity, &k.command),
    ) else {
        return;
    };
    // One slot read gives both the definition and the magazine.
    let mut slot =
        alive::<Object>(entity, &k.arsenal).and_then(|mut arsenal| current_slot(&mut arsenal, k));
    let def = slot.as_ref().and_then(|slot| alive::<Object>(slot, &k.def));
    let fire: bool = read(&brain, &k.wants_fire);
    // Held, then released, for a semi-automatic weapon: a trigger held down fires one shot and then nothing.
    let automatic = def
        .as_ref()
        .is_some_and(|def| matches!(read::<i64>(def, &k.fire_mode), AUTO | HOLD));
    let press = fire && !(read::<bool>(entity, &k.held_trigger) && !automatic);
    let reload = match (slot.as_mut(), def.as_ref()) {
        (Some(slot), Some(def)) => {
            !read::<StringName>(def, &k.ammo_type).is_empty() && magazine_empty(slot, def, k)
        }
        _ => false,
    };
    let mut buttons = read::<i64>(&command, &k.buttons) & !(ATTACK | RELOAD);
    if press {
        buttons |= ATTACK;
    }
    if reload {
        buttons |= RELOAD;
    }
    write(&mut command, &k.buttons, buttons);
    let number = def.as_ref().map_or(0, |def| read::<i64>(def, &k.slot));
    write(&mut command, &k.slot, number);
    write(entity, &k.held_trigger, press);

    // Nothing pressed and nothing under way: the rig's idle tick reads no context, so none of the muzzle or the wall
    // rays is worked out for a tick no shot can leave.
    if idle_path
        && entity.get(&k.idle_rig_ticks).booleanize()
        && rig
            .call(&k.would_idle, &[command.to_variant()])
            .booleanize()
    {
        let at = now_tick(&mut game, tick, k);
        rig.call(&k.simulate_tick, &[command.to_variant(), at.to_variant()]);
        let idle: i64 = read(entity, &k.idle_ticks);
        write(entity, &k.idle_ticks, idle + 1);
        top_up(entity, own, def.as_ref(), k);
        return;
    }

    let Ok(node) = entity.clone().try_cast::<Node3D>() else {
        return;
    };
    let aim: Vector3 = read(&brain, &k.aim_at);
    let origin = if own & MUZZLE != 0 {
        entity
            .call(&k.muzzle, &[])
            .try_to()
            .unwrap_or(Vector3::ZERO)
    } else if let Some(hands) = alive::<Node3D>(entity, &k.hands) {
        hands.get_global_position()
    } else {
        node.get_global_position() + Vector3::UP * 0.4
    };
    let direction = if fire && aim.distance_to(origin) > 0.01 {
        (aim - origin).normalized()
    } else {
        -node.get_global_basis().col_c()
    };
    let Some(mut ctx) = context(entity, own, k) else {
        return;
    };
    let at = now_tick(&mut game, tick, k);
    write(&mut ctx, &k.tick, at);
    write(&mut ctx, &k.origin, origin);
    write(&mut ctx, &k.direction, direction);
    let id = game.call(&k.npc_entity_id, &[entity.to_variant()]);
    ctx.set(&k.entity, &id);
    write(&mut ctx, &k.authority, true);

    let outcome = rig.call(
        &k.simulate_tick,
        &[command.to_variant(), at.to_variant(), ctx.to_variant()],
    );
    if let Some(outcome) = object(&outcome)
        && read::<bool>(&outcome, &k.used)
    {
        game.call(
            &k.npc_shots_fired,
            &[entity.to_variant(), outcome.to_variant()],
        );
    }
    if entity.is_instance_valid() {
        top_up(entity, own, def.as_ref(), k);
    }
}

/// `_entity_tick`: the brain thinks about what it was handed, then holds the trigger.
pub(super) fn tick(mut entity: Gd<Object>, delta: f64, at: &Cell<Option<i64>>) {
    KEYS.with(|k| {
        if read::<bool>(&entity, &k.dead) {
            return;
        }
        let Some(mut brain) = alive::<Object>(&entity, &k.brain) else {
            return;
        };
        let Some(mut game) = alive::<Object>(&entity, &k.game) else {
            return;
        };
        let own = SOLDIER.own(&entity);

        // Players and the other armed NPCs, so rebels and soldiers find each other. The game looks for everybody at once
        // before the first thinks; one it did not ask looks here.
        let tick_now = now_tick(&mut game, at, k);
        let sensed = if own & SENSED_IN != 0 {
            entity
                .call(&k.sensed_in, &[tick_now.to_variant()])
                .booleanize()
        } else {
            let sensed = read::<i64>(&entity, &k.sensed_at) == tick_now;
            write(&mut entity, &k.sensed_at, -1_i64);
            sensed
        };
        if !sensed && let Some(mut senses) = alive::<Object>(&game, &k.npc_senses) {
            let candidates = game.get(&k.npc_candidates_all);
            let count = candidates.clone().call("size", &[]);
            let npc = entity.get(&k.npc);
            let now = entity.call(&k.senses_now, &[]);
            senses.call(&k.update_target, &[npc, candidates, now, count]);
        }

        // What the brain asks of its body every think, handed over once.
        let armed = is_armed(&mut entity, own, k);
        let melee = armed
            && if own & HOLDS_MELEE != 0 {
                entity.call(&k.holds_melee, &[]).booleanize()
            } else {
                melee_in_hand(&mut entity, own, k)
            };
        write(&mut brain, &k.armed, armed);
        write(&mut brain, &k.melee, melee);
        write(&mut brain, &k.wants_fire, false);
        brain.call(&k.think, &[delta.to_variant()]);

        if armed && entity.is_instance_valid() {
            if own & DRIVE != 0 {
                entity.call(&k.drive, &[]);
            } else {
                drive(&mut entity, own, at, k);
            }
        }
    });
}
