//! GSBotPickup's `_choose` and `gain`: which weapon lying about a quiet bot walks to. The script's
//! arithmetic in its order and precision (positions `f32`, the drop's numbers `f64`), and sight asked
//! for the same drops in the same order, so the native choice is the script's to the bit.

use crate::num::{Vec2, Vec3, scale3};

/// GSBotPickup.MIN_GAIN: least gain worth a walk.
pub const MIN_GAIN: f64 = 0.1;
/// GSBotPickup.LOW_AMMO: under this fraction of ammunition a bot wants more of the same slot.
pub const LOW_AMMO: f64 = 0.3;
/// One packed drop row (GSBotWorld's drop table): slot, value, ammo.
pub const STRIDE: usize = 3;
/// One packed loadout entry: slot, value, ammo (only the slots holding a dictionary).
pub const MINE_STRIDE: usize = 3;

/// `GSBotPickup.gain`: how much better a drop of `value` and `ammo` is than `mine` (value, ammo)
/// in its slot, `None` when the slot holds nothing.
#[inline]
pub fn gain(mine: Option<(f64, f64)>, value: f64, ammo: f64) -> f64 {
    let Some((mine_value, mine_ammo)) = mine else {
        return value;
    };
    let mut g = value - mine_value;
    if mine_ammo < LOW_AMMO && ammo > mine_ammo + 0.3 {
        // maxf(g, -0.05) as the engine's MAX: the first unless it is less than the second.
        g = if g < -0.05 { -0.05 } else { g } + 0.15;
    }
    g
}

/// The loadout entry of `slot` in `mine` (`MINE_STRIDE` each), as `me.loadout.get(slot)`.
#[inline]
pub fn mine_of(mine: &[f64], slot: f64) -> Option<(f64, f64)> {
    mine.as_chunks::<MINE_STRIDE>()
        .0
        .iter()
        .find(|e| e[0] == slot)
        .map(|e| (e[1], e[2]))
}

/// The drops a bot leaves alone: ids and, beside each, until when.
#[derive(Clone, Copy, Debug, Default)]
pub struct Skip<'a> {
    pub ids: &'a [i64],
    pub until: &'a [f64],
}

impl Skip<'_> {
    /// `float(_skip.get(id, -INF)) > now`.
    #[inline]
    pub fn holds(&self, id: i64, now: f64) -> bool {
        self.ids
            .iter()
            .position(|&x| x == id)
            .is_some_and(|i| self.until.get(i).is_some_and(|&t| t > now))
    }
}

/// What `_choose` reads besides the drops.
#[derive(Clone, Copy, Debug)]
pub struct ChooseIn {
    /// The bot's position.
    pub pos: Vec3,
    /// `p.pickup_range`, metres.
    pub range: f64,
    /// `p.through_walls >= 0.5`: no sight asked.
    pub through: bool,
    pub now: f64,
}

/// `GSBotPickup._choose` over the drop table (`ids`, `at`, `rows` of `STRIDE`): the row of the best
/// drop or `None`. `sees(to)` is the world's line of sight from the bot's eye to `to`, asked only
/// for a drop in range, worth a walk and not skipped, in row order, as the script asks it.
pub fn choose(
    ids: &[i64],
    at: &[Vec3],
    rows: &[f64],
    mine: &[f64],
    skip: Skip<'_>,
    inp: &ChooseIn,
    mut sees: impl FnMut(Vec3) -> bool,
) -> Option<usize> {
    let lift = scale3(Vec3::new(0.0, 1.0, 0.0), 0.3);
    let mut best: Option<usize> = None;
    let mut best_score = f64::NEG_INFINITY;
    for (i, (&id, &p)) in ids.iter().zip(at).enumerate() {
        if skip.holds(id, inp.now) {
            continue;
        }
        let dist = inp.pos.distance_to(p) as f64;
        if dist > inp.range {
            continue;
        }
        let row = &rows[i * STRIDE..i * STRIDE + STRIDE];
        let g = gain(mine_of(mine, row[0]), row[1], row[2]);
        if g < MIN_GAIN {
            continue;
        }
        if !inp.through && !sees(Vec3::new(p.x + lift.x, p.y + lift.y, p.z + lift.z)) {
            continue;
        }
        let score = g - dist * 0.02;
        if score > best_score {
            best_score = score;
            best = Some(i);
        }
    }
    best
}

/// GSBotPickup.STALE: a plan not stepped for this long is dropped.
pub const STALE: f64 = 0.5;
/// GSBotPickup.GIVE_UP: seconds a bot spends on one weapon.
pub const GIVE_UP: f64 = 12.0;
/// GSBotPickup.RETRY: seconds a weapon given up on is left alone.
pub const RETRY: f64 = 20.0;
/// GSBotPickup.REACH: how near the use key is pressed, metres.
pub const REACH: f64 = 1.1;

/// The weapons lying about: the drop table's columns.
#[derive(Clone, Copy, Debug)]
pub struct Floor<'a> {
    pub ids: &'a [i64],
    pub at: &'a [Vec3],
    pub rows: &'a [f64],
}

/// What a plan is judged by: the profile's values and the pickup's hold time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rules {
    /// `p.pickup_weapons >= 0.5`.
    pub on: bool,
    /// `p.through_walls >= 0.5`.
    pub through: bool,
    pub replan_every: f64,
    pub range: f64,
    pub reaction: f64,
    pub hold_time: f64,
}

/// Where to walk, and whether to hold use there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fetch {
    pub at: Vec3,
    pub press: bool,
}

/// GSBotPickup's state between thinks.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The weapon being fetched, -1 none.
    pub goal: i64,
    pub noticed_at: f64,
    /// When use went down, negative while it has not.
    pub pressed_at: f64,
    pub last: f64,
    pub look_next: f64,
    /// The weapons left alone and until when.
    pub skip_ids: Vec<i64>,
    pub skip_until: Vec<f64>,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            goal: -1,
            noticed_at: 0.0,
            pressed_at: -1.0,
            last: f64::NEG_INFINITY,
            look_next: f64::NEG_INFINITY,
            skip_ids: Vec::new(),
            skip_until: Vec::new(),
        }
    }
}

impl Plan {
    /// `GSBotPickup.cancel`.
    pub fn cancel(&mut self) {
        self.goal = -1;
        self.pressed_at = -1.0;
    }

    /// `GSBotPickup._drop`.
    fn drop_goal(&mut self, now: f64) {
        let until = now + RETRY;
        match self.skip_ids.iter().position(|&id| id == self.goal) {
            Some(i) => self.skip_until[i] = until,
            None => {
                self.skip_ids.push(self.goal);
                self.skip_until.push(until);
            }
        }
        self.cancel();
    }

    /// `GSBotPickup.step` for a quiet bot at `pos`. `ask` gives the loadout's rows and the sight
    /// ([`choose`]'s `mine` and `sees`), only when a weapon is to be chosen.
    pub fn step<S: FnMut(Vec3) -> bool>(
        &mut self,
        floor: &Floor<'_>,
        rules: &Rules,
        pos: Vec3,
        now: f64,
        ask: impl FnOnce() -> (Vec<f64>, S),
    ) -> Option<Fetch> {
        if now - self.last > STALE {
            self.cancel();
        }
        self.last = now;
        if !rules.on {
            self.cancel();
            return None;
        }
        let mut row = floor.ids.iter().position(|&id| id == self.goal);
        if self.goal != -1 && row.is_none() {
            self.cancel();
            return None;
        }
        if row.is_none() {
            if rules.replan_every > 0.0 {
                if now < self.look_next {
                    return None;
                }
                self.look_next = now + rules.replan_every;
            }
            if floor.ids.is_empty() {
                return None;
            }
            let (mine, sees) = ask();
            let inp = ChooseIn {
                pos,
                range: rules.range,
                through: rules.through,
                now,
            };
            let skip = Skip {
                ids: &self.skip_ids,
                until: &self.skip_until,
            };
            row = choose(floor.ids, floor.at, floor.rows, &mine, skip, &inp, sees);
            self.goal = floor.ids[row?];
            self.noticed_at = now;
        }
        let at = floor.at[row?];
        if now - self.noticed_at > GIVE_UP {
            self.drop_goal(now);
            return None;
        }
        if now - self.noticed_at < rules.reaction {
            return None;
        }
        let flat = Vec2::of(at.x as f64 - pos.x as f64, at.z as f64 - pos.z as f64);
        let near = (at.y as f64 - pos.y as f64).abs() < 2.0 && (flat.length() as f64) < REACH;
        if near {
            if self.pressed_at < 0.0 {
                self.pressed_at = now;
            } else if now - self.pressed_at > rules.hold_time {
                self.drop_goal(now);
                return None;
            }
        }
        Some(Fetch { at, press: near })
    }
}

/// `GSBotArms.ammo_fraction`: how full a weapon of `full` rounds (magazine plus reserve cap) is with
/// `magazine` and `reserve` left, 1 for an infinite reserve. The script's ints and its `f64` divide.
#[inline]
pub fn ammo_fraction(infinite: bool, full: i64, magazine: i64, reserve: i64) -> f64 {
    if infinite {
        return 1.0;
    }
    // clampf as the engine's CLAMP; the quotient of two ints is never NaN, so f64::clamp is the same.
    (magazine.wrapping_add(reserve) as f64 / full.max(1) as f64).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inp(range: f64, through: bool) -> ChooseIn {
        ChooseIn {
            pos: Vec3::new(0.0, 0.0, 0.0),
            range,
            through,
            now: 10.0,
        }
    }

    fn step(plan: &mut Plan, x: f32, now: f64) -> Option<Fetch> {
        let floor = Floor {
            ids: &[7],
            at: &[Vec3::new(5.0, 0.0, 0.0)],
            rows: &[1.0, 0.6, 1.0],
        };
        let rules = Rules {
            on: true,
            replan_every: 0.2,
            range: 20.0,
            reaction: 0.3,
            hold_time: 0.8,
            ..Default::default()
        };
        let ask = || (Vec::new(), |_| true);
        plan.step(&floor, &rules, Vec3::new(x, 0.0, 0.0), now, ask)
    }

    #[test]
    fn a_plan_notices_walks_presses_and_gives_up() {
        let mut plan = Plan::default();
        assert_eq!(step(&mut plan, 0.0, 10.0), None);
        assert_eq!((plan.goal, plan.noticed_at), (7, 10.0));
        assert!(!step(&mut plan, 0.0, 10.4).unwrap().press);
        assert!(step(&mut plan, 4.5, 10.8).unwrap().press);
        assert!(step(&mut plan, 4.5, 11.2).unwrap().press);
        assert_eq!(step(&mut plan, 4.5, 11.7), None);
        assert_eq!((plan.goal, plan.pressed_at), (-1, -1.0));
        assert_eq!(
            (&plan.skip_ids[..], &plan.skip_until[..]),
            (&[7][..], &[31.7][..])
        );
        // Left alone until then.
        assert_eq!(step(&mut plan, 4.5, 12.0), None);
        assert_eq!(plan.goal, -1);
    }

    #[test]
    fn a_plan_not_stepped_for_a_while_starts_over() {
        let mut plan = Plan::default();
        step(&mut plan, 0.0, 10.0);
        step(&mut plan, 0.0, 11.0);
        assert_eq!((plan.goal, plan.noticed_at), (7, 11.0));
    }

    #[test]
    fn gain_of_an_empty_slot_is_the_value() {
        assert_eq!(gain(None, 0.7, 0.0), 0.7);
    }

    #[test]
    fn low_ammo_wants_the_same_weapon_with_more() {
        // Same value, mine nearly dry, the drop full: maxf(0, -0.05) + 0.15.
        assert_eq!(gain(Some((0.5, 0.1)), 0.5, 1.0), 0.15);
        // A worse weapon is floored at -0.05 first.
        assert_eq!(gain(Some((0.9, 0.1)), 0.5, 1.0), -0.05 + 0.15);
        // Not dry enough: the plain difference.
        assert_eq!(gain(Some((0.5, 0.5)), 0.8, 1.0), 0.8 - 0.5);
    }

    #[test]
    fn choose_takes_the_best_score_in_range_and_in_sight() {
        let ids = [7, 8, 9, 10];
        let at = [
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(6.0, 0.0, 0.0),
            Vec3::new(50.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
        ];
        // slot, value, ammo: 8 is the best but hidden, 9 out of range, 10 skipped.
        let rows = [1.0, 0.6, 1.0, 1.0, 0.9, 1.0, 1.0, 2.0, 1.0, 1.0, 0.95, 1.0];
        let mine = [1.0, 0.3, 1.0];
        let skip = Skip {
            ids: &[10],
            until: &[30.0],
        };
        let mut asked = Vec::new();
        let got = choose(&ids, &at, &rows, &mine, skip, &inp(20.0, false), |to| {
            asked.push(to);
            to.x < 5.0
        });
        assert_eq!(got, Some(0));
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[0].y, 0.3f32);
        // Through walls nothing is asked and the hidden one wins.
        let got = choose(&ids, &at, &rows, &mine, skip, &inp(20.0, true), |_| {
            panic!("sight asked through walls")
        });
        assert_eq!(got, Some(1));
        // An expired skip is no skip.
        let skip = Skip {
            ids: &[10],
            until: &[5.0],
        };
        let got = choose(&ids, &at, &rows, &mine, skip, &inp(20.0, true), |_| true);
        assert_eq!(got, Some(3));
    }

    #[test]
    fn nothing_worth_a_walk_is_none() {
        let ids = [1];
        let at = [Vec3::new(1.0, 0.0, 0.0)];
        let rows = [0.0, 0.35, 1.0];
        let mine = [0.0, 0.3, 1.0];
        let (skip, i) = (Skip::default(), inp(20.0, true));
        let got = choose(&ids, &at, &rows, &mine, skip, &i, |_| true);
        assert_eq!(got, None);
    }

    #[test]
    fn ammo_fraction_is_the_scripts() {
        assert_eq!(ammo_fraction(true, 0, 0, 0), 1.0);
        assert_eq!(ammo_fraction(false, 120, 30, 60), 0.75);
        assert_eq!(ammo_fraction(false, 0, 0, 0), 0.0);
        assert_eq!(ammo_fraction(false, 0, 5, 0), 1.0);
        assert_eq!(ammo_fraction(false, 90, 30, 90), 1.0);
        assert_eq!(ammo_fraction(false, 90, -5, 0), 0.0);
        assert_eq!(ammo_fraction(false, 7, 1, 2), 3.0 / 7.0);
    }
}
