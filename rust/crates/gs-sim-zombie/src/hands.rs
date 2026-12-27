//! Zombie Zone's per-tick rules for what is in the hands and in the air: the grenade overcook latch, the supply bits
//! and the client's bullet-mirror clock and ids.

use std::collections::HashMap;

/// Ticks after the press at which a grenade held `seconds` lets itself go (0 for no limit), never short of the
/// draw of `charge_ticks` it needs.
pub fn hold_ticks(seconds: f64, tick_rate: i64, min_charge: Option<f64>, charge_ticks: i64) -> i64 {
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    let ticks = ((seconds * tick_rate as f64).ceil() as i64).max(1);
    match min_charge {
        Some(part) => ticks.max((part * charge_ticks as f64 - 0.001).ceil() as i64),
        None => ticks,
    }
}

/// Triggers kept let go of after a grenade went off at the end of its hold, until the player lets go too.
#[derive(Default)]
pub struct Latch {
    seen: HashMap<i64, i64>,
}

impl Latch {
    /// Whether `who`'s trigger reads as let go of this tick. `charged_for` is how long the grenade in hand has been
    /// armed (None: none is), `hold` its [`hold_ticks`]. A tick that was skipped had the trigger up.
    pub fn let_go(
        &mut self,
        who: i64,
        tick: i64,
        attack: bool,
        charged_for: Option<i64>,
        hold: i64,
    ) -> bool {
        let latched = self.seen.get(&who).is_some_and(|&at| tick - at <= 1);
        let due = hold > 0 && charged_for.is_some_and(|held| held >= hold);
        if attack && (latched || due) {
            self.seen.insert(who, tick);
            return true;
        }
        if !self.seen.is_empty() {
            self.seen.remove(&who);
        }
        false
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

/// The action bits of the supply in the hand: `bits` are use kit, use pills, give kit, give pills.
pub fn supply_bits(kit: bool, fire: bool, aiming: bool, bits: [i64; 4]) -> i64 {
    let at = usize::from(!kit);
    let mut out = 0;
    if fire {
        out |= bits[at];
    }
    if aiming {
        out |= bits[2 + at];
    }
    out
}

/// A client's bullet flight clock and which of its mirrors stands for which of the server's bullets.
#[derive(Default)]
pub struct Mirrors {
    clock: i64,
    owed: f64,
    mirror_of: HashMap<i64, i64>,
    server_of: HashMap<i64, i64>,
}

impl Mirrors {
    /// The whole ticks `delta` seconds owe.
    pub fn advance(&mut self, delta: f64, tick_rate: i64) -> std::ops::Range<i64> {
        self.owed += delta * tick_rate as f64;
        let ticks = self.owed.max(0.0).floor() as i64;
        self.owed -= ticks as f64;
        let from = self.clock;
        self.clock += ticks;
        from + 1..self.clock + 1
    }

    /// Nothing is flying: no part of a tick is carried into the next bullet.
    pub fn rest(&mut self) {
        self.owed = 0.0;
    }

    pub fn link(&mut self, server: i64, mirror: i64) {
        self.unlink_server(server);
        self.mirror_of.insert(server, mirror);
        self.server_of.insert(mirror, server);
    }

    /// Forgets the server's bullet, giving back its mirror.
    pub fn unlink_server(&mut self, server: i64) -> Option<i64> {
        let mirror = self.mirror_of.remove(&server)?;
        self.server_of.remove(&mirror);
        Some(mirror)
    }

    pub fn unlink_mirror(&mut self, mirror: i64) {
        if let Some(server) = self.server_of.remove(&mirror) {
            self.mirror_of.remove(&server);
        }
    }

    pub fn clear(&mut self) {
        self.mirror_of.clear();
        self.server_of.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_is_the_fuse_in_ticks_and_never_short_of_the_draw() {
        assert_eq!(hold_ticks(3.0, 66, None, 0), 198);
        assert_eq!(hold_ticks(0.0, 66, None, 0), 0);
        assert_eq!(hold_ticks(f64::NAN, 66, None, 0), 0);
        assert_eq!(hold_ticks(0.1, 64, Some(0.5), 64), 32);
    }

    #[test]
    fn a_grenade_held_to_the_end_is_let_go_of_until_the_trigger_is() {
        let mut latch = Latch::default();
        assert!(!latch.let_go(1, 10, true, Some(4), 5));
        assert!(latch.let_go(1, 11, true, Some(5), 5));
        assert!(latch.let_go(1, 12, true, None, 0));
        assert!(!latch.let_go(1, 13, false, None, 0));
        assert!(!latch.let_go(1, 14, true, None, 0));
        assert!(latch.is_empty());
        // Idle ticks another lane took: the trigger was up then.
        assert!(latch.let_go(2, 20, true, Some(9), 5));
        assert!(!latch.let_go(2, 30, true, None, 0));
    }

    #[test]
    fn supply_bits_follow_the_trigger_and_the_aim() {
        let bits = [1, 2, 4, 8];
        assert_eq!(supply_bits(true, true, false, bits), 1);
        assert_eq!(supply_bits(false, true, true, bits), 10);
        assert_eq!(supply_bits(true, false, false, bits), 0);
    }

    #[test]
    fn mirrors_keep_both_ids_and_whole_ticks() {
        let mut m = Mirrors::default();
        assert_eq!(m.advance(1.5 / 64.0, 64), 1..2);
        assert_eq!(m.advance(0.5 / 64.0, 64), 2..3);
        m.link(7, 1);
        m.link(8, 2);
        m.unlink_mirror(1);
        assert_eq!(m.unlink_server(7), None);
        assert_eq!(m.unlink_server(8), Some(2));
    }
}
