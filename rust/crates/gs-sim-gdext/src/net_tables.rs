//! `GSSimNetTables`: what the tick and the snapshot ask of gs-net's own tables, the entity registry, the settings and
//! the per-peer budget. The tables stay on the script objects; a list that went stale is rebuilt there, once a change.

mod snapshots;
use crate::game_frame::{float, num, obj};
use crate::net_glue::{at, empty_like, flag, int, len, prop, whole};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Script, Time};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetTables {}

/// The statics `GSNetRegistry` compares its lists against.
const STATICS: &str = "res://addons/gs_net/replication/gs_net_behaviour_statics.gd";

/// Which behaviours define `_net_simulate`, and which entities answer `can_simulate` themselves.
static BEHAVIOUR: Stock = Stock::new("gs_net_behaviour.gd", &["_net_simulate"]);
static IDENTITY: Stock = Stock::new("gs_net_identity.gd", &["can_simulate"]);

/// What an unlimited budget answers: a megabyte is no limit for one tick.
const UNLIMITED: i64 = 1 << 20;

thread_local! {
    static HELD_STATICS: std::cell::RefCell<Option<Gd<Script>>> = const { std::cell::RefCell::new(None) };
}

fn statics(name: &str) -> i64 {
    HELD_STATICS.with_borrow_mut(|held| {
        if held.is_none() {
            *held = godot::tools::try_load::<Script>(STATICS).ok();
        }
        held.as_ref().map_or(-1, |script| int(&script.get(name)))
    })
}

fn put(of: &mut Gd<Object>, name: &str, value: i64) {
    of.set(name, &value.to_variant());
}

fn live(held: &Variant) -> bool {
    held.try_to::<Gd<Object>>()
        .is_ok_and(|held| held.is_instance_valid())
}

fn all_live(list: &Variant) -> bool {
    (0..len(list)).all(|i| live(&at(list, i)))
}

/// `GSNetConfig.ticks_per_snapshot`.
pub(crate) fn ticks_per_snapshot(config: &Gd<Object>) -> i64 {
    (whole(config, "tick_rate") / whole(config, "snapshot_rate").max(1)).max(1)
}

/// `GSNetConfig.entity_cap`: the tighter of the two limits, 0 being none on either.
pub(crate) fn entity_cap(config: &Gd<Object>) -> i64 {
    let named = whole(config, "max_entities_per_snapshot");
    let tracked = whole(config, "max_tracked_entities");
    match (named <= 0, tracked <= 0) {
        (true, _) => tracked.max(0),
        (false, true) => named,
        (false, false) => named.min(tracked),
    }
}

/// `GSNetConfig.snapshot_part_cap`; [param wire] is the most the wire can number.
pub(crate) fn part_cap(config: &Gd<Object>, wire: i64) -> i64 {
    match whole(config, "max_snapshot_parts") {
        asked if asked <= 0 => wire,
        asked => asked.min(wire),
    }
}

/// `GSNetRegistry.get_identity`: null for an id nothing holds. One freed without being unregistered is dropped here.
pub(crate) fn identity(registry: &mut Gd<Object>, net_id: &Variant) -> Variant {
    let Ok(mut table) = registry.get("_by_id").try_to::<VarDictionary>() else {
        return Variant::nil();
    };
    let Some(held) = table.get(net_id) else {
        return Variant::nil();
    };
    if live(&held) {
        return held;
    }
    if !held.is_nil() {
        let _ = table.remove(net_id);
        registry.set("_all_dirty", &true.to_variant());
        let changes = whole(registry, "_changes") + 1;
        put(registry, "_changes", changes);
    }
    Variant::nil()
}

/// `GSNetRegistry.all`.
pub(crate) fn all(registry: &mut Gd<Object>) -> Variant {
    if !flag(registry, "_all_dirty") {
        let kept = registry.get("_all");
        if all_live(&kept) {
            return kept;
        }
    }
    list_all(registry)
}

/// [`all`]'s list made again (a new array: a caller may still walk the old one), without the entities that were freed.
fn list_all(registry: &mut Gd<Object>) -> Variant {
    let out = empty_like(&registry.get("_all"));
    if let Ok(mut table) = registry.get("_by_id").try_to::<VarDictionary>() {
        let mut stale = Vec::new();
        for (net_id, held) in table.iter_shared() {
            if live(&held) {
                out.call("append", &[held]);
            } else {
                stale.push(net_id);
            }
        }
        for net_id in &stale {
            let _ = table.remove(net_id);
        }
        if !stale.is_empty() {
            let changes = whole(registry, "_changes") + stale.len() as i64;
            put(registry, "_changes", changes);
        }
    }
    registry.set("_all", &out);
    registry.set("_all_dirty", &false.to_variant());
    out
}

/// `GSNetRegistry.predicted`: the entities the local peer predicts.
pub(crate) fn predicted(registry: &mut Gd<Object>) -> Variant {
    if !flag(registry, "_all_dirty")
        && whole(registry, "_predicted_at") == whole(registry, "_changes")
        && whole(registry, "_predicted_version") == statics("predicted_version")
    {
        let kept = registry.get("_predicted");
        if all_live(&kept) {
            return kept;
        }
    }
    let out = empty_like(&registry.get("_predicted"));
    let everyone = all(registry);
    for i in 0..len(&everyone) {
        let entity = at(&everyone, i);
        if prop(&entity, "predicted").booleanize() {
            out.call("append", &[entity]);
        }
    }
    registry.set("_predicted", &out);
    let changes = whole(registry, "_changes");
    put(registry, "_predicted_at", changes);
    put(registry, "_predicted_version", statics("predicted_version"));
    out
}

/// Those of [param everyone] with a behaviour that defines `_net_simulate`, in the same order: asking the rest is a call
/// each per tick for nothing. Kept until an entity or its behaviours change.
pub(crate) fn simulated(registry: &mut Gd<Object>, everyone: &Variant) -> Variant {
    if whole(registry, "_simulated_at") == whole(registry, "_changes")
        && whole(registry, "_simulated_layout") == statics("layout_version")
    {
        return registry.get("_simulated");
    }
    let out = empty_like(&registry.get("_simulated"));
    for i in 0..len(everyone) {
        let held = at(everyone, i);
        let Ok(mut entity) = held.try_to::<Gd<Object>>() else {
            continue;
        };
        let behaviours = entity.get("behaviours");
        let own = empty_like(&entity.get("simulate_behaviours"));
        for b in 0..len(&behaviours) {
            let behaviour = at(&behaviours, b);
            if behaviour.try_to::<Gd<Object>>().is_ok_and(|of| {
                #[cfg(feature = "vehicle")]
                if crate::gs_net::vehicle::handles(&of) {
                    return true;
                }
                !of.get("net_work").is_nil() || BEHAVIOUR.own(&of) != 0
            }) {
                own.call("append", &[behaviour]);
            }
        }
        entity.set("simulate_behaviours", &own);
        let asks = IDENTITY.own(&entity) != 0;
        entity.set("asks_simulate", &asks.to_variant());
        if len(&own) > 0 {
            out.call("append", &[held]);
        }
    }
    registry.set("_simulated", &out);
    let changes = whole(registry, "_changes");
    put(registry, "_simulated_at", changes);
    put(registry, "_simulated_layout", statics("layout_version"));
    out
}

/// `GSNetManager._observer_for`: the first live entity [param peer] owns, or null.
pub(crate) fn observer(manager: &Gd<Object>, peer: &Variant) -> Variant {
    let Some(mut registry) = obj(manager, "registry") else {
        return Variant::nil();
    };
    let owned = registry
        .get("_by_owner")
        .call("get", std::slice::from_ref(peer));
    if owned.is_nil() {
        return Variant::nil();
    }
    // Copied: a freed entity leaves the table as it is found.
    let ids: Vec<Variant> = (0..len(&owned)).map(|i| at(&owned, i)).collect();
    ids.iter()
        .map(|id| identity(&mut registry, id))
        .find(|held| !held.is_nil())
        .unwrap_or_else(Variant::nil)
}

/// `GSNetMessageRegistry.peer_supports`.
pub(crate) fn peer_supports(messages: &Gd<Object>, peer: &Variant, feature: i64) -> bool {
    let row = messages
        .get("_peers")
        .call("get", std::slice::from_ref(peer));
    let Ok(row) = row.try_to::<AnyDictionary>() else {
        return false;
    };
    let said = row.get("features").map_or(0, |bits| int(&bits));
    said & feature == feature
}

/// A peer's first record, of the class `GSNetBudget` declares for it.
fn new_record(budget: &Gd<Object>, peer: &Variant) -> Option<Gd<Object>> {
    let mut class = crate::stock::constant(budget, "PeerBudget")?
        .try_to::<Gd<Object>>()
        .ok()?;
    let row = class.call("new", std::slice::from_ref(peer));
    budget
        .get("_peers")
        .call("set", &[peer.clone(), row.clone()]);
    row.try_to::<Gd<Object>>().ok()
}

/// `GSNetBudget.record`: the peer's record, its counters read back from the core first when that holds newer ones.
pub(crate) fn record(budget: &mut Gd<Object>, peer: &Variant) -> Option<Gd<Object>> {
    let held = budget.get("_peers").call("get", std::slice::from_ref(peer));
    let Ok(mut row) = held.try_to::<Gd<Object>>() else {
        return new_record(budget, peer);
    };
    let Some(mut ledger) = obj(&row, "_ledger") else {
        return Some(row);
    };
    let kept = if let Ok(native) = ledger.clone().try_cast::<crate::net_core::GSSimNetCore>() {
        native.bind().export_ledger(int(peer))
    } else {
        ledger
            .call("export_ledger", std::slice::from_ref(peer))
            .try_to::<PackedFloat64Array>()
            .unwrap_or_default()
    };
    row.set("_ledger", &Variant::nil());
    if let &[
        bytes,
        packets,
        started,
        byte_rate,
        packet_rate,
        starved,
        total,
        was,
    ] = kept.as_slice()
    {
        put(&mut row, "bytes_this_second", bytes as i64);
        put(&mut row, "packets_this_second", packets as i64);
        put(&mut row, "window_started_ms", started as i64);
        row.set("bytes_per_sec", &byte_rate.to_variant());
        row.set("packets_per_sec", &packet_rate.to_variant());
        put(&mut row, "starved_this_tick", starved as i64);
        put(&mut row, "total_starved", total as i64);
        row.set("was_starving", &(was != 0.0).to_variant());
    }
    Some(row)
}

/// `GSNetBudget.for_peer`: the record with its two dictionaries current as well.
pub(crate) fn for_peer(budget: &mut Gd<Object>, peer: &Variant) -> Option<Gd<Object>> {
    let mut row = record(budget, peer)?;
    if let Some(mut core) = obj(&row, "_native") {
        let accumulators = row.get("accumulators");
        let starved = row.get("starved_ticks");
        if let Ok(mut native) = core.clone().try_cast::<crate::net_core::GSSimNetCore>() {
            native
                .bind_mut()
                .export_budget(int(peer), accumulators, starved);
        } else {
            core.call("export_budget", &[peer.clone(), accumulators, starved]);
        }
        row.set("_native", &Variant::nil());
    }
    Some(row)
}

/// Rolls the one-second window when it expired. A hard window, not a token bucket: this shares bandwidth between
/// entities, it does not shape a link.
fn roll_window(budget: &Gd<Object>, row: &mut Gd<Object>) {
    let set = whole(budget, "snapshot_now_ms");
    let now = if set >= 0 {
        set
    } else {
        Time::singleton().get_ticks_msec() as i64
    };
    let elapsed = now - whole(row, "window_started_ms");
    if elapsed < 1000 {
        return;
    }
    let seconds = elapsed as f64 / 1000.0;
    let bytes = whole(row, "bytes_this_second") as f64 / seconds;
    let packets = whole(row, "packets_this_second") as f64 / seconds;
    row.set("bytes_per_sec", &bytes.to_variant());
    row.set("packets_per_sec", &packets.to_variant());
    put(row, "bytes_this_second", 0);
    put(row, "packets_this_second", 0);
    put(row, "window_started_ms", now);
}

fn limit(budget: &Gd<Object>, name: &str) -> i64 {
    obj(budget, "config").map_or(0, |config| whole(&config, name))
}

/// `GSNetBudget.remaining`.
pub(crate) fn remaining(budget: &mut Gd<Object>, peer: &Variant) -> i64 {
    let most = limit(budget, "per_client_budget");
    if most <= 0 {
        return UNLIMITED;
    }
    let Some(mut row) = record(budget, peer) else {
        return most;
    };
    roll_window(budget, &mut row);
    (most - whole(&row, "bytes_this_second")).max(0)
}

/// `GSNetBudget.note_packet`.
pub(crate) fn note_packet(budget: &mut Gd<Object>, peer: &Variant, bytes: i64) {
    let Some(mut row) = record(budget, peer) else {
        return;
    };
    roll_window(budget, &mut row);
    let packets = whole(&row, "packets_this_second") + 1;
    put(&mut row, "packets_this_second", packets);
    let sent = whole(&row, "bytes_this_second") + bytes;
    put(&mut row, "bytes_this_second", sent);
}

/// `GSNetBudget.begin_tick`: clears the starvation count, and has the script log when a peer starts or stops starving.
pub(crate) fn begin_tick(budget: &mut Gd<Object>, peer: &Variant) {
    let Some(mut row) = record(budget, peer) else {
        return;
    };
    let starved = whole(&row, "starved_this_tick");
    let starving = starved > 0;
    if starving != flag(&row, "was_starving") {
        let most = limit(budget, "per_client_budget");
        budget.call(
            "log_starving",
            &[
                peer.clone(),
                starving.to_variant(),
                starved.to_variant(),
                row.get("bytes_this_second"),
                most.to_variant(),
                row.get("total_starved"),
            ],
        );
        row.set("was_starving", &starving.to_variant());
    }
    put(&mut row, "starved_this_tick", 0);
}

/// [param candidates] by [param values], highest first, ties as they came: one integer sort of the value's bits,
/// inverted, with the index in the lowest ones.
fn ordered(candidates: &Variant, values: &[f64]) -> Variant {
    let out = empty_like(candidates);
    let mut index_bits = 1;
    while (1_usize << index_bits) < values.len() {
        index_bits += 1;
    }
    let low = (1_i64 << index_bits) - 1;
    let mut keys: Vec<i64> = values
        .iter()
        .enumerate()
        .map(|(i, value)| ((i64::MAX - value.to_bits() as i64) & !low) | i as i64)
        .collect();
    keys.sort_unstable();
    for key in keys {
        out.call("append", &[at(candidates, key & low)]);
    }
    out
}

fn held_or(from: &VarDictionary, id: &Variant, otherwise: f64) -> f64 {
    from.get(id).map_or(otherwise, |held| float(&held))
}

/// `GSNetBudget.accumulate`: grows every candidate's priority and answers them in send order.
pub(crate) fn accumulate(
    budget: &mut Gd<Object>,
    peer: &Variant,
    candidates: &Variant,
    scores: &VarDictionary,
) -> Variant {
    let Some(row) = for_peer(budget, peer) else {
        return candidates.clone();
    };
    let (Ok(mut kept), Ok(mut starved)) = (
        row.get("accumulators").try_to::<VarDictionary>(),
        row.get("starved_ticks").try_to::<VarDictionary>(),
    ) else {
        return candidates.clone();
    };
    let patience = whole(budget, "starvation_ticks");
    let weight = num(budget, "starvation_weight");
    let mut values = Vec::with_capacity(len(candidates) as usize);
    for i in 0..len(candidates) {
        let Ok(entity) = at(candidates, i).try_to::<Gd<Object>>() else {
            values.push(0.0);
            continue;
        };
        let id = entity.get("net_id");
        let score = match scores.get(&id) {
            Some(score) => float(&score),
            None => num(&entity, "priority"),
        };
        let waited = starved.get(&id).map_or(0, |ticks| int(&ticks)) + 1;
        starved.set(&id, waited);
        let over = (waited - patience).max(0) as f64;
        let value = held_or(&kept, &id, 0.0) + score.max(0.0) + over * over * weight;
        kept.set(&id, value);
        values.push(value.max(0.0));
    }
    ordered(candidates, &values)
}

static INTEREST: Stock = Stock::new("gs_net_interest.gd", &["thins"]);

/// `interest.thins()`: whether `thin_into` drops anything at all.
fn thins(interest: &Variant) -> bool {
    let Ok(mut interest) = interest.try_to::<Gd<Object>>() else {
        return false;
    };
    let interest = &mut interest;
    if INTEREST.own(interest) != 0 {
        return interest.call("thins", &[]).booleanize();
    }
    whole(interest, "far_every") > 1
        && (num(interest, "far_distance") > 0.0 || interest.get("far_distance_by_tag").booleanize())
}

/// The entities the game's strategy wants `peer` sent, in order, within both caps.
pub(crate) fn ranked(
    manager: &Gd<Object>,
    peer: &Variant,
    identities: &Variant,
    context: &Variant,
) -> Variant {
    let Some(mut interest) = obj(manager, "interest") else {
        return identities.clone();
    };
    let observer = observer(manager, peer);
    let id = int(peer);
    let mut relevant =
        crate::net_interest::strategy::relevant(&mut interest, &observer, identities, id, context);
    if thins(&interest.to_variant()) {
        relevant =
            crate::net_interest::strategy::thin(&mut interest, &observer, &relevant, id, context);
    }
    let scores =
        crate::net_interest::strategy::scores(&mut interest, &observer, &relevant, context);
    let (Some(config), Some(mut budget)) = (obj(manager, "config"), obj(manager, "budget")) else {
        return relevant;
    };
    relevant = crate::net_interest::strategy::prioritise(
        &mut interest,
        &observer,
        &relevant,
        entity_cap(&config),
        context,
        id,
        &scores,
    );
    relevant = accumulate(&mut budget, peer, &relevant, &scores);
    let limit = whole(&config, "peer_send_budget");
    if limit <= 0 || len(&relevant) <= limit {
        return relevant;
    }
    // The first `limit`, and every later one the observer's owner owns; those left out keep their
    // accumulated priority and lead a later snapshot.
    let kept = empty_like(identities);
    let owner = if observer.is_nil() {
        -1
    } else {
        int(&prop(&observer, "owner_peer_id"))
    };
    for i in 0..len(&relevant) {
        let identity = at(&relevant, i);
        if i < limit || (owner > 0 && int(&prop(&identity, "owner_peer_id")) == owner) {
            kept.call("append", &[identity]);
        }
    }
    kept
}

#[godot_api]
impl GSSimNetTables {
    #[func]
    fn prepare_grid(mut interest: Gd<Object>, identities: Variant) {
        crate::calls::hit("GSSimNetTables.prepare_grid");
        crate::net_interest::strategy::prepare_grid(&mut interest, &identities);
    }

    #[func]
    fn grid_candidates(interest: Gd<Object>, observer: Variant, identities: Variant) -> Variant {
        crate::calls::hit("GSSimNetTables.grid_candidates");
        crate::net_interest::strategy::grid_candidates(&interest, &observer, &identities)
    }

    #[func]
    fn note_cap(interest: Gd<Object>, peer: i64, count: i64, cap: i64, context: Variant) {
        crate::calls::hit("GSSimNetTables.note_cap");
        crate::net_interest::cap_edge(&interest, peer, count, cap, &context);
    }

    /// `GSNetConfig.ticks_per_snapshot`.
    #[func]
    fn ticks_per_snapshot(config: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNetTables.ticks_per_snapshot");
        ticks_per_snapshot(&config)
    }

    /// `GSNetConfig.entity_cap`.
    #[func]
    fn entity_cap(config: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNetTables.entity_cap");
        entity_cap(&config)
    }

    /// `GSNetRegistry.get_identity`.
    #[func]
    fn identity(mut registry: Gd<Object>, net_id: i64) -> Variant {
        crate::calls::hit("GSSimNetTables.identity");
        identity(&mut registry, &net_id.to_variant())
    }

    /// `GSNetRegistry.all`.
    #[func]
    fn all(mut registry: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimNetTables.all");
        all(&mut registry)
    }

    /// `GSNetRegistry.predicted`.
    #[func]
    fn predicted(mut registry: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimNetTables.predicted");
        predicted(&mut registry)
    }

    /// `GSNetManager._observer_for`.
    #[func]
    fn observer(manager: Gd<Object>, peer: i64) -> Variant {
        crate::calls::hit("GSSimNetTables.observer");
        observer(&manager, &peer.to_variant())
    }

    /// `GSNetBudget.record`.
    #[func]
    fn record(mut budget: Gd<Object>, peer: i64) -> Variant {
        crate::calls::hit("GSSimNetTables.record");
        record(&mut budget, &peer.to_variant()).to_variant()
    }

    /// `GSNetBudget.for_peer`.
    #[func]
    fn for_peer(mut budget: Gd<Object>, peer: i64) -> Variant {
        crate::calls::hit("GSSimNetTables.for_peer");
        for_peer(&mut budget, &peer.to_variant()).to_variant()
    }

    /// Rolls the peer's one-second window if it ran out.
    #[func]
    fn roll(mut budget: Gd<Object>, peer: i64) {
        crate::calls::hit("GSSimNetTables.roll");
        if let Some(mut row) = record(&mut budget, &peer.to_variant()) {
            roll_window(&budget, &mut row);
        }
    }

    /// `GSNetBudget.remaining`.
    #[func]
    fn remaining(mut budget: Gd<Object>, peer: i64) -> i64 {
        crate::calls::hit("GSSimNetTables.remaining");
        remaining(&mut budget, &peer.to_variant())
    }

    /// `GSNetBudget.note_packet`.
    #[func]
    fn note_packet(mut budget: Gd<Object>, peer: i64, bytes: i64) {
        crate::calls::hit("GSSimNetTables.note_packet");
        note_packet(&mut budget, &peer.to_variant(), bytes);
    }

    /// `GSNetBudget.begin_tick`.
    #[func]
    fn begin_tick(mut budget: Gd<Object>, peer: i64) {
        crate::calls::hit("GSSimNetTables.begin_tick");
        begin_tick(&mut budget, &peer.to_variant());
    }

    /// `GSNetBudget.accumulate`.
    #[func]
    fn accumulate(
        mut budget: Gd<Object>,
        peer: i64,
        candidates: Variant,
        scores: VarDictionary,
    ) -> Variant {
        crate::calls::hit("GSSimNetTables.accumulate");
        accumulate(&mut budget, &peer.to_variant(), &candidates, &scores)
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetBudget {}

#[godot_api]
impl GSSimNetBudget {
    #[func(gd_self)]
    fn for_peer(this: Gd<Self>, peer_id: i64) -> Variant {
        for_peer(&mut this.upcast(), &peer_id.to_variant()).to_variant()
    }

    #[func(gd_self)]
    fn record(this: Gd<Self>, peer_id: i64) -> Variant {
        record(&mut this.upcast(), &peer_id.to_variant()).to_variant()
    }

    #[func(gd_self)]
    fn release_ledger(this: Gd<Self>, peer_id: i64) {
        let mut budget = this.upcast::<Object>();
        let peer = peer_id.to_variant();
        if budget
            .get("_peers")
            .call("has", std::slice::from_ref(&peer))
            .booleanize()
        {
            record(&mut budget, &peer);
        }
    }

    #[func(gd_self)]
    fn forget_peer(this: Gd<Self>, peer_id: i64) {
        this.upcast::<Object>()
            .get("_peers")
            .call("erase", &[peer_id.to_variant()]);
    }

    #[func(gd_self)]
    fn accumulate(
        this: Gd<Self>,
        peer_id: i64,
        candidates: Variant,
        scores: VarDictionary,
    ) -> Variant {
        accumulate(
            &mut this.upcast(),
            &peer_id.to_variant(),
            &candidates,
            &scores,
        )
    }

    #[func(gd_self)]
    fn note_sent(this: Gd<Self>, peer_id: i64, net_id: i64, bytes: i64) {
        let Some(mut row) = for_peer(&mut this.upcast(), &peer_id.to_variant()) else {
            return;
        };
        row.get("accumulators")
            .call("set", &[net_id.to_variant(), 0.0.to_variant()]);
        row.get("starved_ticks")
            .call("set", &[net_id.to_variant(), 0.to_variant()]);
        crate::net_glue::add(&mut row, "bytes_this_second", bytes);
    }

    #[func(gd_self)]
    fn note_starved(this: Gd<Self>, peer_id: i64) {
        if let Some(mut row) = record(&mut this.upcast(), &peer_id.to_variant()) {
            crate::net_glue::add(&mut row, "starved_this_tick", 1);
            crate::net_glue::add(&mut row, "total_starved", 1);
        }
    }

    #[func(gd_self)]
    fn can_spend(this: Gd<Self>, peer_id: i64, bytes: i64) -> bool {
        let mut budget = this.upcast::<Object>();
        let most = limit(&budget, "per_client_budget");
        if most <= 0 {
            return true;
        }
        let Some(mut row) = record(&mut budget, &peer_id.to_variant()) else {
            return false;
        };
        roll_window(&budget, &mut row);
        whole(&row, "bytes_this_second") + bytes <= most
    }

    #[func(gd_self)]
    fn remaining(this: Gd<Self>, peer_id: i64) -> i64 {
        remaining(&mut this.upcast(), &peer_id.to_variant())
    }

    #[func(gd_self)]
    fn can_send_packet(this: Gd<Self>, peer_id: i64) -> bool {
        let mut budget = this.upcast::<Object>();
        let most = limit(&budget, "per_client_packet_rate");
        if most <= 0 {
            return true;
        }
        let Some(mut row) = record(&mut budget, &peer_id.to_variant()) else {
            return false;
        };
        roll_window(&budget, &mut row);
        whole(&row, "packets_this_second") < most
    }

    #[func(gd_self)]
    fn note_packet(this: Gd<Self>, peer_id: i64, bytes: i64) {
        note_packet(&mut this.upcast(), &peer_id.to_variant(), bytes);
    }

    #[func(gd_self)]
    fn begin_tick(this: Gd<Self>, peer_id: i64) {
        begin_tick(&mut this.upcast(), &peer_id.to_variant());
    }
}
