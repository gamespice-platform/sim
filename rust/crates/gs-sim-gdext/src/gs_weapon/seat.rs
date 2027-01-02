//! GSWeaponNativeWorld seats, revisions and row transfers.

use crate::names::{names, write};
use godot::builtin::{AnyArray, AnyDictionary, VariantType};
use godot::prelude::*;

names!(Keys {
    stale = "_stale", arsenals = "_arsenals", rules_map = "_rules", sent = "_sent", unseat,
    say_once = "_say_once", seated, rig_out, world, defs, pools, pool_of, number,
    tick_rate, max_slots, slot_capacity, fire_buffer_seconds, auto_switch_on_empty,
    remove_player, add_player, set_held, set_pools, set_clocks, set_disabled, disabled, set_holds_fire, holds_fire,
    slots = "_slots", shelf = "_shelf", ammo = "_ammo", count, cap, def, magazine, fire_mode_index, behaviour, state,
    revision_box = "_revision_box", lane_dirty = "_lane_dirty",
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

#[cfg(feature = "world")]
fn world_native(world: &Gd<Object>) -> Option<Gd<crate::world::GSSimWorld>> {
    world.clone().try_cast().ok()
}

fn world_call(world: &mut Gd<Object>, method: &StringName, args: &[Variant]) -> bool {
    #[cfg(feature = "world")]
    if let Some(mut world) = world_native(world) {
        let id = args[0].to::<i64>();
        let mut native = world.bind_mut();
        return match method.to_string().as_str() {
            "add_player" => native.add_player(id, args[1].to()),
            "set_held" => native.set_held(id, args[1].to()),
            "set_clocks" => native.set_clocks(id, args[1].to()),
            "set_pools" => native.set_pools(id, args[1].to()),
            "set_disabled" => native.set_disabled(id, args[1].to()),
            "set_holds_fire" => native.set_holds_fire(id, args[1].to()),
            "remove_player" => native.remove_player(id),
            _ => false,
        };
    }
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
    rows.push(super::definitions::number(defs, &def) as f64);
    rows.push(num(&slot.get(&k.magazine)));
    rows.push(num(&slot.get(&k.fire_mode_index)));
    let state = object(slot.get(&k.behaviour))
        .and_then(|b| super::loan::state(&b).try_to::<AnyDictionary>().ok());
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
    let capacity = arsenal
        .get("carry")
        .try_to::<Gd<Object>>()
        .map_or(1, |carry| carry.get("slot_capacity").to::<i64>());
    rules.set("slot_capacity", capacity);
    rules.set("fire_buffer_seconds", &arsenal.get(&k.fire_buffer_seconds));
    rules.set(
        "auto_switch_on_empty",
        &arsenal.get(&k.auto_switch_on_empty),
    );
    let limit = super::carry::capacity(arsenal).to_variant();
    if num(&limit).is_finite() {
        rules.set("capacity", &limit);
    }
    rules
}

static HOST: crate::stock::Stock = crate::stock::Stock::new(
    "gs_weapon_native_world.gd",
    &["lane_stale", "unseat", "seat", "_say_once"],
);

pub(crate) fn lane_stale(host: &mut Gd<Object>, id: i64) {
    if !HOST.extends(host) || HOST.own(host) & 1 != 0 {
        host.call("lane_stale", vslice![id]);
        return;
    }
    if host.get("_arsenals").to::<AnyDictionary>().contains_key(id) {
        host.get("_stale").call("set", vslice![id, true]);
    }
}

pub(crate) fn unseat(host: &mut Gd<Object>, id: i64) {
    if !HOST.extends(host) || HOST.own(host) & 2 != 0 {
        host.call("unseat", vslice![id]);
        return;
    }
    let mut arsenals = host.get("_arsenals").to::<AnyDictionary>();
    let Some(arsenal) = arsenals.get(id) else {
        return;
    };
    let mut boxes = host.get("_boxes").to::<AnyDictionary>();
    if let Ok(mut arsenal) = arsenal.try_to::<Gd<Object>>()
        && let Some(before) = boxes.get(id).and_then(|v| v.try_to::<VarArray>().ok())
    {
        let mut revision = arsenal.get("_revision_box").to::<VarArray>();
        revision.set(1, &false.to_variant());
        super::lanes::table(&mut arsenal, &before.at(1), before.at(2).to());
        arsenal.set("_lane_dirty", &true.to_variant());
    }
    let mut rules = host.get("_rules").to::<AnyDictionary>();
    if rules.contains_key(id)
        && let Some(mut world) = object(host.get("world"))
    {
        world_call(&mut world, &"remove_player".into(), vslice![id]);
    }
    arsenals.remove(id);
    boxes.remove(id);
    rules.remove(id);
    host.get("_stale").to::<AnyDictionary>().remove(id);
}

pub(crate) fn seat(host: &mut Gd<Object>, id: i64, arsenal: &Gd<Object>) -> bool {
    if !HOST.extends(host) || HOST.own(host) & 4 != 0 {
        return host.call("seat", vslice![id, *arsenal]).booleanize();
    }
    if host.get("world").is_nil() || !arsenal.get("_ready_for_use").booleanize() {
        return false;
    }
    let Some(script) = arsenal.get_script() else {
        return false;
    };
    if !script
        .get_path()
        .to_string()
        .ends_with("/gs_weapon_arsenal.gd")
    {
        host.call(
            "_say_once",
            vslice![GString::from(
                format!(
                    "{} extends GSWeaponArsenal: its owners keep the script turn",
                    script.get_path()
                )
                .as_str()
            )],
        );
        return false;
    }
    let arsenals = host.get("_arsenals").to::<AnyDictionary>();
    if !arsenals.is_empty() && !super::tuned::same_rules(host, arsenal) {
        host.call("_say_once",vslice!["an arsenal with other spread rules or tick rate than the rest keeps the script turn"]);
        return false;
    }
    if arsenals.is_empty() {
        super::tuned::send_spread(host, arsenal)
    }
    if arsenals.contains_key(id) {
        unseat(host, id)
    }
    host.get("_arsenals").call("set", vslice![id, *arsenal]);
    let revision = arsenal.get("_revision_box").to::<VarArray>();
    let mut before = VarArray::new();
    for value in revision.iter_shared().skip(1) {
        before.push(&value)
    }
    host.get("_boxes").call("set", vslice![id, before]);
    host.get("_stale").call("set", vslice![id, true]);
    true
}

fn send(host: &mut Gd<Object>, id: i64, arsenal: &mut Gd<Object>, k: &Keys) -> bool {
    let Some(mut world) = object(host.get(&k.world)) else {
        return false;
    };
    let Some(mut defs) = object(host.get(&k.defs)) else {
        return false;
    };
    super::loan::back(arsenal);
    let vid = id.to_variant();
    let rules = rules_of(arsenal, k).to_variant();
    let had = dictionary(host, &k.rules_map).and_then(|m| m.get(&vid));
    if had.as_ref() != Some(&rules) {
        let map = host.get(&k.rules_map);
        if had.is_some() {
            world_call(&mut world, &k.remove_player, std::slice::from_ref(&vid));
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
    let Some(ammo) = object(arsenal.get(&k.ammo)) else {
        return false;
    };
    let mut own = ammo
        .get("_pools")
        .to::<VarDictionary>()
        .keys_array()
        .iter_shared()
        .map(|pool| pool.to::<StringName>())
        .collect::<Vec<_>>();
    own.sort_by_key(|pool| pool.to_string());
    for pool in own {
        super::definitions::pool_of(&mut defs, &pool);
    }
    let mut pools: Vec<i64> = Vec::new();
    for pool in defs.get(&k.pools).to::<Array<StringName>>().iter_shared() {
        let (count, cap) = super::carry::counts(arsenal, &pool);
        pools.extend([count, cap]);
    }
    let pools = PackedInt64Array::from(&pools[..]);
    let mut row = clocks(arsenal, k);
    if let Ok(rig_out) = host.get(&k.rig_out).try_to::<Callable>()
        && rig_out.is_valid()
    {
        #[cfg(all(
            feature = "world",
            feature = "present",
            feature = "players",
            feature = "motor"
        ))]
        let native = crate::fc_tick::gun_turn::weapon_rows::rig_out(&rig_out, id, row.clone());
        #[cfg(not(all(
            feature = "world",
            feature = "present",
            feature = "players",
            feature = "motor"
        )))]
        let native: Option<PackedFloat64Array> = None;
        row = native.unwrap_or_else(|| rig_out.call(vslice![id, row]).try_to().unwrap_or(row));
    }
    if !world_call(&mut world, &k.set_pools, &[vid.clone(), pools.to_variant()])
        || !world_call(&mut world, &k.set_clocks, &[vid.clone(), row.to_variant()])
    {
        return false;
    }
    world_call(
        &mut world,
        &k.set_disabled,
        &[vid.clone(), arsenal.get(&k.disabled)],
    );
    let held = arsenal
        .get(&k.holds_fire)
        .try_to_relaxed::<bool>()
        .unwrap_or(false);
    world_call(
        &mut world,
        &k.set_holds_fire,
        &[vid.clone(), held.to_variant()],
    );
    // From here on one script write to the arsenal reports it stale.
    let revision = arsenal.get(&k.revision_box);
    write(arsenal, &k.lane_dirty, false);
    super::lanes::table(arsenal, &host.to_variant(), id);
    revision.to::<VarArray>().set(1, &true.to_variant());
    true
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimWeaponSeat {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimWeaponSeat {
    #[func]
    fn seat(mut host: Gd<Object>, id: i64, arsenal: Gd<Object>) -> bool {
        let _entered = crate::stock::entered(&host, "seat");
        seat(&mut host, id, &arsenal)
    }
    #[func]
    fn unseat(mut host: Gd<Object>, id: i64) {
        let _entered = crate::stock::entered(&host, "unseat");
        unseat(&mut host, id)
    }
    #[func]
    fn lane_stale(mut host: Gd<Object>, id: i64) {
        let _entered = crate::stock::entered(&host, "lane_stale");
        lane_stale(&mut host, id)
    }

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
    pub(crate) fn resend_tuned(&self, mut host: Gd<Object>) {
        crate::calls::hit("GSSimWeaponSeat.resend_tuned");
        super::tuned::resend_tuned(&mut host);
    }

    /// `GSWeaponNativeWorld.read_back`: the world writes what its turns changed into the arsenals; a player it could
    /// not, and one whose weapon runs its own script, is marked stale.
    #[func]
    pub(crate) fn read_back(&self, mut host: Gd<Object>) {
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
            #[cfg(feature="world")]
            let native=world_native(&world);
            #[cfg(feature="world")]
            let left=if let Some(native)=native.as_ref(){
                crate::world::GSSimWorld::write_back(native.clone(),args[0].to(),args[1].to(),args[2].to(),host.clone(),args[4].to())
            }else{world.call("write_back",&args).try_to().unwrap_or_default()};
            #[cfg(not(feature="world"))]
            let left:PackedInt64Array=world.call("write_back",&args).try_to().unwrap_or_default();
            for &id in left.as_slice() {
                let why = format!(
                    "a native turn left player {id} with a weapon the catalogue cannot make: the script's weapons stand"
                );
                host.call(&k.say_once, &[GString::from(&why).to_variant()]);
                lane_stale(&mut host,id);
            }
            #[cfg(feature="world")]
            let scripted=native.map_or_else(||world.call("scripted",&[]).try_to().unwrap_or_default(),|native|native.bind().scripted());
            #[cfg(not(feature="world"))]
            let scripted:PackedInt64Array=world.call("scripted",&[]).try_to().unwrap_or_default();
            for &id in scripted.as_slice().iter().step_by(2) {
                lane_stale(&mut host,id);
            }
        });
    }

    /// Sends over every arsenal marked stale; one gs-sim refuses goes back to the script.
    #[func]
    pub(crate) fn refresh(&self, mut host: Gd<Object>) {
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
                    unseat(&mut host, id);
                    continue;
                };
                if !send(&mut host, id, &mut arsenal, k) {
                    let why = format!(
                        "gs-sim refused an arsenal (player {id}): the script takes its turns"
                    );
                    host.call(&k.say_once, &[GString::from(&why).to_variant()]);
                    unseat(&mut host, id);
                }
            }
        });
    }
}
