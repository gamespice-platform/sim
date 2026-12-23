//! Who a bot joins, hunts and is watched by, over the same tick's people as [`crate::round`]:
//! game-murder-mystery's `_crowd`, `_pick_victim` and `_witnesses`, in the script's order and
//! precision (f32 vectors, f64 script floats).

use crate::round::Person;
use gs_sim_math::Vec3;

/// What makes somebody worth going after, in metres of walking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Costs {
    /// Somebody else within this is company.
    pub alone: f64,
    /// Added for each person in company.
    pub company: f64,
    /// Taken off for a prize.
    pub prize: f64,
    /// Added when more than one is in company, unless desperate.
    pub crowd: f64,
}

impl Default for Costs {
    fn default() -> Self {
        Self {
            alone: 9.0,
            company: 25.0,
            prize: 10.0,
            crowd: 60.0,
        }
    }
}

/// Everybody in play but person `me` whose flags have none of `skip`, in table order.
fn others(people: &[Person], me: usize, skip: i32) -> impl Iterator<Item = (usize, &Person)> {
    people
        .iter()
        .enumerate()
        .filter(move |(i, p)| *i != me && p.active && p.flags & skip == 0)
}

/// The middle of the largest knot of people `me` could join (each person with whoever is nearer
/// them than `within`), the nearer of equals; `None` with nobody else in play.
pub fn knot(people: &[Person], me: usize, within: f64) -> Option<Vec3> {
    let at = people[me].at;
    let (mut best, mut best_n, mut best_d) = (None, 0u32, f32::INFINITY);
    for (_, a) in others(people, me, 0) {
        let (mut centre, mut n) = (Vec3::default(), 0u32);
        for (_, b) in others(people, me, 0) {
            if f64::from(a.at.distance_to(b.at)) < within {
                centre = centre + b.at;
                n += 1;
            }
        }
        centre = centre.div_scalar(f64::from(n.max(1)));
        let d = centre.distance_to(at);
        if n > best_n || (n == best_n && d < best_d) {
            (best, best_n, best_d) = (Some(centre), n, d);
        }
    }
    best
}

/// The person `me` goes after: the cheapest by distance and [`Costs`], the first of equals.
/// Whoever has a `skip` flag is neither a victim nor company; a `prize` flag is worth more.
pub fn victim(
    people: &[Person],
    costs: &Costs,
    me: usize,
    skip: i32,
    prize: i32,
    desperate: bool,
) -> Option<usize> {
    let at = people[me].at;
    let (mut best, mut best_cost) = (None, f64::INFINITY);
    for (i, who) in others(people, me, skip) {
        let company = others(people, me, skip)
            .filter(|(j, p)| *j != i && f64::from(p.at.distance_to(who.at)) < costs.alone)
            .count();
        let mut cost = f64::from(at.distance_to(who.at)) + costs.company * company as f64;
        if who.flags & prize != 0 {
            cost -= costs.prize;
        }
        if !desperate && company > 1 {
            cost += costs.crowd;
        }
        if cost < best_cost {
            (best, best_cost) = (Some(i), cost);
        }
    }
    best
}

/// Everybody else in play within `reach` of person `me` with any of the `any` flags (0: whoever)
/// and none of `skip`, in table order.
pub fn around(people: &[Person], me: usize, reach: f64, any: i32, skip: i32) -> Vec<i32> {
    let at = people[me].at;
    others(people, me, skip)
        .filter(|(_, p)| any == 0 || p.flags & any != 0)
        .filter(|(_, p)| f64::from(p.at.distance_to(at)) <= reach)
        .map(|(i, _)| i as i32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FELLOW: i32 = 4;
    const GUN: i32 = 8;

    fn p(x: f32, flags: i32) -> Person {
        Person {
            at: Vec3::new(x, 0.0, 0.0),
            active: true,
            flags,
        }
    }

    #[test]
    fn the_largest_knot_wins_and_the_nearer_of_equals() {
        let me = p(0.0, 0);
        assert_eq!(knot(&[me], 0, 10.0), None);
        let people = [me, p(3.0, 0), p(40.0, 0), p(42.0, 0)];
        assert_eq!(knot(&people, 0, 10.0), Some(Vec3::new(41.0, 0.0, 0.0)));
        let pairs = [me, p(-30.0, 0), p(20.0, 0)];
        assert_eq!(knot(&pairs, 0, 10.0), Some(Vec3::new(20.0, 0.0, 0.0)));
    }

    #[test]
    fn knot_leaves_out_who_is_out_of_play() {
        let mut people = [p(0.0, 0), p(5.0, 0), p(7.0, 0)];
        people[2].active = false;
        assert_eq!(knot(&people, 0, 10.0), Some(Vec3::new(5.0, 0.0, 0.0)));
    }

    #[test]
    fn a_victim_alone_beats_a_nearer_one_in_company() {
        let c = Costs::default();
        let people = [p(0.0, 0), p(5.0, 0), p(6.0, 0), p(-20.0, 0)];
        assert_eq!(victim(&people, &c, 0, FELLOW, GUN, false), Some(3));
        let fellows = [p(0.0, FELLOW), p(5.0, 0), p(6.0, FELLOW), p(-20.0, 0)];
        assert_eq!(victim(&fellows, &c, 0, FELLOW, GUN, false), Some(1));
        assert_eq!(victim(&fellows[..1], &c, 0, FELLOW, GUN, false), None);
    }

    #[test]
    fn a_gun_is_worth_ten_metres_and_a_crowd_only_puts_off_the_calm() {
        let c = Costs::default();
        let armed = [p(0.0, 0), p(12.0, 0), p(-20.0, GUN)];
        assert_eq!(victim(&armed, &c, 0, FELLOW, GUN, false), Some(2));
        let crowd = [p(0.0, 0), p(1.0, 0), p(2.0, 0), p(3.0, 0), p(-70.0, 0)];
        assert_eq!(victim(&crowd, &c, 0, FELLOW, GUN, false), Some(4));
        assert_eq!(victim(&crowd, &c, 0, FELLOW, GUN, true), Some(1));
    }

    #[test]
    fn around_reads_reach_and_flags() {
        let people = [p(0.0, 0), p(5.0, GUN), p(6.0, FELLOW), p(7.0, 0)];
        assert_eq!(around(&people, 0, 7.0, 0, FELLOW), vec![1, 3]);
        assert_eq!(around(&people, 0, 6.5, 0, 0), vec![1, 2]);
        assert_eq!(around(&people, 0, f64::INFINITY, GUN, 0), vec![1]);
    }
}
