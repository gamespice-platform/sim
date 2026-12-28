//! A server's reliable messages to a client that has stopped talking (a frozen main thread). Sent into that silence
//! they overflow the client's socket, and ENet doubles a lost command's resend timeout on every miss, so after a minute's
//! freeze the ordered channel stays shut for up to another minute. Held here instead, they go out when it is heard again.

use std::collections::{HashMap, VecDeque};

/// Silence after which a client that was streaming is taken to be frozen.
pub const SILENT_MS: i64 = 1000;
/// Packets in one window that mark a client as streaming (inputs every tick); a quiet one is never held.
const STREAMING_PACKETS: u32 = 20;
/// Held bytes per client; past this the queue is let go in order.
pub const MAX_HELD_BYTES: usize = 4 << 20;

struct Peer<M> {
    heard_at: i64,
    window_at: i64,
    count: u32,
    streaming: bool,
    held: VecDeque<M>,
    bytes: usize,
}

/// What to do with a message about to be sent.
pub enum Verdict<M> {
    /// Send these, in order (the one asked about is last).
    Send(Vec<M>),
    /// Kept for later, or dropped as unreliable.
    Kept,
}

pub struct Hold<M> {
    peers: HashMap<i32, Peer<M>>,
}

impl<M> Default for Hold<M> {
    fn default() -> Self {
        Hold {
            peers: HashMap::new(),
        }
    }
}

impl<M> Hold<M> {
    /// A packet arrived from `id`.
    pub fn heard(&mut self, id: i32, now: i64) {
        let p = self.peers.entry(id).or_insert_with(|| Peer {
            heard_at: now,
            window_at: now,
            count: 0,
            streaming: false,
            held: VecDeque::new(),
            bytes: 0,
        });
        if now - p.window_at >= SILENT_MS {
            p.streaming = p.count >= STREAMING_PACKETS;
            p.window_at = now;
            p.count = 0;
        }
        p.count += 1;
        p.streaming |= p.count >= STREAMING_PACKETS;
        p.heard_at = now;
    }

    pub fn forget(&mut self, id: i32) {
        self.peers.remove(&id);
    }

    pub fn clear(&mut self) {
        self.peers.clear();
    }

    /// Whether `id` is silent now, so a message to it should go through [`Hold::offer`].
    pub fn holds(&self, id: i32, now: i64) -> bool {
        self.peers
            .get(&id)
            .is_some_and(|p| p.streaming && now - p.heard_at >= SILENT_MS)
    }

    /// Offers `message` of `size` bytes for a silent `id`.
    pub fn offer(&mut self, id: i32, message: M, size: usize, reliable: bool) -> Verdict<M> {
        let Some(p) = self.peers.get_mut(&id) else {
            return Verdict::Send(vec![message]);
        };
        if !reliable {
            return Verdict::Kept;
        }
        p.held.push_back(message);
        p.bytes += size;
        if p.bytes <= MAX_HELD_BYTES {
            return Verdict::Kept;
        }
        p.streaming = false;
        p.bytes = 0;
        Verdict::Send(p.held.drain(..).collect())
    }

    /// The held messages of every client heard again, each with its client, in the order they were sent.
    pub fn release(&mut self, now: i64) -> Vec<(i32, M)> {
        let mut out = Vec::new();
        for (&id, p) in &mut self.peers {
            if !p.held.is_empty() && now - p.heard_at < SILENT_MS {
                p.bytes = 0;
                out.extend(p.held.drain(..).map(|m| (id, m)));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn streaming() -> Hold<u8> {
        let mut h = Hold::default();
        for t in 0..40 {
            h.heard(2, t * 15);
        }
        h
    }

    #[test]
    fn a_silent_stream_is_held_and_released_in_order() {
        let mut h = streaming();
        assert!(!h.holds(2, 700));
        assert!(h.holds(2, 2000));
        assert!(matches!(h.offer(2, 1, 8, true), Verdict::Kept));
        assert!(matches!(h.offer(2, 2, 8, false), Verdict::Kept));
        assert!(matches!(h.offer(2, 3, 8, true), Verdict::Kept));
        assert!(h.release(2000).is_empty());
        h.heard(2, 60_000);
        assert_eq!(h.release(60_001), vec![(2, 1), (2, 3)]);
    }

    #[test]
    fn a_quiet_client_is_never_held() {
        let mut h: Hold<u8> = Hold::default();
        h.heard(3, 0);
        h.heard(3, 500);
        assert!(!h.holds(3, 10_000));
    }

    #[test]
    fn too_much_held_is_let_go() {
        let mut h = streaming();
        assert!(matches!(h.offer(2, 1, MAX_HELD_BYTES, true), Verdict::Kept));
        let Verdict::Send(all) = h.offer(2, 2, 1, true) else {
            panic!("kept past the cap");
        };
        assert_eq!(all, vec![1, 2]);
        assert!(!h.holds(2, 10_000));
    }
}
