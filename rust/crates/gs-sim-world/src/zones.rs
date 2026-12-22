//! Volumes of a map that hurt, heal or resupply whoever stands in them, once per wait while they stay.

use crate::shots::Combat;
use crate::turn::Site;
use gs_sim_damage::Damage;
use gs_sim_players::state::{ALIVE, States, TEAM};
use gs_sim_weapon::bullet::V3;
use std::collections::HashMap;

/// The motor's columns (`GSFpsStateColumns`).
const MODE: usize = 9;
const CROUCH: usize = 30;
/// `GSFpsState.Mode.NOCLIP`.
const NOCLIP: f64 = 2.0;

/// The box a player's body fills.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hull {
    pub radius: f64,
    pub stand: f64,
    pub crouch: f64,
    /// How far below the feet still counts as touching.
    pub below: f64,
}

impl Hull {
    /// Position and size with the feet at `feet`, `crouch` of the way down.
    fn at(&self, feet: V3, crouch: f64) -> Zone {
        let part = crouch.clamp(0.0, 1.0);
        let height = self.stand + (self.crouch - self.stand) * part;
        let wide = (self.radius * 2.0) as f32;
        Zone {
            position: [
                feet[0] - self.radius as f32,
                feet[1] - self.below as f32,
                feet[2] - self.radius as f32,
            ],
            size: [wide, (height + self.below) as f32, wide],
            ..Zone::default()
        }
    }
}

/// One box of a map.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zone {
    pub position: V3,
    pub size: V3,
    /// Health per second, below 0 heals; unused by a resupply.
    pub amount: f64,
    /// The one side it serves; 0 = everyone.
    pub team: i64,
}

impl Zone {
    /// `AABB.intersects`: boxes that only touch do not.
    fn meets(&self, other: &Zone) -> bool {
        (0..3).all(|i| {
            self.position[i] < other.position[i] + other.size[i]
                && self.position[i] + self.size[i] > other.position[i]
        })
    }

    fn serves(&self, team: i64) -> bool {
        self.team == 0 || self.team == team
    }
}

/// The volumes and every player's waits.
#[derive(Clone, Debug, Default)]
pub struct Zones {
    pub hurt: Vec<Zone>,
    pub supply: Vec<Zone>,
    /// Seconds one pulse of a hurting volume stands for.
    pub pulse: f64,
    pub pulse_ticks: i64,
    pub supply_ticks: i64,
    /// The damage type of a hurting volume.
    pub kind: Option<usize>,
    hurt_due: HashMap<(i64, usize), i64>,
    supply_due: HashMap<i64, i64>,
}

impl Zones {
    pub fn clear_waits(&mut self) {
        self.hurt_due.clear();
        self.supply_due.clear();
    }

    /// The box, side and id of every living player who is not flying through walls.
    fn stood(
        states: &States,
        site: &impl Site,
        hull: &Hull,
        slot: usize,
    ) -> Option<(i64, i64, Zone)> {
        let row = states.cols(slot).filter(|c| c[ALIVE] != 0.0)?;
        let cols = site.cols(slot).filter(|c| c[MODE] != NOCLIP)?;
        let feet = [cols[0] as f32, cols[1] as f32, cols[2] as f32];
        Some((
            states.id(slot)?,
            row[TEAM] as i64,
            hull.at(feet, cols[CROUCH]),
        ))
    }

    /// Hurts and heals whoever stands in a hurting volume. The wait is the volume's, so stepping out and in again
    /// brings no second pulse.
    pub(crate) fn hurts(
        &mut self,
        combat: &mut Combat,
        states: &mut States,
        site: &impl Site,
        hull: &Hull,
        tick: i64,
    ) {
        if self.hurt.is_empty() {
            return;
        }
        self.hurt_due.retain(|_, due| *due > tick);
        for slot in states.roster().to_vec() {
            let Some((id, team, body)) = Self::stood(states, site, hull, slot) else {
                continue;
            };
            for (index, zone) in self.hurt.iter().enumerate() {
                if !zone.serves(team)
                    || !zone.meets(&body)
                    || self.hurt_due.contains_key(&(id, index))
                {
                    continue;
                }
                self.hurt_due
                    .insert((id, index), tick + self.pulse_ticks.max(1));
                let amount = zone.amount * self.pulse;
                if amount < 0.0 {
                    combat.heal(states, slot, -amount);
                } else if amount > 0.0 && states.cols(slot).is_some_and(|c| c[ALIVE] != 0.0) {
                    combat.hurt(
                        states,
                        Damage {
                            tick,
                            ..Damage::new(0, id, amount, self.kind)
                        },
                    );
                }
            }
        }
    }

    /// The table slots a resupply serves this tick: the caller heals and refills them.
    pub(crate) fn supplies(
        &mut self,
        states: &States,
        site: &impl Site,
        hull: &Hull,
        tick: i64,
    ) -> Vec<usize> {
        if self.supply.is_empty() {
            return Vec::new();
        }
        self.supply_due.retain(|_, due| *due > tick);
        let mut out = Vec::new();
        for &slot in states.roster() {
            let Some((id, team, body)) = Self::stood(states, site, hull, slot) else {
                continue;
            };
            if self.supply_due.contains_key(&id)
                || !self.supply.iter().any(|z| z.serves(team) && z.meets(&body))
            {
                continue;
            }
            self.supply_due.insert(id, tick + self.supply_ticks.max(1));
            out.push(slot);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_that_only_touch_do_not_meet() {
        let one = Zone {
            size: [1.0; 3],
            ..Zone::default()
        };
        let beside = Zone {
            position: [1.0, 0.0, 0.0],
            ..one
        };
        assert!(!one.meets(&beside) && !beside.meets(&one));
        let into = Zone {
            position: [0.9, 0.0, 0.0],
            ..one
        };
        assert!(one.meets(&into) && into.meets(&one));
    }

    #[test]
    fn a_zone_of_one_side_leaves_the_other_alone() {
        let red = Zone {
            team: 1,
            ..Zone::default()
        };
        assert!(red.serves(1) && !red.serves(2));
        assert!(Zone::default().serves(2));
    }
}
