//! gs-loadout's `GSPickupField` each tick: the pickups that come back, who stands in reach of one, and what a taker gets.
//! The field keeps its list, its switches and its Callables; the script is called for a pickup taken or put back.

use crate::any_dict::AnyPush as _;
use godot::builtin::AnyArray;
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use crate::deadlines::GSSimDeadlines;
use crate::names::{alive, names, read, read_array, write};
use crate::player_state::GSSimPlayerState;
use crate::stock::Stock;
use crate::weapon_reach::GSSimPickupReach;

names!(Keys {
    pickups = "_pickups",
    reach = "_reach",
    waits = "_waits",
    table_tick = "_table_tick",
    counted = "_collected",
    static_pickups,
    is_authority,
    wants_fn,
    tags_fn,
    available,
    require_tags,
    allow_wasteful_pickup,
    tick,
    take,
    ok,
    collected,
    append,
    sweep,
    reachers,
    takers_in,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The field's methods a game's own field may answer itself.
static FIELD: Stock = Stock::new(
    "gs_pickup_field.gd",
    &["tick", "sweep", "reachers", "takers_in"],
);
const TICK: u32 = 1;
const SWEEP: u32 = 1 << 1;
const REACHERS: u32 = 1 << 2;
const TAKERS_IN: u32 = 1 << 3;

#[godot_api(secondary)]
impl GSSimPickupReach {
    /// `GSPickupField.tick`: every pickup of `field` whose wait is over comes back; how many did.
    #[func]
    fn respawn(field: Gd<Object>, tick: i64) -> i64 {
        crate::calls::hit("GSSimPickupReach.respawn");
        KEYS.with(|k| put_back(&field, tick, k))
    }

    /// `GSPickupField.sweep`: `taker` at `at` takes what it can of `field`, appended to `out`.
    #[func]
    fn sweep_field(field: Gd<Object>, taker: i64, at: Vector3, tick: i64, out: AnyArray) {
        crate::calls::hit("GSSimPickupReach.sweep_field");
        KEYS.with(|k| {
            let out = out.to_variant();
            for pickup in take_all(&field, taker, at, tick, k) {
                out.call(&k.append, &[pickup]);
            }
        });
    }

    /// `GSPickupField.reachers`: which of `at` have any pickup of `field` in reach.
    #[func]
    fn reachers_of(field: Gd<Object>, at: PackedVector3Array, tick: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimPickupReach.reachers_of");
        KEYS.with(|k| in_reach(&field, at, tick, k))
    }

    /// `GSPickupField.takers_in`: the living players of `state`'s roster that may have a pickup of `field` in reach.
    #[func]
    fn takers_of(field: Gd<Object>, state: Gd<GSSimPlayerState>, tick: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimPickupReach.takers_of");
        KEYS.with(|k| named(&field, state, tick, k))
    }
}

/// A tick of `field`'s respawns: its own `tick` where a game's field has one.
pub(crate) fn respawn(field: &mut Gd<Object>, tick: i64) {
    KEYS.with(|k| {
        if FIELD.own(field) & TICK != 0 {
            field.call(&k.tick, &[tick.to_variant()]);
        } else {
            put_back(field, tick, k);
        }
    });
}

/// What `taker` at `at` took of `field` this tick.
pub(crate) fn sweep(field: &mut Gd<Object>, taker: i64, at: Vector3, tick: i64) -> Vec<Variant> {
    KEYS.with(|k| {
        if FIELD.own(field) & SWEEP == 0 {
            return take_all(field, taker, at, tick, k);
        }
        field
            .call(
                &k.sweep,
                &[taker.to_variant(), at.to_variant(), tick.to_variant()],
            )
            .try_to::<AnyArray>()
            .map_or_else(|_| Vec::new(), |swept| swept.iter_shared().collect())
    })
}

/// The places in `at` that have any pickup of `field` in reach.
pub(crate) fn reachers(
    field: &mut Gd<Object>,
    at: PackedVector3Array,
    tick: i64,
) -> PackedInt32Array {
    KEYS.with(|k| {
        if FIELD.own(field) & REACHERS == 0 {
            return in_reach(field, at, tick, k);
        }
        field
            .call(&k.reachers, &[at.to_variant(), tick.to_variant()])
            .try_to()
            .unwrap_or_default()
    })
}

/// The living players of `state` that may have a pickup of `field` in reach; `None` when the field cannot say.
pub(crate) fn takers(
    field: &mut Gd<Object>,
    state: Gd<GSSimPlayerState>,
    tick: i64,
) -> Option<PackedInt64Array> {
    KEYS.with(|k| {
        let ours: bool = read(field, &k.is_authority);
        if !ours || alive::<GSSimPickupReach>(field, &k.reach).is_none() {
            return None;
        }
        if FIELD.own(field) & TAKERS_IN == 0 {
            return Some(named(field, state, tick, k));
        }
        field
            .call(&k.takers_in, &[state.to_variant(), tick.to_variant()])
            .try_to()
            .ok()
    })
}

/// Rebuild the field in tree order, handing each respawn wait its new index.
pub(crate) fn refresh(field: &mut Gd<Object>) {
    static REFRESH: Stock = Stock::new(
        "gs_pickup_field.gd",
        &["refresh", "_collect", "_watch_waits"],
    );
    static PICKUP: Stock = Stock::new("gs_pickup.gd", &["set_tick_rate", "watch_wait"]);
    if !REFRESH.extends(field) || REFRESH.own(field) != 0 || !field.get("container_ref").is_nil() {
        field.call("refresh", &[]);
        return;
    }
    let Ok(root) = field.clone().try_cast::<Node>() else {
        return;
    };
    let mut pickups = field.get("_pickups").to::<AnyArray>();
    let old_waits = field.get("_waits");
    for value in pickups.iter_shared() {
        if let Ok(mut pickup) = value.try_to::<Gd<Object>>()
            && pickup.get("_waits") == old_waits
        {
            if PICKUP.own(&pickup) & 2 != 0 {
                pickup.call("watch_wait", vslice![Variant::nil(), -1]);
            } else {
                pickup.set("_waits", &Variant::nil());
                pickup.set("_wait_key", &(-1i64).to_variant());
            }
        }
    }
    pickups.clear();
    field.set("_table_tick", &(-1i64).to_variant());
    fn collect(node: &Gd<Node>, pickups: &mut AnyArray) {
        for child in node.get_children().iter_shared() {
            if PICKUP.extends(&child.clone().upcast::<Object>()) {
                pickups.push(&child.to_variant());
            }
            collect(&child, pickups);
        }
    }
    collect(&root, &mut pickups);
    let mut waits = old_waits
        .try_to::<Gd<GSSimDeadlines>>()
        .unwrap_or_else(|_| GSSimDeadlines::new_gd());
    waits.bind_mut().reset();
    field.set("_waits", &waits.to_variant());
    let rate = field.get("tick_rate").to::<i64>().max(1);
    for (index, value) in pickups.iter_shared().enumerate() {
        let mut pickup = value.to::<Gd<Object>>();
        let hooks = PICKUP.own(&pickup);
        if hooks & 1 != 0 {
            pickup.call("set_tick_rate", vslice![rate]);
        } else {
            pickup.set("_tick_rate", &rate.to_variant());
        }
        let key = index as i64;
        if hooks & 2 != 0 {
            pickup.call("watch_wait", vslice![waits, key]);
        } else {
            pickup.set("_waits", &waits.to_variant());
            pickup.set("_wait_key", &key.to_variant());
            let due = pickup.get("respawn_tick").to::<i64>();
            if due >= 0 {
                waits.bind_mut().set_due(key, due);
            }
        }
    }
}

/// The field's reach table, read again each tick or, with `static_pickups`, only after its list changed. A pickup freed
/// since keeps its place and is in nobody's reach.
fn table(field: &Gd<Object>, tick: i64, k: &Keys) -> Option<Gd<GSSimPickupReach>> {
    let mut reach = alive::<GSSimPickupReach>(field, &k.reach)?;
    let filled: i64 = read(field, &k.table_tick);
    if filled < 0 || (filled != tick && !read::<bool>(field, &k.static_pickups)) {
        reach.bind_mut().gather(read_array(field, &k.pickups));
        write(&mut field.clone(), &k.table_tick, tick);
    }
    Some(reach)
}

fn in_reach(field: &Gd<Object>, at: PackedVector3Array, tick: i64, k: &Keys) -> PackedInt32Array {
    table(field, tick, k).map_or_else(PackedInt32Array::new, |mut reach| {
        reach.bind_mut().reachers(at)
    })
}

fn named(field: &Gd<Object>, state: Gd<GSSimPlayerState>, tick: i64, k: &Keys) -> PackedInt64Array {
    table(field, tick, k).map_or_else(PackedInt64Array::new, |reach| {
        reach.bind().roster_takers(state)
    })
}

fn put_back(field: &Gd<Object>, tick: i64, k: &Keys) -> i64 {
    let Some(mut waits) = alive::<GSSimDeadlines>(field, &k.waits) else {
        return 0;
    };
    let mut due = waits.bind().due(tick).to_vec();
    if due.is_empty() {
        return 0;
    }
    // Declaration order. Picked first: a handler of `respawned` may refresh the field.
    due.sort_unstable();
    let pickups = read_array(field, &k.pickups);
    let mut back = Vec::with_capacity(due.len());
    for key in due {
        let held = usize::try_from(key).ok().and_then(|i| pickups.get(i));
        match held.filter(|p| p.try_to::<Gd<Node3D>>().is_ok()) {
            Some(pickup) => back.push(pickup),
            None => waits.bind_mut().clear(key),
        }
    }
    let tick = [tick.to_variant()];
    back.iter()
        .filter_map(|pickup| pickup.try_to::<Gd<Node3D>>().ok())
        .filter_map(|mut pickup| pickup.call(&k.tick, &tick).try_to::<bool>().ok())
        .filter(|&came| came)
        .count() as i64
}

/// Declaration order, which is the same on every machine. No borrow is held across the script's calls.
fn take_all(field: &Gd<Object>, taker: i64, at: Vector3, tick: i64, k: &Keys) -> Vec<Variant> {
    let Some(mut reach) = table(field, tick, k) else {
        return Vec::new();
    };
    let near = reach.bind_mut().within(at);
    if near.is_empty() {
        return Vec::new();
    }
    let mut field = field.clone();
    let ours: bool = read(&field, &k.is_authority);
    let id = taker.to_variant();
    let mut out = Vec::new();
    for &i in near.as_slice() {
        // A handler of `collected` may have refreshed the field.
        let Some(held) = read_array(&field, &k.pickups).get(i as usize) else {
            break;
        };
        let Ok(mut pickup) = held.try_to::<Gd<Node3D>>() else {
            continue;
        };
        if !read::<bool>(&pickup, &k.available) || !tags_allow(&field, &id, &pickup, k) {
            continue;
        }
        if !ours {
            // The client still reports what it is standing on, so a HUD can prompt.
            out.push(held);
            continue;
        }
        let wants: Option<Callable> = field.get(&k.wants_fn).try_to().ok();
        let wanted = wants
            .filter(Callable::is_valid)
            .is_none_or(|f| f.call(&[id.clone(), held.clone()]).booleanize());
        // The asked game may have freed it.
        if held.try_to::<Gd<Node3D>>().is_err()
            || (!wanted && !read::<bool>(&pickup, &k.allow_wasteful_pickup))
        {
            continue;
        }
        let result = pickup.call(
            &k.take,
            &[id.clone(), tick.to_variant(), wanted.to_variant()],
        );
        let took = result
            .try_to::<Gd<Object>>()
            .is_ok_and(|r| r.get(&k.ok).booleanize());
        if !took {
            continue;
        }
        let count: i64 = read(&field, &k.counted);
        write(&mut field, &k.counted, count + 1);
        out.push(held.clone());
        field.emit_signal(&k.collected, &[held, id.clone(), tick.to_variant()]);
    }
    out
}

/// Whether `taker` has one of the tags `pickup` asks for. Without a tag source, or an answer that is no list, anyone may.
fn tags_allow(field: &Gd<Object>, taker: &Variant, pickup: &Gd<Node3D>, k: &Keys) -> bool {
    let asked = read_array(pickup, &k.require_tags);
    if asked.is_empty() {
        return true;
    }
    let Ok(tags) = field.get(&k.tags_fn).try_to::<Callable>() else {
        return true;
    };
    if !tags.is_valid() {
        return true;
    }
    let Ok(held) = tags.call(std::slice::from_ref(taker)).try_to::<AnyArray>() else {
        return true;
    };
    asked.iter_shared().any(|tag| held.contains(&tag))
}
