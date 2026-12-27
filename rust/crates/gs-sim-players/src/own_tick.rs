//! The decisions of one player's own tick (Fatal Contact's `FcPlayerSim`): how long the body's motor tick is, which
//! weapon presses survive a carried flag or a cooked grenade, whether something is over a crouched head, and which
//! kept weapon clocks a replay starts from.

/// `GSWeaponCommand` buttons.
pub const ATTACK: i64 = 1 << 0;
pub const NEXT: i64 = 1 << 4;
pub const PREVIOUS: i64 = 1 << 5;
pub const LAST: i64 = 1 << 6;
pub const DROP: i64 = 1 << 7;
/// `BUTTON_AIM` (`USER_0`) and the flashlight's (`USER_1`).
pub const AIM: i64 = 1 << 8;
pub const LAMP: i64 = 1 << 9;
/// `GSFpsCommand.BUTTON_CROUCH`.
pub const CROUCH: i64 = 1 << 1;

/// A gap longer than this many ticks (a death, a map change) is not made up.
pub const BODY_MAX_GAP: i64 = 8;

/// What a body's motor does this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Body {
    /// Ticks, this many seconds long.
    Ticks(f64),
    /// Sits out: only the view and the tick count move.
    Rests,
}

/// `body_delta`: `edge` is anything that must tick at once (a changed button, a waiting push, not simply walking).
pub fn body(tick: i64, last: i64, every: i64, delta: f64, edge: impl FnOnce() -> bool) -> Body {
    let gap = tick - last;
    if last < 0 || gap <= 0 || gap > BODY_MAX_GAP {
        Body::Ticks(delta)
    } else if gap >= every || edge() {
        Body::Ticks(delta * gap as f64)
    } else {
        Body::Rests
    }
}

/// `FcFlagCarry.restrict`: the command's slot and buttons with only the `owned` slots reachable.
pub fn restrict(slot: i64, buttons: i64, current: i64, owned: &[i64]) -> (i64, i64) {
    let mut slot = if slot > 0 && !owned.contains(&slot) {
        0
    } else {
        slot
    };
    let step = if buttons & NEXT != 0 {
        1
    } else if buttons & PREVIOUS != 0 {
        -1
    } else {
        0
    };
    let buttons = buttons & !(NEXT | PREVIOUS | LAST);
    let Some(&first) = owned.first() else {
        return (0, buttons);
    };
    if step != 0 && slot == 0 {
        let mut ring = owned.to_vec();
        ring.sort_unstable();
        let n = ring.len() as i64;
        slot = match ring.iter().position(|x| *x == current) {
            None => ring[0],
            Some(at) => ring[(at as i64 + step).rem_euclid(n) as usize],
        };
    }
    if slot == 0 && !owned.contains(&current) {
        slot = first;
    }
    (slot, buttons)
}

/// `FcGrenadeCook.filter_command` while a pinned grenade is held for `held` of `charge` ticks: the hand is not free for
/// another slot, and the throw waits for the pin. Returns the slot, the buttons and the latch, if it is written.
pub fn cook(buttons: i64, held: i64, charge: i64) -> (i64, i64, Option<bool>) {
    let kept = buttons & !(NEXT | PREVIOUS | LAST | DROP);
    if held >= charge {
        (0, kept & !ATTACK, Some(buttons & ATTACK != 0))
    } else {
        (0, kept, None)
    }
}

/// `FcSolidBody.covered`'s test volume: from just under the crouched head to the standing one, as (position, size).
pub fn head_room(feet: [f32; 3], height: f64, stand: f64, radius: f64) -> ([f32; 3], [f32; 3]) {
    let at = [(-radius) as f32, (height - 0.05) as f32, (-radius) as f32];
    let wide = (radius * 2.0) as f32;
    (
        [feet[0] + at[0], feet[1] + at[1], feet[2] + at[2]],
        [wide, (stand - height + 0.05) as f32, wide],
    )
}

/// Whether a hull (position, size) hangs in the room: it starts at or over its floor and overlaps it (`AABB.intersects`).
pub fn hangs_in(room: &([f32; 3], [f32; 3]), at: [f32; 3], size: [f32; 3]) -> bool {
    at[1] >= room.0[1]
        && (0..3).all(|i| room.0[i] < at[i] + size[i] && room.0[i] + room.1[i] > at[i])
}

/// Which predicted ticks keep their weapon clocks: two seconds at 64 Hz, past any input lead.
pub const KEPT: usize = 128;

/// The kept clocks of the last [`KEPT`] predicted ticks.
pub struct Ring<T> {
    slots: Vec<Option<(i64, T)>>,
    replaying: bool,
    last: i64,
}

impl<T> Default for Ring<T> {
    fn default() -> Self {
        Self {
            slots: (0..KEPT).map(|_| None).collect(),
            replaying: false,
            last: -1,
        }
    }
}

impl<T> Ring<T> {
    fn at(tick: i64) -> usize {
        tick.rem_euclid(KEPT as i64) as usize
    }

    /// The clocks to put back before `tick`: only at a replay's first tick, and only that very tick's.
    pub fn rewind(&self, tick: i64, replaying: bool) -> Option<&T> {
        if !replaying || (self.replaying && tick == self.last + 1) {
            return None;
        }
        match &self.slots[Self::at(tick)] {
            Some((kept, state)) if *kept == tick => Some(state),
            _ => None,
        }
    }

    /// Keeps the clocks as they stand before `tick` runs.
    pub fn keep(&mut self, tick: i64, replaying: bool, state: Option<T>) {
        self.slots[Self::at(tick)] = state.map(|s| (tick, s));
        self.replaying = replaying;
        self.last = tick;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_ticks_at_once_on_an_edge_and_makes_up_its_gap() {
        assert_eq!(body(10, -1, 4, 0.5, || false), Body::Ticks(0.5));
        assert_eq!(body(10, 10, 4, 0.5, || false), Body::Ticks(0.5));
        assert_eq!(body(19, 10, 4, 0.5, || false), Body::Ticks(0.5));
        assert_eq!(body(12, 10, 4, 0.5, || false), Body::Rests);
        assert_eq!(body(12, 10, 4, 0.5, || true), Body::Ticks(1.0));
        assert_eq!(body(14, 10, 4, 0.5, || false), Body::Ticks(2.0));
        assert_eq!(body(11, 10, 1, 0.5, || false), Body::Ticks(0.5));
    }

    #[test]
    fn a_flag_hand_reaches_only_what_it_owns() {
        assert_eq!(restrict(1, ATTACK, 2, &[2, 3]), (0, ATTACK));
        assert_eq!(restrict(0, 0, 1, &[2, 3]), (2, 0));
        assert_eq!(restrict(0, NEXT, 3, &[3, 2, 4]), (4, 0));
        assert_eq!(restrict(0, NEXT, 4, &[3, 2, 4]), (2, 0));
        assert_eq!(restrict(0, PREVIOUS, 2, &[3, 2, 4]), (4, 0));
        assert_eq!(restrict(0, NEXT | LAST, 1, &[3, 2]), (2, 0));
        assert_eq!(restrict(3, NEXT, 2, &[2, 3]), (3, 0));
        assert_eq!(restrict(5, LAST | ATTACK, 1, &[]), (0, ATTACK));
    }

    #[test]
    fn a_cooked_grenade_holds_the_hand_and_throws_once() {
        assert_eq!(cook(ATTACK | NEXT | DROP, 3, 10), (0, ATTACK, None));
        assert_eq!(cook(ATTACK, 10, 10), (0, 0, Some(true)));
        assert_eq!(cook(AIM, 11, 10), (0, AIM, Some(false)));
    }

    #[test]
    fn only_a_hull_over_the_head_covers() {
        let room = head_room([0.0; 3], 1.2, 1.8, 0.3);
        assert!(hangs_in(&room, [-0.3, 1.5, -0.3], [0.6, 1.8, 0.6]));
        assert!(!hangs_in(&room, [-0.3, 0.0, -0.3], [0.6, 1.8, 0.6]));
        assert!(!hangs_in(&room, [0.9, 1.5, -0.3], [0.6, 1.8, 0.6]));
        assert!(!hangs_in(&room, [-0.3, 1.9, -0.3], [0.6, 1.8, 0.6]));
    }

    #[test]
    fn a_replay_starts_from_its_first_ticks_clocks_only() {
        let mut r = Ring::default();
        for t in 5..9 {
            assert!(r.rewind(t, false).is_none());
            r.keep(t, false, Some(t * 10));
        }
        assert_eq!(r.rewind(6, true), Some(&60));
        r.keep(6, true, Some(61));
        assert_eq!(r.rewind(7, true), None);
        r.keep(7, true, Some(71));
        // The next snapshot's replay starts again, from what the last one kept.
        assert_eq!(r.rewind(7, true), Some(&71));
        assert_eq!(r.rewind(6 + KEPT as i64, true), None);
    }
}
