//! `GSSimNetCore`'s send ledger over a `GSNetManager`: which peers are due, who watches for each and
//! what its input buffer measured, read here in one call rather than a script step a peer.

use godot::obj::InstanceId;
use godot::prelude::*;

use super::GSSimNetCore;

/// The first entity each peer owns, for as long as the registry's owners stay as they were.
#[derive(Default)]
pub(super) struct Observers {
    owners_at: i64,
    by_peer: std::collections::HashMap<i64, Option<InstanceId>>,
}

/// Whether [param peer_id] falls on this phase; a negative phase is every peer.
fn due(peer_id: i64, phase: i64, period: i64) -> bool {
    phase < 0 || period < 1 || peer_id.rem_euclid(period) == phase
}

/// What [param key] holds in [param from], when that is a live object.
fn object_in(from: &Variant, key: i64) -> Option<Gd<Object>> {
    let held = from.call("get", &[key.to_variant()]);
    let held = held.try_to::<Gd<Object>>().ok()?;
    held.is_instance_valid().then_some(held)
}

/// `GSNetInput.Buffer.take_lead_sample`: the least lead since the last call and its input tick.
fn take_lead(buffer: &mut Gd<Object>, no_lead: i64) -> (i64, i64) {
    let lead = buffer
        .get("_lead_min")
        .try_to_relaxed::<i64>()
        .unwrap_or(no_lead);
    if lead == no_lead {
        return (no_lead, -1);
    }
    let at = buffer
        .get("_lead_input_tick")
        .try_to_relaxed::<i64>()
        .unwrap_or(-1);
    buffer.set("_lead_min", &no_lead.to_variant());
    buffer.set("_lead_input_tick", &(-1_i64).to_variant());
    (lead, at)
}

impl GSSimNetCore {
    /// The peer's first entity as the manager answers it, asked again when that one was freed.
    fn observer_of(&mut self, owner: &mut Gd<Object>, peer_id: i64) -> Variant {
        if let Some(kept) = self.observers.by_peer.get(&peer_id) {
            match kept.map(Gd::<Object>::try_from_instance_id) {
                None => return Variant::nil(),
                Some(Ok(entity)) => return entity.to_variant(),
                Some(Err(_)) => {}
            }
        }
        let found = crate::net_tables::observer(owner, &peer_id.to_variant());
        let entity = found.try_to::<Gd<Object>>().ok();
        self.observers
            .by_peer
            .insert(peer_id, entity.map(|e| e.instance_id()));
        found
    }
}

#[godot_api(secondary)]
impl GSSimNetCore {
    /// The peers of [param peers] due on [param phase] whose record in [param records]
    /// (`GSNetBudget._peers`) this core does not hold at feature version [param version].
    #[func]
    pub(crate) fn ledger_unheld(
        &self,
        peers: PackedInt64Array,
        records: AnyDictionary,
        phase: i64,
        period: i64,
        version: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimNetCore.ledger_unheld");
        let records = records.to_variant();
        let me = self.base().instance_id();
        let held = |peer_id: i64| {
            let Some(record) = object_in(&records, peer_id) else {
                return false;
            };
            let by = record.get("_ledger").try_to::<Gd<Object>>().ok();
            by.is_some_and(|core| core.instance_id() == me)
                && record.get("_ledger_at").try_to::<i64>().ok() == Some(version)
        };
        peers
            .as_slice()
            .iter()
            .copied()
            .filter(|&id| due(id, phase, period) && !held(id))
            .collect()
    }

    /// `submit_ledger` for every due peer of [param peers]. [param asked] is (per-client budget, the
    /// lead value that means none, phase, period, the registry's owners version); [param buffers] is
    /// each peer's `GSNetInput.Buffer`. Answers the peers queued.
    #[func]
    pub(crate) fn submit_ledger_roster(
        &mut self,
        mut owner: Gd<Object>,
        asked: PackedInt64Array,
        acks: PackedInt64Array,
        loads: VarArray,
        peers: PackedInt64Array,
        buffers: AnyDictionary,
    ) -> i64 {
        crate::calls::hit("GSSimNetCore.submit_ledger_roster");
        let &[budget, no_lead, phase, period, owners_at] = asked.as_slice() else {
            godot_error!("GSSimNetCore.submit_ledger_roster: asked needs five values.");
            return 0;
        };
        if self.observers.owners_at != owners_at {
            self.observers.owners_at = owners_at;
            self.observers.by_peer.clear();
        }
        let buffers = buffers.to_variant();
        let mut rows = Vec::with_capacity(peers.len() * 3);
        let mut observers = VarArray::new();
        for &peer_id in peers.as_slice() {
            if !due(peer_id, phase, period) {
                continue;
            }
            observers.push(&self.observer_of(&mut owner, peer_id));
            let (lead, at) = object_in(&buffers, peer_id)
                .map_or((no_lead, -1), |mut buffer| take_lead(&mut buffer, no_lead));
            rows.extend([peer_id, lead, at]);
        }
        self.submit_ledger(
            PackedInt64Array::from([budget, no_lead]),
            acks,
            loads,
            PackedInt64Array::from(rows),
            observers,
        )
    }
}
