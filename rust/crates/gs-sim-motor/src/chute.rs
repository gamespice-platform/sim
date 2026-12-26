//! A parachute's rules outside the flight ([`crate::glide`]): the room an opening needs and what the wearer's hands may
//! do under the canopy. The game's script is the specification and the fallback.

/// The hand rule's numbers as the game sends them: the sidearm and melee slot numbers, the buttons that may not press
/// until an allowed weapon is out, then the next, previous and last weapon buttons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandRule {
    pub sidearm: i64,
    pub melee: i64,
    pub fire: i64,
    pub next: i64,
    pub previous: i64,
    pub last: i64,
}

impl HandRule {
    /// The rule in `v`, or none where it is not a whole one.
    pub fn read(v: &[i64]) -> Option<Self> {
        match *v {
            [sidearm, melee, fire, next, previous, last] => Some(Self {
                sidearm,
                melee,
                fire,
                next,
                previous,
                last,
            }),
            _ => None,
        }
    }
}

/// A weapon command after the rule, and the slot to take out again after the glide (0 for none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hands {
    pub slot: i64,
    pub buttons: i64,
    pub held_before: i64,
}

/// `FcParachuteMode.filter_command`: `of` is the command and held slot as they stand, `current` the slot in hand and
/// `has` whether a slot is carried. Under the canopy only the sidearm, or else the knife, is used; after it the weapon
/// held before comes out again.
pub fn hands(
    rule: &HandRule,
    gliding: bool,
    of: Hands,
    current: i64,
    has: impl Fn(i64) -> bool,
) -> Hands {
    let allowed = if has(rule.sidearm) {
        rule.sidearm
    } else if has(rule.melee) {
        rule.melee
    } else {
        0
    };
    let mut h = of;
    if !gliding {
        if h.held_before != 0 {
            if current == allowed && h.slot == 0 && has(h.held_before) {
                h.slot = h.held_before;
            }
            h.held_before = 0;
        }
        return h;
    }
    if h.held_before == 0 && current != allowed {
        h.held_before = current;
    }
    if h.slot > 0 && (allowed == 0 || h.slot != allowed) {
        h.slot = 0;
    }
    let wheel = h.buttons & (rule.next | rule.previous) != 0;
    h.buttons &= !(rule.next | rule.previous | rule.last);
    if allowed == 0 {
        h.slot = 0;
    } else if h.slot == 0 && (wheel || current != allowed) {
        h.slot = allowed;
    }
    if allowed == 0 || current != allowed {
        h.buttons &= !rule.fire;
    }
    h
}

/// Metres that must be clear below a fall of `vy` m/s for the canopy to open: enough to take the whole fall off.
pub fn opening_room(vy: f64, descent_speed: f64, brake: f64, deploy_height: f64) -> f64 {
    let room = (vy * vy - descent_speed * descent_speed) / (2.0 * brake.max(0.001)) + 0.5;
    room.max(deploy_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: HandRule = HandRule {
        sidearm: 2,
        melee: 3,
        fire: 0b1_0000_0011,
        next: 16,
        previous: 32,
        last: 64,
    };

    fn of(slot: i64, buttons: i64, held_before: i64) -> Hands {
        Hands {
            slot,
            buttons,
            held_before,
        }
    }

    #[test]
    fn under_the_canopy_the_sidearm_comes_out_and_nothing_fires_first() {
        let h = hands(&RULE, true, of(0, 1 | 4, 0), 1, |s| s <= 3);
        assert_eq!(h, of(2, 4, 1));
        assert_eq!(hands(&RULE, true, of(0, 1, 1), 2, |s| s <= 3), of(0, 1, 1));
        assert_eq!(hands(&RULE, true, of(1, 16, 1), 2, |s| s <= 3), of(2, 0, 1));
    }

    #[test]
    fn a_wearer_with_no_sidearm_or_knife_holds_nothing_usable() {
        assert_eq!(
            hands(&RULE, true, of(1, 1 | 16, 0), 1, |s| s == 1),
            of(0, 0, 1)
        );
        assert_eq!(hands(&RULE, true, of(0, 0, 0), 1, |s| s == 3).slot, 3);
    }

    #[test]
    fn landing_takes_the_held_weapon_back_once() {
        assert_eq!(hands(&RULE, false, of(0, 1, 1), 2, |s| s <= 3), of(1, 1, 0));
        assert_eq!(hands(&RULE, false, of(3, 0, 1), 2, |s| s <= 3), of(3, 0, 0));
        assert_eq!(hands(&RULE, false, of(0, 1, 0), 2, |s| s <= 3), of(0, 1, 0));
    }

    #[test]
    fn a_faster_fall_needs_more_room() {
        assert_eq!(opening_room(-6.0, 3.6, 26.0, 3.5), 3.5);
        assert!(opening_room(-30.0, 3.6, 26.0, 3.5) > 17.0);
    }
}
