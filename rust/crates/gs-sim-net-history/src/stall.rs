//! A client's own freeze, seen as a gap between two polls. ENet checks its timeouts before it reads the socket, so a
//! client frozen for longer than its limit would drop a server whose acknowledgement is waiting.

/// A gap this long is this process's own stall (a map built in one frame), not the link's.
pub const STALL_MS: i64 = 2000;

#[derive(Debug, Default)]
pub struct Stall {
    polled_at: Option<i64>,
    lifted_until: i64,
}

impl Stall {
    /// Called before each poll at `now`: the milliseconds to add to the link's usual limits when they change now, 0 to
    /// put the usual ones back once `recovery` has passed since a stall, `None` to leave them.
    pub fn poll(&mut self, now: i64, recovery: i64) -> Option<i64> {
        let gap = self.polled_at.map_or(0, |at| now - at);
        self.polled_at = Some(now);
        if gap >= STALL_MS {
            self.lifted_until = now + recovery;
            return Some(gap + recovery);
        }
        if self.lifted_until == 0 || now < self.lifted_until {
            return None;
        }
        self.lifted_until = 0;
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stall_lifts_the_limits_once_and_puts_them_back() {
        let mut s = Stall::default();
        assert_eq!(s.poll(50_000, 500), None, "the first poll is no gap");
        assert_eq!(s.poll(51_999, 500), None);
        assert_eq!(s.poll(54_999, 500), Some(3500));
        assert_eq!(s.poll(55_100, 500), None, "still lifted");
        assert_eq!(s.poll(55_499, 500), Some(0), "the usual limits again");
        assert_eq!(s.poll(55_600, 500), None);
    }

    #[test]
    fn a_second_stall_lifts_them_again() {
        let mut s = Stall::default();
        s.poll(1, 10_000);
        assert_eq!(s.poll(3001, 10_000), Some(13_000));
        assert_eq!(s.poll(6001, 10_000), Some(13_000));
        assert_eq!(s.poll(16_000, 10_000), Some(19_999));
    }
}
