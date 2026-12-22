//! Snapshots held until a poll ends: only the newest tick's parts are decoded, in arrival order
//! (game-fatal-contact's `FcNetLink._flush_held`).

/// A payload's tick: its first four bytes, or -1 for one too short to have any.
fn tick_of(payload: &[u8]) -> i64 {
    payload
        .first_chunk::<4>()
        .map_or(-1, |b| i64::from(u32::from_le_bytes(*b)))
}

#[derive(Debug)]
pub struct Hold<T> {
    /// Arrivals of `newest`.
    parts: Vec<T>,
    newest: i64,
    held: bool,
    dropped: i64,
}

impl<T> Default for Hold<T> {
    fn default() -> Self {
        Self {
            parts: Vec::new(),
            newest: -1,
            held: false,
            dropped: 0,
        }
    }
}

impl<T: AsRef<[u8]>> Hold<T> {
    /// Keeps `payload` unless a newer tick is held. True for the first since [`Self::take`].
    pub fn push(&mut self, payload: T) -> bool {
        let first = !self.held;
        let tick = tick_of(payload.as_ref());
        if first || tick > self.newest {
            self.dropped += self.parts.len() as i64;
            self.parts.clear();
            self.newest = tick;
        }
        self.held = true;
        if tick == self.newest {
            self.parts.push(payload);
        } else {
            self.dropped += 1;
        }
        first
    }

    /// The newest tick's payloads and how many older ones were dropped for them.
    pub fn take(&mut self) -> (Vec<T>, i64) {
        let Self { parts, dropped, .. } = std::mem::take(self);
        (parts, dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(tick: u32, tag: u8) -> Vec<u8> {
        let mut out = tick.to_le_bytes().to_vec();
        out.push(tag);
        out
    }

    #[test]
    fn only_the_newest_ticks_parts_come_back_in_order() {
        let mut hold = Hold::default();
        assert!(hold.push(part(5, 0)));
        assert!(!hold.push(part(6, 1)));
        assert!(!hold.push(part(5, 2)));
        assert!(!hold.push(vec![1, 2]));
        assert!(!hold.push(part(6, 3)));
        assert_eq!(hold.take(), (vec![part(6, 1), part(6, 3)], 3));
        assert_eq!(hold.take(), (vec![], 0));
        assert!(hold.push(part(1, 4)));
        assert_eq!(hold.take(), (vec![part(1, 4)], 0));
    }

    #[test]
    fn payloads_too_short_for_a_tick_are_handed_on() {
        let mut hold = Hold::default();
        hold.push(vec![1]);
        hold.push(vec![2]);
        assert_eq!(hold.take(), (vec![vec![1], vec![2]], 0));
    }

    #[test]
    fn a_tick_past_31_bits_is_newer() {
        let mut hold = Hold::default();
        hold.push(part(1, 0));
        hold.push(part(u32::MAX, 1));
        assert_eq!(hold.take(), (vec![part(u32::MAX, 1)], 1));
    }
}
