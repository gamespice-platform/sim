//! `GSNpcAiTactics.ring_place`: where one of the NPCs waiting on a target stands in the ring round it.
//!
//! The script shares the whole ring out for every waiter that asks, a sort each. One waiter needs only its
//! own place in that order, so this counts the waiters before it instead.

use gs_sim_math::{Vec3, clampf, minf, wrapf};
use std::f64::consts::{PI, TAU};

/// The widest arc a ring is shared out over (`GSNpcAiTactics.spread_bearings`' default).
const MAX_ARC: f64 = TAU * 0.85;

/// What `GSNpcAiBrain.surround` knows when it asks for its place.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    /// The target the ring is round.
    pub center: Vec3,
    /// Where the asking NPC stands.
    pub here: Vec3,
    /// The way the target faces, zero for unknown.
    pub facing: Vec3,
    /// How far the ring's middle leans to the target's back, 0..1.
    pub tactics: f64,
    pub radius: f64,
    /// Radians between two places.
    pub step: f64,
    /// The furthest round from its own bearing the NPC is sent, radians.
    pub lead: f64,
}

/// `atan2` of a flat offset, in the script's `f64`.
fn bearing(offset: Vec3) -> f64 {
    f64::from(offset.z).atan2(f64::from(offset.x))
}

/// The script's `lerp_angle`.
fn lerp_angle(from: f64, to: f64, weight: f64) -> f64 {
    let difference = (to - from) % TAU;
    from + ((2.0 * difference) % TAU - difference) * weight
}

/// `GSNpcAiTactics.mean_bearing`: the circular mean of where `positions` stand round `center`.
pub fn mean_bearing(center: Vec3, positions: &[Vec3]) -> f64 {
    let (mut x, mut z) = (0.0_f32, 0.0_f32);
    for &at in positions {
        let offset = at - center;
        let squared = offset.x * offset.x + offset.z * offset.z;
        if f64::from(squared) > 0.0001 {
            let length = squared.sqrt();
            x += offset.x / length;
            z += offset.z / length;
        }
    }
    if f64::from(x * x + z * z) > 0.0001 {
        f64::from(z.atan2(x))
    } else {
        0.0
    }
}

/// The point the waiter `mine` of `positions` walks at, or `None` when script must settle it: no such
/// waiter, a bearing that is no number, or another waiter on exactly its bearing (the script's sort
/// decides who is first).
pub fn place(ask: &Ask, positions: &[Vec3], mine: usize) -> Option<Vec3> {
    let own = *positions.get(mine)?;
    let mut focus = mean_bearing(ask.center, positions);
    if f64::from(ask.facing.length_squared()) > 0.0001 {
        let behind = f64::from(-ask.facing.z).atan2(f64::from(-ask.facing.x));
        focus = lerp_angle(focus, behind, ask.tactics);
    }

    let rel = |at: Vec3| wrapf(bearing(at - ask.center) - focus, -PI, PI);
    let own_rel = rel(own);
    let mut before = 0_usize;
    for (i, &at) in positions.iter().enumerate() {
        if i == mine {
            continue;
        }
        match rel(at).partial_cmp(&own_rel)? {
            std::cmp::Ordering::Less => before += 1,
            std::cmp::Ordering::Equal => return None,
            std::cmp::Ordering::Greater => {}
        }
    }
    if own_rel.is_nan() {
        return None;
    }

    let n = positions.len();
    let gaps = (n - 1) as f64;
    let arc = minf(ask.step * gaps, MAX_ARC);
    let gap = if n > 1 { arc / gaps } else { 0.0 };
    // The script keeps the bearings in a PackedFloat32Array.
    let given = f64::from((focus - arc * 0.5 + gap * before as f64) as f32);
    Some(toward(ask, given))
}

/// `GSNpcAiTactics.ring_toward`.
fn toward(ask: &Ask, given: f64) -> Vec3 {
    let mut offset = ask.here - ask.center;
    offset.y = 0.0;
    let own = if f64::from(offset.length_squared()) > 0.0001 {
        bearing(offset)
    } else {
        given
    };
    let gap = wrapf(given - own, -PI, PI);
    let heading = own + clampf(gap, -ask.lead, ask.lead);
    let out = Vec3::new(heading.cos() as f32, 0.0, heading.sin() as f32).scale(ask.radius);
    Vec3::new(
        ask.center.x + out.x,
        ask.center.y + out.y,
        ask.center.z + out.z,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(here: Vec3) -> Ask {
        Ask {
            center: Vec3::default(),
            here,
            facing: Vec3::default(),
            tactics: 0.0,
            radius: 4.0,
            step: 0.5,
            lead: PI,
        }
    }

    #[test]
    fn a_lone_waiter_keeps_its_bearing() {
        let here = Vec3::new(0.0, 0.0, 7.0);
        let at = place(&ask(here), &[here], 0).unwrap();
        assert!(at.distance_to(Vec3::new(0.0, 0.0, 4.0)) < 1e-5);
    }

    #[test]
    fn waiters_are_a_step_apart_in_the_order_they_stand() {
        let ring = [
            Vec3::new(5.0, 0.0, 0.2),
            Vec3::new(5.0, 0.0, -0.3),
            Vec3::new(5.0, 0.0, 0.1),
        ];
        let mut got: Vec<f64> = (0..3)
            .map(|i| bearing(place(&ask(ring[i]), &ring, i).unwrap()))
            .collect();
        assert!(got[1] < got[2] && got[2] < got[0]);
        got.sort_by(f64::total_cmp);
        assert!((got[1] - got[0] - 0.5).abs() < 1e-5 && (got[2] - got[1] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn the_lead_bounds_the_walk_and_the_back_draws_it() {
        let here = Vec3::new(3.0, 0.0, 0.0);
        let mut from_front = ask(here);
        from_front.facing = Vec3::new(1.0, 0.0, 0.0);
        from_front.tactics = 1.0;
        from_front.lead = 0.8;
        let at = place(&from_front, &[here], 0).unwrap();
        assert!((bearing(at).abs() - 0.8).abs() < 1e-5);
    }

    #[test]
    fn what_script_must_settle_is_refused() {
        let here = Vec3::new(3.0, 0.0, 1.0);
        assert!(place(&ask(here), &[here], 1).is_none());
        assert!(place(&ask(here), &[here, here], 0).is_none());
        let lost = Vec3::new(f32::NAN, 0.0, 0.0);
        assert!(place(&ask(here), &[here, lost], 0).is_none());
        assert!(place(&ask(lost), &[lost], 0).is_none());
    }
}
