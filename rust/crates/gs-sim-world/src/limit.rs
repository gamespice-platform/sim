//! A carry that leaves only some weapons usable, such as a flag in one hand.

use gs_sim_arsenal::{Arsenal, button};

/// Rewrites a command so that it can only ask for a carried slot of `allowed` (in order of preference), stepping
/// through those alone. Nothing allowed is carried: the weapon in hand stays.
pub(crate) fn hold_to(allowed: &[i64], arsenal: &Arsenal, buttons: &mut i64, slot: &mut i64) {
    let owned = || {
        allowed
            .iter()
            .copied()
            .filter(|n| arsenal.slot(*n).is_some())
    };
    if *slot > 0 && !owned().any(|n| n == *slot) {
        *slot = 0;
    }
    let step = if *buttons & button::NEXT != 0 {
        1
    } else if *buttons & button::PREVIOUS != 0 {
        -1
    } else {
        0
    };
    *buttons &= !(button::NEXT | button::PREVIOUS | button::LAST);
    let Some(first) = owned().next() else {
        *slot = 0;
        return;
    };
    let current = arsenal.current();
    if step != 0 && *slot == 0 {
        let mut ring: Vec<i64> = owned().collect();
        ring.sort_unstable();
        *slot = match ring.iter().position(|n| *n == current) {
            Some(at) => ring[(at as i64 + step).rem_euclid(ring.len() as i64) as usize],
            None => ring[0],
        };
    }
    if *slot == 0 && !owned().any(|n| n == current) {
        *slot = first;
    }
}
