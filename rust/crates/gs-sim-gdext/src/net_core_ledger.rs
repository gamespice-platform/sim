//! `GSSimNetCore`'s send ledger: gs-net's per-peer acknowledgements, feature flags and budget
//! counters stay here between snapshots (`gs_sim_snapshot::send_ledger`), so a snapshot is one
//! `submit_ledger` and one `finish_ledger` however many peers there are. The jobs are those of
//! `submit_peers_interest`, so the bytes are the same.

use super::{GSSimNetCore, dict, floats, ints, items, object, v3};
use godot::prelude::*;
use gs_sim_snapshot::net_core::Job;
use gs_sim_snapshot::send_ledger::{COMPACT, COUNTERS, LEADS};

/// Values in a load's row: the newest ack, whether it acks, the flags, then the counters.
const LOAD: usize = 3 + COUNTERS;
/// Entries of one peer in `loads`: its id, the row, its ack ring, accumulators and starved ticks.
const LOAD_ITEMS: usize = 5;
/// Values of one peer in `rows`: its id and its lead sample.
const ROW: usize = 3;

impl GSSimNetCore {
    fn ledger_load(&mut self, load: &[Variant]) -> bool {
        let id = load[0].try_to::<i64>().ok();
        let values = floats(&load[1]);
        let (Some(id), true) = (id, values.len() == LOAD) else {
            return false;
        };
        let peer = self.sends.entry(id).or_default();
        peer.acked = values[0] as i64;
        peer.strict = values[1] != 0.0;
        peer.flags = values[2] as i64;
        peer.ring = ints(&load[2]);
        let mut counters = [0.0; COUNTERS];
        counters.copy_from_slice(&values[3..]);
        peer.set_counters(&counters);
        // Null when this core holds that peer's accumulators already.
        if let (Some(acc), Some(starved)) = (dict(&load[3]), dict(&load[4])) {
            let mut peer = self.take_peer(id);
            if !Self::load_budget(&mut peer, &acc, &starved) {
                godot_error!(
                    "GSSimNetCore.submit_ledger: a budget key is not an int net_id; that peer's budget starts empty."
                );
            }
            self.peers.insert(id, peer);
        }
        true
    }
}

#[godot_api(secondary)]
impl GSSimNetCore {
    /// Queues a snapshot's peers. `params` is the bytes a second one peer may take (0: no budget)
    /// and the lead value that means none. `acks` is (peer, tick, ring size) for every ack since
    /// the last call, taken first; `loads` is what the ledger does not hold yet, five entries a peer:
    /// id, [newest ack, acks, flags, `export_ledger`'s counters], ack ring, and the budget's two
    /// dictionaries or nulls. `rows` is (peer, lead, lead tick), one a job; `observers` its entity.
    /// Answers the peers queued.
    #[func]
    pub(super) fn submit_ledger(
        &mut self,
        params: PackedInt64Array,
        acks: PackedInt64Array,
        loads: VarArray,
        rows: PackedInt64Array,
        observers: VarArray,
    ) -> i64 {
        crate::calls::hit("GSSimNetCore.submit_ledger");
        if !self.open || !self.icfg.on {
            godot_error!(
                "GSSimNetCore.submit_ledger needs set_interest and an open begin_snapshot."
            );
            return 0;
        }
        let &[budget, no_lead] = params.as_slice() else {
            godot_error!("GSSimNetCore.submit_ledger: params is not (budget, no lead).");
            return 0;
        };
        for ack in acks.as_slice().as_chunks::<3>().0 {
            if let Some(peer) = self.sends.get_mut(&ack[0]) {
                peer.ack(ack[1], ack[2]);
            }
        }
        for load in items(&loads.to_variant()).chunks(LOAD_ITEMS) {
            if load.len() != LOAD_ITEMS || !self.ledger_load(load) {
                godot_error!("GSSimNetCore.submit_ledger: a load is malformed; it is skipped.");
            }
        }
        self.edges.clear();
        let mut queued = 0;
        for (i, row) in rows.as_slice().as_chunks::<ROW>().0.iter().enumerate() {
            let id = row[0];
            let now_ms = self.now_ms;
            let known = self.peers.get(&id).is_some_and(|p| p.budget.loaded);
            let Some(send) = self.sends.get_mut(&id).filter(|_| known) else {
                godot_error!("GSSimNetCore.submit_ledger: peer {id} was never loaded.");
                break;
            };
            if let Some(e) = send.begin() {
                self.edges
                    .extend([id, i64::from(e.starving), e.starved, e.bytes, e.total]);
            }
            let mut job = Job {
                peer_id: id,
                acked_tick: send.acked,
                ring: send.ring.clone(),
                strict: send.strict,
                compact: send.flags & COMPACT != 0,
                send_lead: row[1] != no_lead && send.flags & LEADS != 0,
                remaining: send.remaining(budget, now_ms),
                lead_x: row[1],
                lead_y: row[2],
                interest: true,
                ..Job::default()
            };
            let observer = observers.get(i).unwrap_or_default();
            if let Some(mut obs) = object(&observer) {
                job.has_observer = true;
                (job.obs_pos, job.obs_owner) = self.observer_at(&observer, &mut obs);
                job.obs_aim = v3(&obs.get("interest_aim"));
            }
            let peer = self.take_peer(id);
            self.queue(job, peer, None);
            queued += 1;
        }
        queued
    }

    /// Closes the snapshot `submit_ledger` queued and counts every part as sent. Answers
    /// [the peer of each payload, the payloads in send order, totals (split, unchanged listed,
    /// unchanged bytes saved, leads sent, first oversized entity or -1, its bytes, largest part,
    /// bytes, messages), starvation edges (peer, starving, starved, bytes, starved in all), and
    /// (peer, entities wanted) a job].
    #[func]
    pub(crate) fn finish_ledger(&mut self) -> VarArray {
        crate::calls::hit("GSSimNetCore.finish_ledger");
        let mut out = VarArray::new();
        if !self.open {
            return out;
        }
        let started = std::time::Instant::now();
        self.run_pending();
        let mut to = PackedInt64Array::new();
        let mut payloads = VarArray::new();
        let mut caps = PackedInt64Array::new();
        let mut totals = [0i64, 0, 0, 0, -1, 0, 0, 0, 0];
        for pending in &self.jobs[self.taken..] {
            let job = &pending.job;
            if let Some(send) = self.sends.get_mut(&job.peer_id) {
                let sizes = job.payloads.iter().map(|p| p.len());
                send.sent(job.starved, job.spent, sizes, self.now_ms);
            }
            totals[0] += i64::from(job.split);
            totals[1] += job.unchanged_listed;
            totals[2] += job.unchanged_saved;
            totals[3] += job.leads_sent;
            if totals[4] < 0 && job.oversize_id >= 0 {
                totals[4] = job.oversize_id;
                totals[5] = job.oversize_bytes;
            }
            for (i, payload) in job.payloads.iter().enumerate() {
                to.push(job.peer_id);
                payloads.push(&PackedByteArray::from(payload.as_slice()).to_variant());
                totals[6] = totals[6].max(payload.len() as i64);
                totals[7] += payload.len() as i64;
                totals[8] += i64::from(job.counts.get(i).copied().unwrap_or(0));
            }
            caps.push(job.peer_id);
            caps.push(job.cap_count);
        }
        self.jobs.clear();
        self.taken = 0;
        self.wait_usec += super::usec(started);
        self.open = false;
        out.push(&to.to_variant());
        out.push(&payloads.to_variant());
        out.push(&PackedInt64Array::from(totals.as_slice()).to_variant());
        out.push(&PackedInt64Array::from(self.edges.as_slice()).to_variant());
        out.push(&caps.to_variant());
        out
    }

    /// The peer's budget counters as `submit_ledger`'s loads take them (bytes, packets, window
    /// start in ms, bytes and packets a second, starved this tick, starved in all, was starving);
    /// empty for a peer the ledger does not hold.
    #[func]
    pub(crate) fn export_ledger(&self, peer_id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetCore.export_ledger");
        self.sends
            .get(&peer_id)
            .map(|p| PackedFloat64Array::from(p.counters().as_slice()))
            .unwrap_or_default()
    }
}
