//! Holds snapshots from a peer not heard from: a client in a long frame reads nothing, and the kernel then drops events
//! and acks. Counts datagrams, not time: past the free ones each costs a share of the silence, and it never stops
//! (commands need snapshots). Events wait too, in order: ENet resends every unacknowledged one.

use std::collections::{HashMap, VecDeque};

use godot::prelude::*;

/// A client answers every tick, so this many datagrams without an answer is a client that is not running.
const FREE: i64 = 24;
const SILENCE_SHARE: i64 = 8;
/// The payload that still fits one datagram of ENet's.
const DATAGRAM_BYTES: i64 = 1350;
/// What the link and ENet add to an event.
const EVENT_OVERHEAD_BYTES: i64 = 24;
/// After this much silence a datagram of events goes with each snapshot let through.
const EVENTS_WAIT_USEC: i64 = 10_000_000;

struct Peer {
    heard_usec: i64,
    /// Datagrams sent since then.
    unanswered: i64,
    /// The last tick asked about, its answer, when it was let through and the datagrams it took.
    tick: i64,
    let_through: bool,
    sent_usec: i64,
    sent_datagrams: i64,
    /// The events waiting for it, oldest first.
    events: VecDeque<PackedByteArray>,
}

impl Default for Peer {
    fn default() -> Self {
        Self {
            heard_usec: 0,
            unanswered: 0,
            tick: -1,
            let_through: true,
            sent_usec: 0,
            sent_datagrams: 0,
            events: VecDeque::new(),
        }
    }
}

/// Which peers get fewer snapshots, and their events later.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcQuietPeers {
    /// Snapshot packets left out so far, for all peers.
    #[var]
    held: i64,
    peers: HashMap<i64, Peer>,
}

#[godot_api]
impl GSSimFcQuietPeers {
    #[constant]
    const FREE_DATAGRAMS: i64 = FREE;

    /// Something came from `peer_id`, or it has just been let in: the events that waited for that, to be sent now.
    #[func]
    pub(crate) fn heard(&mut self, peer_id: i64, now_usec: i64) -> Array<PackedByteArray> {
        crate::calls::hit("GSSimFcQuietPeers.heard");
        let peer = self.peers.entry(peer_id).or_default();
        peer.heard_usec = now_usec;
        peer.unanswered = 0;
        let mut waited = Array::new();
        for event in peer.events.drain(..) {
            waited.push(&event);
        }
        waited
    }

    /// The peer left; its id may be used again.
    #[func]
    pub(crate) fn forget(&mut self, peer_id: i64) {
        crate::calls::hit("GSSimFcQuietPeers.forget");
        self.peers.remove(&peer_id);
    }

    /// Whether a snapshot packet of `tick`, `bytes` long, goes to `peer_id` now. All the packets of one tick get the
    /// same answer. A peer never heard of is not held.
    #[func]
    pub(crate) fn lets(&mut self, peer_id: i64, tick: i64, now_usec: i64, bytes: i64) -> bool {
        crate::calls::hit("GSSimFcQuietPeers.lets");
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return true;
        };
        if peer.tick != tick {
            peer.tick = tick;
            let wait = (now_usec - peer.heard_usec) / SILENCE_SHARE * peer.sent_datagrams;
            peer.let_through = peer.unanswered < FREE || now_usec - peer.sent_usec >= wait;
            if peer.let_through {
                peer.sent_usec = now_usec;
                peer.sent_datagrams = 0;
            }
        }
        if !peer.let_through {
            self.held += 1;
            return false;
        }
        let datagrams = 1 + bytes / DATAGRAM_BYTES;
        peer.sent_datagrams += datagrams;
        peer.unanswered += datagrams;
        true
    }

    /// Whether `event` was kept for `peer_id` until it is heard again, instead of being sent now.
    #[func]
    pub(crate) fn keeps(&mut self, peer_id: i64, event: PackedByteArray) -> bool {
        crate::calls::hit("GSSimFcQuietPeers.keeps");
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return false;
        };
        if peer.unanswered < FREE && peer.events.is_empty() {
            return false;
        }
        peer.events.push_back(event);
        true
    }

    /// The kept events that go with the snapshot `lets` just let through: none before the long silence.
    #[func]
    pub(crate) fn due(&mut self, peer_id: i64, now_usec: i64) -> Array<PackedByteArray> {
        crate::calls::hit("GSSimFcQuietPeers.due");
        let mut out = Array::new();
        let Some(peer) = self.peers.get_mut(&peer_id) else {
            return out;
        };
        if peer.events.is_empty() || now_usec - peer.heard_usec < EVENTS_WAIT_USEC {
            return out;
        }
        let mut room = DATAGRAM_BYTES;
        while let Some(event) = peer.events.front() {
            let size = event.len() as i64 + EVENT_OVERHEAD_BYTES;
            if !out.is_empty() && room < size {
                break;
            }
            room -= size;
            out.push(event);
            peer.events.pop_front();
        }
        peer.sent_datagrams += 1;
        out
    }
}
