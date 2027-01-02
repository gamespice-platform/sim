//! The resident row's lifetime follows a player's motor and health node. Only a changed
//! roster is rebound. Signals write directly into the table between roster changes.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::builtin::AnyArray;
use godot::prelude::*;

use super::object;
use super::roles::GSSimFcRoles;
use crate::names::{names, read, read_dict, write};
use crate::player_state::GSSimPlayerState;

type Obj = Gd<Object>;
type Row = Gd<GSSimFcPlayerRow>;
type Table = Gd<GSSimPlayerState>;

const TEAM: i64 = 0;
const EYE_HEIGHT: i64 = 6;
const AIM_HEIGHT: i64 = 7;
const WEAPON: i64 = 9;
const CHEST: f64 = 1.25;

names!(Keys {
    slot, table = "_table", health = "_health", arsenal = "_arsenal", motor = "_motor",
    weapon = "_weapon", guard_told = "_guard_told", guard_on = "_guard_on", until = "_guard_until",
    gate_stale, guard_linked, owns_regen, regen_at, damage_tick = "last_damage_tick",
    alive, health_name = "health", max_health, armour, regen_per_second, regen_delay_sec, regen_ceiling, rate = "_tick_rate",
    invulnerable, invulnerable_until_tick, current = "_current", slots = "_slots", def, id,
    motor_key = "batch_key", lane_push = "_lane_push", lane_tick, idle_rev = "_idle_rev",
    buttons = "_buttons", body = "_body_config", roles = "_wire_roles",
    avatar_height_units, avatar_radius_units, avatar_unit_metres, state_row, team,
    state, rows = "_state_rows"
});
thread_local! { static KEYS: Keys = Keys::default(); }

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcPlayerRow {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcPlayerRow {
    #[func(gd_self)]
    fn push_team(this: Row, team: i64) {
        KEYS.with(|k| {
            if let Some((mut table, slot)) = bound(&this, k) {
                table.bind_mut().write(slot, TEAM, team as f64);
            }
        });
    }

    #[func(gd_self)]
    fn push_heights(this: Row) {
        KEYS.with(|k| heights(&this, k));
    }

    #[func(gd_self)]
    pub(crate) fn push_vitals(mut this: Row) {
        KEYS.with(|k| vitals(&mut this, k));
    }

    #[func(gd_self)]
    fn push_regen(mut this: Row) {
        KEYS.with(|k| regen(&mut this, k));
    }

    #[func(gd_self)]
    fn push_guard(mut this: Row) {
        KEYS.with(|k| guard(&mut this, k));
    }

    #[func(gd_self)]
    fn push_weapon(mut this: Row) {
        KEYS.with(|k| weapon(&mut this, k));
    }

    #[func(gd_self)]
    fn gate_moved(mut this: Row) {
        KEYS.with(|k| invalidate(&mut this, k));
    }

    #[func(gd_self)]
    fn _on_damage(mut this: Row, _damage: Variant) {
        KEYS.with(|k| vitals(&mut this, k));
    }

    #[func(gd_self)]
    fn _on_healed(mut this: Row, _amount: f64, _source: i64) {
        KEYS.with(|k| vitals(&mut this, k));
    }

    #[func(gd_self)]
    fn _on_armour(mut this: Row, _value: f64) {
        KEYS.with(|k| vitals(&mut this, k));
    }

    #[func(gd_self)]
    fn release(mut this: Row) {
        KEYS.with(|k| release(&mut this, k));
    }

    #[func(gd_self)]
    fn bind_player(
        mut this: Row,
        table: Table,
        id: i64,
        team: i64,
        health: Obj,
        arsenal: Obj,
        motor: Obj,
    ) {
        KEYS.with(|k| bind(&mut this, table, id, team, health, arsenal, motor, k));
    }
}

fn bound(row: &Row, k: &Keys) -> Option<(Table, i64)> {
    let slot = read::<i64>(row, &k.slot);
    if slot < 0 {
        return None;
    }
    Some((row.get(&k.table).try_to().ok()?, slot))
}

fn heights(row: &Row, k: &Keys) {
    let Some((mut table, slot)) = bound(row, k) else {
        return;
    };
    let Ok(body) = row.get(&k.body).try_to::<Obj>() else {
        return;
    };
    let units = read::<f64>(&body, &k.avatar_unit_metres);
    let height = read::<f64>(&body, &k.avatar_height_units) * units;
    let radius = read::<f64>(&body, &k.avatar_radius_units) * units;
    let mut state = table.bind_mut();
    state.write(slot, EYE_HEIGHT, height - radius * 0.5);
    state.write(slot, AIM_HEIGHT, CHEST * height / 1.8);
}

fn vitals(row: &mut Row, k: &Keys) {
    let Some((mut table, slot)) = bound(row, k) else {
        return;
    };
    let Ok(health) = row.get(&k.health).try_to::<Obj>() else {
        return;
    };
    let mut state = table.bind_mut();
    state.write_vitals(
        slot,
        read(&health, &k.alive),
        read(&health, &k.health_name),
        read(&health, &k.max_health),
        read(&health, &k.armour),
        read(&health, &k.damage_tick),
    );
    if read::<bool>(row, &k.owns_regen) {
        write(row, &k.regen_at, state.regen_at(slot));
    }
}

fn regen(row: &mut Row, k: &Keys) {
    if !read::<bool>(row, &k.owns_regen) {
        return;
    }
    let Some((mut table, slot)) = bound(row, k) else {
        return;
    };
    let Ok(health) = row.get(&k.health).try_to::<Obj>() else {
        return;
    };
    let delay = (read::<f64>(&health, &k.regen_delay_sec) * read::<i64>(&health, &k.rate) as f64)
        .round() as i64;
    table.bind_mut().write_regen(
        slot,
        read(&health, &k.regen_per_second),
        delay,
        read(&health, &k.regen_ceiling),
    );
    vitals(row, k);
}

fn guard(row: &mut Row, k: &Keys) {
    let Some((mut table, slot)) = bound(row, k) else {
        return;
    };
    let Ok(health) = row.get(&k.health).try_to::<Obj>() else {
        return;
    };
    let on = read::<bool>(&health, &k.invulnerable);
    let until = read::<i64>(&health, &k.invulnerable_until_tick);
    if read::<bool>(row, &k.guard_told)
        && read::<bool>(row, &k.guard_on) == on
        && read::<i64>(row, &k.until) == until
    {
        return;
    }
    write(row, &k.guard_told, true);
    write(row, &k.guard_on, on);
    write(row, &k.until, until);
    #[cfg(all(feature = "weapon", feature = "volumes"))]
    table.bind_mut().write_guard(slot, on, until);
}

fn weapon(row: &mut Row, k: &Keys) {
    let Some((mut table, slot)) = bound(row, k) else {
        return;
    };
    let Ok(arsenal) = row.get(&k.arsenal).try_to::<Obj>() else {
        return;
    };
    let current = read::<i64>(&arsenal, &k.current);
    let id = read_dict(&arsenal, &k.slots)
        .get(current)
        .and_then(|v| v.try_to::<Obj>().ok())
        .and_then(|held| held.get(&k.def).try_to::<Obj>().ok())
        .map(|def| read::<StringName>(&def, &k.id))
        .unwrap_or_default();
    let number = if id.is_empty() {
        0
    } else {
        let Ok(roles) = row.get(&k.roles).try_to::<Obj>() else {
            return;
        };
        let Ok(mut native) = roles.get("_native").try_to::<Gd<GSSimFcRoles>>() else {
            return;
        };
        let places = native
            .bind_mut()
            .wire_places(roles.get("pack_ids").to(), roles.get("_all_ids").to());
        places
            .get(&id)
            .and_then(|v| v.try_to::<i64>().ok())
            .map_or(0, |index| index + 1)
    };
    if read::<i64>(row, &k.weapon) == number {
        return;
    }
    write(row, &k.weapon, number);
    table.bind_mut().write(slot, WEAPON, number as f64);
    invalidate(row, k);
}

fn invalidate(row: &mut Row, k: &Keys) {
    if read::<bool>(row, &k.gate_stale) {
        return;
    }
    let Some((mut table, slot)) = bound(row, k) else {
        return;
    };
    write(row, &k.gate_stale, true);
    #[cfg(all(feature = "weapon", feature = "volumes"))]
    table.bind_mut().write_gate(slot, 0, 1.0, 0.0, -1, 0);
}

fn signals(row: &Row, health: Option<Obj>, arsenal: Option<Obj>, on: bool, k: &Keys) {
    let toggle = |target: &mut Obj, signal: &str, method: &str| {
        let callable = row.callable(method);
        if on {
            if !target.is_connected(signal, &callable) {
                target.connect(signal, &callable);
            }
        } else if target.is_connected(signal, &callable) {
            target.disconnect(signal, &callable);
        }
    };
    if let Some(mut health) = health {
        toggle(&mut health, "damaged", "_on_damage");
        toggle(&mut health, "died", "_on_damage");
        toggle(&mut health, "healed", "_on_healed");
        toggle(&mut health, "revived", "push_vitals");
        toggle(&mut health, "armour_changed", "_on_armour");
        if read::<bool>(row, &k.owns_regen) {
            toggle(&mut health, "regen_changed", "push_regen");
        }
        if read::<bool>(row, &k.guard_linked) {
            toggle(&mut health, "protection_changed", "push_guard");
        }
    }
    if let Some(mut arsenal) = arsenal {
        toggle(&mut arsenal, "held_changed", "push_weapon");
    }
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn bind(
    row: &mut Row,
    mut table: Table,
    id: i64,
    team: i64,
    health: Obj,
    arsenal: Obj,
    mut motor: Obj,
    k: &Keys,
) {
    release(row, k);
    let slot = table.bind_mut().add(id);
    write(row, &k.table, table.clone());
    write(row, &k.health, health.clone());
    write(row, &k.arsenal, arsenal.clone());
    write(row, &k.motor, motor.clone());
    write(row, &k.slot, slot);
    write(row, &k.owns_regen, health.has_signal("regen_changed"));
    write(
        row,
        &k.guard_linked,
        health.has_signal("protection_changed"),
    );
    write(row, &k.guard_told, false);
    write(row, &k.buttons, -2_i64);
    write(row, &k.lane_tick, -1_i64);
    write(row, &k.idle_rev, -1_i64);
    write(row, &k.gate_stale, true);
    write(row, &k.lane_push, arsenal.callable("lane_push"));
    table.bind_mut().write(slot, TEAM, team as f64);
    heights(row, k);
    if read::<bool>(row, &k.owns_regen) {
        regen(row, k);
    } else {
        vitals(row, k);
    }
    weapon(row, k);
    motor.set(&k.motor_key, &slot.to_variant());
    signals(row, Some(health), Some(arsenal), true, k);
    if read::<bool>(row, &k.guard_linked) {
        guard(row, k);
    }
}

fn release(row: &mut Row, k: &Keys) {
    let Some((mut table, slot)) = bound(row, k) else {
        return;
    };
    let health = row.get(&k.health).try_to::<Obj>().ok();
    let arsenal = row.get(&k.arsenal).try_to::<Obj>().ok();
    signals(row, health, arsenal, false, k);
    if let Ok(mut motor) = row.get(&k.motor).try_to::<Obj>() {
        motor.set(&k.motor_key, &(-1_i64).to_variant());
    }
    table.bind_mut().remove(slot);
    write(row, &k.slot, -1_i64);
    write(row, &k.owns_regen, false);
    write(row, &k.guard_linked, false);
    write(row, &k.weapon, -1_i64);
    write(row, &k.lane_push, Callable::invalid());
    write(row, &k.lane_tick, -1_i64);
    for field in [&k.table, &k.health, &k.arsenal, &k.motor] {
        row.set(field, &Variant::nil());
    }
}

pub(super) fn bind_rows(tick: &mut Obj, roster: &Variant, ids: &Variant) -> bool {
    KEYS.with(|k| {
        let Ok(mut table) = tick.get(&k.state).try_to::<Table>() else {
            return false;
        };
        let Ok(roster) = roster.try_to::<AnyArray>() else {
            return false;
        };
        let Ok(ids) = ids.try_to::<PackedInt64Array>() else {
            return false;
        };
        let previous = read::<Dictionary<i64, Row>>(tick, &k.rows);
        let mut kept = Dictionary::<i64, Row>::new();
        let mut slots = PackedInt64Array::new();
        for (i, player) in roster.iter_shared().enumerate() {
            let Some(id) = ids.get(i) else { break };
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            let Ok(row) = player.get(&k.state_row).try_to::<Row>() else {
                continue;
            };
            let Some(controller) = object(&player, "controller") else {
                continue;
            };
            let Some(health) = object(&player, "health") else {
                continue;
            };
            let Some(arsenal) = object(&player, "arsenal") else {
                continue;
            };
            let Some(motor) = object(&controller, "motor") else {
                continue;
            };
            let mut row = row;
            let same = read::<i64>(&row, &k.slot) >= 0
                && row.get(&k.table) == table.to_variant()
                && row.get(&k.health) == health.to_variant()
                && row.get(&k.motor) == motor.to_variant()
                && row.get(&k.arsenal) == arsenal.to_variant();
            if !same {
                if let Some(mut former) = previous.get(id) {
                    release(&mut former, k);
                }
                bind(
                    &mut row,
                    table.clone(),
                    id,
                    read(&player, &k.team),
                    health,
                    arsenal,
                    motor,
                    k,
                );
            }
            kept.set(id, &row);
            slots.push(read::<i64>(&row, &k.slot));
        }
        for (id, mut old) in previous.iter_shared() {
            if !kept.contains_key(id) {
                release(&mut old, k);
            }
        }
        tick.set(&k.rows, &kept.to_variant());
        let whole = slots.len() == roster.len();
        let ordered = table.bind_mut().set_roster(slots);
        ordered && whole
    })
}
