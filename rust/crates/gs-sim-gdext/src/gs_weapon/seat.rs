//! `GSWeaponNativeWorld.refresh`: the arsenals a script wrote to since the last turn, laid out and sent to the
//! `GSSimWorld` again. `idle_recall`, `capacity`, `slot_capacity`, the catalogue's `number` / `pool_of`, `rig_out` and `seated` stay the scripts' own.

use crate::names::{names, write};
use godot::builtin::{AnyArray, AnyDictionary, VariantType};
use godot::prelude::*;

names!(Keys {
    stale = "_stale", arsenals = "_arsenals", rules_map = "_rules", sent = "_sent", unseat,
    say_once = "_say_once", seated, rig_out, world, defs, pools, pool_of, number,
    idle_recall, tick_rate, max_slots, slot_capacity, fire_buffer_seconds, auto_switch_on_empty, capacity,
    remove_player, add_player, set_held, set_pools, set_clocks, set_disabled, disabled, set_holds_fire, holds_fire,
    slots = "_slots", shelf = "_shelf", ammo = "_ammo", count, cap, def, magazine, fire_mode_index, behaviour, state,
    revision_box = "_revision_box", lane_dirty = "_lane_dirty", table_is = "_table_is",
    since_use, bloom, motion, spread_factor, spread_now, recoil_n, recoil_tick, recoil_ax, recoil_ay,
    current = "_current", previous = "_previous", next_use_tick = "_next_use_tick", use_index = "_use_index",
    switch_to = "_switch_to", switch_done_tick = "_switch_done_tick", holstering = "_holstering",
    reloading = "_reloading", reload_done_tick = "_reload_done_tick", burst_left = "_burst_left",
    charge_started = "_charge_started", charge_announced = "_charge_announced", held_ticks = "_held_ticks",
    buffer_until = "_buffer_until",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSWeaponNativeWorld.CLOCKS`.
const CLOCKS: usize = 23;

/// GDScript's `float(v)` for the number kinds a row holds.
fn num(v: &Variant) -> f64 {
    match v.get_type() {
        VariantType::FLOAT => v.to::<f64>(),
        VariantType::INT => v.to::<i64>() as f64,
        VariantType::BOOL => f64::from(u8::from(v.to::<bool>())),
        _ => 0.0,
    }
}

fn object(v: Variant) -> Option<Gd<Object>> {
    v.try_to::<Gd<Object>>().ok()
}

fn dictionary(of: &Gd<Object>, name: &StringName) -> Option<AnyDictionary> {
    of.get(name).try_to::<AnyDictionary>().ok()
}

fn world_call(world: &mut Gd<Object>, method: &StringName, args: &[Variant]) -> bool {
    world.call(method, args).booleanize()
}

fn held_into(
    rows: &mut Vec<f64>,
    defs: &mut Gd<Object>,
    number: f64,
    stowed: bool,
    slot: &Gd<Object>,
    k: &Keys,
) {
    let def = slot.get(&k.def);
    rows.push(number);
    rows.push(if stowed { 1.0 } else { 0.0 });
    rows.push(num(&defs.call(&k.number, &[def])));
    rows.push(num(&slot.get(&k.magazine)));
    rows.push(num(&slot.get(&k.fire_mode_index)));
    let state = object(slot.get(&k.behaviour)).and_then(|b| dictionary(&b, &k.state));
    let keys = [
        &k.since_use,
        &k.bloom,
        &k.motion,
        &k.spread_factor,
        &k.spread_now,
        &k.recoil_n,
        &k.recoil_tick,
        &k.recoil_ax,
        &k.recoil_ay,
    ];
    for key in keys {
        let value = state.as_ref().and_then(|s| s.get(&key.to_variant()));
        rows.push(value.map_or(f64::NAN, |v| num(&v)));
    }
}

fn clocks(arsenal: &Gd<Object>, k: &Keys) -> PackedFloat64Array {
    let names = [
        &k.current,
        &k.previous,
        &k.next_use_tick,
        &k.use_index,
        &k.switch_to,
        &k.switch_done_tick,
        &k.holstering,
        &k.reloading,
        &k.reload_done_tick,
        &k.burst_left,
        &k.charge_started,
        &k.charge_announced,
        &k.held_ticks,
        &k.buffer_until,
    ];
    let mut row = [0.0; CLOCKS];
    for (cell, name) in row.iter_mut().zip(names) {
        *cell = num(&arsenal.get(name));
    }
    PackedFloat64Array::from(&row[..])
}

fn rules_of(arsenal: &mut Gd<Object>, k: &Keys) -> VarDictionary {
    let mut rules = VarDictionary::new();
    rules.set("rate", &arsenal.get(&k.tick_rate));
    rules.set("max_slots", &arsenal.get(&k.max_slots));
    rules.set("slot_capacity", &arsenal.call(&k.slot_capacity, &[]));
    rules.set("fire_buffer_seconds", &arsenal.get(&k.fire_buffer_seconds));
    rules.set(
        "auto_switch_on_empty",
        &arsenal.get(&k.auto_switch_on_empty),
    );
    let limit = arsenal.call(&k.capacity, &[]);
    if num(&limit).is_finite() {
        rules.set("capacity", &limit);
    }
    rules
}

fn send(host: &mut Gd<Object>, id: i64, arsenal: &mut Gd<Object>, k: &Keys) -> bool {
    let Some(mut world) = object(host.get(&k.world)) else {
        return false;
    };
    let Some(mut defs) = object(host.get(&k.defs)) else {
        return false;
    };
    arsenal.call(&k.idle_recall, &[]);
    let vid = id.to_variant();
    let rules = rules_of(arsenal, k).to_variant();
    let had = dictionary(host, &k.rules_map).and_then(|m| m.get(&vid));
    if had.as_ref() != Some(&rules) {
        let map = host.get(&k.rules_map);
        if had.is_some() {
            world.call(&k.remove_player, std::slice::from_ref(&vid));
            map.call("erase", std::slice::from_ref(&vid));
        }
        if !world_call(&mut world, &k.add_player, &[vid.clone(), rules.clone()]) {
            return false;
        }
        map.call("set", &[vid.clone(), rules]);
        if let Ok(seated) = host.get(&k.seated).try_to::<Callable>()
            && seated.is_valid()
        {
            seated.call(std::slice::from_ref(&vid));
        }
    }
    let mut held: Vec<f64> = Vec::new();
    if let Some(slots) = dictionary(arsenal, &k.slots) {
        for (number, slot) in slots.iter_shared() {
            if let Some(slot) = object(slot) {
                held_into(&mut held, &mut defs, num(&number), false, &slot, k);
            }
        }
    }
    if let Some(shelf) = dictionary(arsenal, &k.shelf) {
        for (number, pieces) in shelf.iter_shared() {
            let Ok(pieces) = pieces.try_to::<AnyArray>() else {
                continue;
            };
            for piece in pieces.iter_shared() {
                if let Some(slot) = object(piece) {
                    held_into(&mut held, &mut defs, num(&number), true, &slot, k);
                }
            }
        }
    }
    let sent = host
        .get(&k.sent)
        .try_to::<AnyArray>()
        .map_or(0, |a| a.len());
    let known = defs
        .get(&k.defs)
        .try_to::<AnyArray>()
        .map_or(0, |a| a.len());
    if sent != known && !super::tuned::send_defs(host, arsenal) {
        return false;
    }
    let held = PackedFloat64Array::from(&held[..]);
    if !world_call(&mut world, &k.set_held, &[vid.clone(), held.to_variant()]) {
        return false;
    }
    let Some(mut ammo) = object(arsenal.get(&k.ammo)) else {
        return false;
    };
    if let Ok(own) = ammo.call(&k.pools, &[]).try_to::<AnyArray>() {
        for pool in own.iter_shared() {
            defs.call(&k.pool_of, &[pool]);
        }
    }
    let mut pools: Vec<i64> = Vec::new();
    if let Ok(all) = defs.get(&k.pools).try_to::<AnyArray>() {
        for pool in all.iter_shared() {
            pools.push(num(&ammo.call(&k.count, std::slice::from_ref(&pool))) as i64);
            pools.push(num(&ammo.call(&k.cap, std::slice::from_ref(&pool))) as i64);
        }
    }
    let pools = PackedInt64Array::from(&pools[..]);
    let mut row = clocks(arsenal, k);
    if let Ok(rig_out) = host.get(&k.rig_out).try_to::<Callable>()
        && rig_out.is_valid()
    {
        row = rig_out
            .call(&[vid.clone(), row.to_variant()])
            .try_to()
            .unwrap_or(row);
    }
    if !world_call(&mut world, &k.set_pools, &[vid.clone(), pools.to_variant()])
        || !world_call(&mut world, &k.set_clocks, &[vid.clone(), row.to_variant()])
    {
        return false;
    }
    world.call(&k.set_disabled, &[vid.clone(), arsenal.get(&k.disabled)]);
    let held = arsenal.get(&k.holds_fire).try_to::<bool>().unwrap_or(false);
    world.call(&k.set_holds_fire, &[vid.clone(), held.to_variant()]);
    // From here on one script write to the arsenal reports it stale.
    let revision = arsenal.get(&k.revision_box);
    write(arsenal, &k.lane_dirty, false);
    arsenal.call(&k.table_is, &[host.to_variant(), vid]);
    revision.call("set", &[1.to_variant(), true.to_variant()]);
    true
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimWeaponSeat {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimWeaponSeat {
    /// Whether `arsenal` shoots with the spread rules and tick rate the world was given.
    #[func]
    fn same_rules(&self, host: Gd<Object>, arsenal: Gd<Object>) -> bool {
        super::tuned::same_rules(&host, &arsenal)
    }

    /// Gives the world the spread rules of `arsenal`.
    #[func]
    fn send_spread(&self, mut host: Gd<Object>, arsenal: Gd<Object>) {
        super::tuned::send_spread(&mut host, &arsenal);
    }

    /// Sends the rows of the weapons a tuning edit changed.
    #[func]
    fn resend_tuned(&self, mut host: Gd<Object>) {
        crate::calls::hit("GSSimWeaponSeat.resend_tuned");
        super::tuned::resend_tuned(&mut host);
    }

    /// `GSWeaponNativeWorld.read_back`: the world writes what its turns changed into the arsenals; a player it could
    /// not, and one whose weapon runs its own script, is marked stale.
    #[func]
    fn read_back(&self, mut host: Gd<Object>) {
        crate::calls::hit("GSSimWeaponSeat.read_back");
        KEYS.with(|k| {
            let Some(mut world) = object(host.get(&k.world)) else {
                return;
            };
            let Some(defs) = object(host.get(&k.defs)) else {
                return;
            };
            let args = [
                host.get(&k.arsenals),
                defs.get(&k.defs),
                defs.get(&k.pools),
                host.to_variant(),
                host.get("rig_in"),
            ];
            let left: PackedInt64Array = world
                .call("write_back", &args)
                .try_to()
                .unwrap_or_default();
            for &id in left.as_slice() {
                let why = format!(
                    "a native turn left player {id} with a weapon the catalogue cannot make: the script's weapons stand"
                );
                host.call(&k.say_once, &[GString::from(&why).to_variant()]);
                host.call("lane_stale", &[id.to_variant()]);
            }
            let scripted: PackedInt64Array = world
                .call("scripted", &[])
                .try_to()
                .unwrap_or_default();
            for &id in scripted.as_slice().iter().step_by(2) {
                host.call("lane_stale", &[id.to_variant()]);
            }
        });
    }

    /// Sends over every arsenal marked stale; one gs-sim refuses goes back to the script.
    #[func]
    fn refresh(&self, mut host: Gd<Object>) {
        crate::calls::hit("GSSimWeaponSeat.refresh");
        KEYS.with(|k| {
            let ids: Vec<i64> = match dictionary(&host, &k.stale) {
                Some(stale) => stale
                    .iter_shared()
                    .filter_map(|(id, _)| id.try_to().ok())
                    .collect(),
                None => return,
            };
            host.get(&k.stale).call("clear", &[]);
            for id in ids {
                let vid = id.to_variant();
                let arsenal = dictionary(&host, &k.arsenals)
                    .and_then(|a| a.get(&vid))
                    .and_then(object);
                let Some(mut arsenal) = arsenal else {
                    host.call(&k.unseat, &[vid]);
                    continue;
                };
                if !send(&mut host, id, &mut arsenal, k) {
                    let why = format!(
                        "gs-sim refused an arsenal (player {id}): the script takes its turns"
                    );
                    host.call(&k.say_once, &[GString::from(&why).to_variant()]);
                    host.call(&k.unseat, &[vid]);
                }
            }
        });
    }
}
