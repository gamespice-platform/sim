//! Landing on a head hurts it: `GSStomp`, over a tick's falls.

use crate::shots::Combat;
use crate::turn::Site;
use crate::zones::Hull;
use gs_sim_damage::Damage;
use gs_sim_math::Vec3;
use gs_sim_players::state::{ALIVE, States, TEAM};
use std::collections::HashMap;

/// `GSStomp.LETHAL_DAMAGE`.
const LETHAL_DAMAGE: f64 = 100_000.0;

/// `GSStompRules`, with what the game adds to them.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub enabled: bool,
    /// 0 or less kills outright (`sv_stomp_damage` 0).
    pub damage: f64,
    /// The least speed of a fall that counts.
    pub min_speed: f64,
    /// How far the feet may be off the other's head.
    pub head_tolerance: f64,
    pub same_team: bool,
    /// The upward speed the faller leaves with; 0 = none.
    pub bounce: f64,
    pub cooldown_ticks: i64,
    pub kind: Option<usize>,
    pub weapon: Option<usize>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            enabled: false,
            damage: LETHAL_DAMAGE,
            min_speed: 4.0,
            head_tolerance: 0.35,
            same_team: false,
            bounce: 8.0,
            cooldown_ticks: 0,
            kind: None,
            weapon: None,
        }
    }
}

impl Rules {
    /// `GSStomp.amount`.
    fn amount(&self) -> f64 {
        if self.damage > 0.0 {
            self.damage
        } else {
            LETHAL_DAMAGE
        }
    }
}

/// One stomp that hurt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stomped {
    pub attacker: i64,
    pub victim: i64,
    pub fall: f64,
    pub at: Vec3,
    /// The upward speed to give the attacker; 0 = leave it.
    pub bounce: f64,
}

/// Who may stomp again when.
#[derive(Clone, Debug, Default)]
pub struct Stomps {
    pub rules: Rules,
    last: HashMap<i64, i64>,
}

impl Stomps {
    /// Forgets a player's wait, for one who respawned or left.
    pub fn forget(&mut self, id: i64) {
        self.last.remove(&id);
    }

    pub fn clear_waits(&mut self) {
        self.last.clear();
    }

    /// Resolves `falls` (player, speed) in order.
    pub(crate) fn step(
        &mut self,
        combat: &mut Combat,
        states: &mut States,
        site: &impl Site,
        hull: &Hull,
        falls: &[(i64, f64)],
        tick: i64,
    ) -> Vec<Stomped> {
        let mut out = Vec::new();
        if !self.rules.enabled {
            return out;
        }
        let mut others: Vec<(i64, usize)> = states
            .roster()
            .iter()
            .filter_map(|&s| Some((states.id(s)?, s)))
            .collect();
        others.sort_unstable();
        for &(id, fall) in falls {
            let last = self.last.get(&id).copied().unwrap_or(-1_000_000);
            if fall < self.rules.min_speed || tick - last < self.rules.cooldown_ticks {
                continue;
            }
            let Some((victim, at)) = self.under(states, site, hull, &others, id) else {
                continue;
            };
            self.last.insert(id, tick);
            let done = combat.hurt(
                states,
                Damage {
                    point: at,
                    weapon: self.rules.weapon,
                    tick,
                    ignores_teams: self.rules.same_team,
                    ..Damage::new(id, victim, self.rules.amount(), self.rules.kind)
                },
            );
            if done.refused.is_none() {
                out.push(Stomped {
                    attacker: id,
                    victim,
                    fall,
                    at,
                    bounce: self.rules.bounce.max(0.0),
                });
            }
        }
        out
    }

    /// The living player whose head `id` stands closest to, and where `id` stands.
    fn under(
        &self,
        states: &States,
        site: &impl Site,
        hull: &Hull,
        others: &[(i64, usize)],
        id: i64,
    ) -> Option<(i64, Vec3)> {
        let own = states.slot_of(id)?;
        let row = states.cols(own).filter(|c| c[ALIVE] != 0.0)?;
        let team = row[TEAM];
        let feet = at(site.cols(own)?);
        let mut best: Option<(i64, f64)> = None;
        for &(other, slot) in others {
            let Some(theirs) = states.cols(slot).filter(|c| c[ALIVE] != 0.0) else {
                continue;
            };
            if other == id || (!self.rules.same_team && team >= 0.0 && theirs[TEAM] == team) {
                continue;
            }
            let Some(there) = site.cols(slot).map(at) else {
                continue;
            };
            let gap = (f64::from(feet.y) - (f64::from(there.y) + hull.stand)).abs();
            let flat = Vec3::new(feet.x - there.x, 0.0, feet.z - there.z).length();
            if gap <= self.rules.head_tolerance
                && f64::from(flat) <= hull.radius * 2.0
                && best.is_none_or(|b| gap < b.1)
            {
                best = Some((other, gap));
            }
        }
        best.map(|b| (b.0, feet))
    }
}

fn at(cols: &[f64]) -> Vec3 {
    Vec3::new(cols[0] as f32, cols[1] as f32, cols[2] as f32)
}
