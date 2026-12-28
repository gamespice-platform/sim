//! `GSNpcDirectorStress` (GameSpice NPC AI Director) for every player at once: how hard each is having it.

use crate::skill::{Deed, Rules, Skill};

/// Numbers per player in [`Table::rows`] and [`Table::take`]: position (3), health as reported, value, travelled,
/// last loss, last health, last position (3), seeded.
pub const STRIDE: usize = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    pub position: [f32; 3],
    pub health: f64,
    pub value: f64,
    pub travelled: f64,
    pub last_loss: f64,
    last_health: f64,
    last_position: [f32; 3],
    seeded: bool,
}

/// `GSNpcDirectorRules`' share of the estimate.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rates {
    pub per_damage: f64,
    pub per_threat: f64,
    pub decay: f64,
}

/// The engine's `clampf(v, 0.0, 1.0)`.
fn unit(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

impl Row {
    /// `GSNpcDirectorStress.advance`, statement for statement.
    fn advance(&mut self, rates: &Rates, threats: i32, delta: f64) {
        self.health = unit(self.health);
        if !self.seeded {
            self.seeded = true;
            self.last_health = self.health;
            self.last_position = self.position;
        }
        let lost = (self.last_health - self.health).max(0.0);
        self.last_health = self.health;
        self.last_loss = lost;
        let x = self.last_position[0] - self.position[0];
        let z = self.last_position[2] - self.position[2];
        self.travelled += f64::from((x * x + z * z).sqrt());
        self.last_position = self.position;
        self.value += lost * rates.per_damage;
        self.value += f64::from(threats) * rates.per_threat * delta;
        self.value -= rates.decay * delta;
        self.value = unit(self.value);
    }

    fn read(v: &[f64; STRIDE]) -> Self {
        let at = |i: usize| [v[i] as f32, v[i + 1] as f32, v[i + 2] as f32];
        Self {
            position: at(0),
            health: v[3],
            value: v[4],
            travelled: v[5],
            last_loss: v[6],
            last_health: v[7],
            last_position: at(8),
            seeded: v[11] != 0.0,
        }
    }

    fn write(&self, out: &mut Vec<f64>) {
        out.extend(self.position.map(f64::from));
        out.extend([
            self.health,
            self.value,
            self.travelled,
            self.last_loss,
            self.last_health,
        ]);
        out.extend(self.last_position.map(f64::from));
        out.push(f64::from(u8::from(self.seeded)));
    }
}

/// The players in the director's order.
#[derive(Debug, Default)]
pub struct Table {
    players: Vec<Row>,
    skills: Vec<Skill>,
}

impl Table {
    /// A row for a player just reported, unhurt; its slot is the last one.
    pub fn join(&mut self) -> usize {
        self.players.push(Row {
            health: 1.0,
            last_health: 1.0,
            ..Row::default()
        });
        self.skills.push(Skill::default());
        self.players.len() - 1
    }

    /// Forgets a player; every later slot moves down by one.
    pub fn leave(&mut self, slot: usize) -> bool {
        let known = slot < self.players.len();
        if known {
            self.players.remove(slot);
            self.skills.remove(slot);
        }
        known
    }

    /// One tick of every player's skill, from the health the last [`Table::advance`] saw them lose.
    pub fn advance_skill(&mut self, rules: &Rules, delta: f64) {
        for (skill, row) in self.skills.iter_mut().zip(&self.players) {
            skill.advance(rules, row.last_loss, delta);
        }
    }

    pub fn note(&mut self, slot: usize, deed: Deed) -> bool {
        self.skills.get_mut(slot).map(|s| s.note(deed)).is_some()
    }

    /// One player's skill multiplier; 1 for nobody.
    #[must_use]
    pub fn multiplier(&self, slot: usize, rules: &Rules) -> f64 {
        self.skills.get(slot).map_or(1.0, |s| s.multiplier(rules))
    }

    /// The population the party is worth: `peak` a player by skill, `t` of the way to `relax`.
    #[must_use]
    pub fn skilled_total(&self, rules: &Rules, peak: f64, relax: f64, t: f64) -> f64 {
        self.skills.iter().fold(0.0, |total, s| {
            let peak = peak * s.multiplier(rules);
            total + peak + (relax - peak) * t
        })
    }

    /// Replaces every player; false (and no change) when `rows` is not whole rows.
    pub fn take(&mut self, rows: &[f64]) -> bool {
        let whole = rows.len().is_multiple_of(STRIDE);
        if whole {
            self.players = rows.as_chunks().0.iter().map(Row::read).collect();
            self.skills.resize(self.players.len(), Skill::default());
        }
        whole
    }

    pub fn rows(&self) -> Vec<f64> {
        let mut out = Vec::with_capacity(self.players.len() * STRIDE);
        self.players.iter().for_each(|p| p.write(&mut out));
        out
    }

    pub fn players(&self) -> &[Row] {
        &self.players
    }

    /// Where the player at `slot` is and what health they have left; false for no such slot.
    pub fn report(&mut self, slot: usize, position: [f32; 3], health: f64) -> bool {
        let row = self.players.get_mut(slot);
        row.map(|r| (r.position, r.health) = (position, health))
            .is_some()
    }

    /// One tick for everybody. `threats` is a count per player, or empty for none; any other length changes nothing
    /// and answers false.
    pub fn advance(&mut self, rates: &Rates, threats: &[i32], delta: f64) -> bool {
        if !threats.is_empty() && threats.len() != self.players.len() {
            return false;
        }
        for (i, p) in self.players.iter_mut().enumerate() {
            p.advance(rates, threats.get(i).copied().unwrap_or(0), delta);
        }
        true
    }

    /// The party's stress: the worst player's, or the average; 0 with nobody.
    pub fn stress(&self, of_worst: bool) -> f64 {
        if self.players.is_empty() {
            return 0.0;
        }
        let values = self.players.iter().map(|p| p.value);
        if of_worst {
            values.fold(0.0, f64::max)
        } else {
            values.fold(0.0, |a, v| a + v) / self.players.len() as f64
        }
    }

    /// How far the least-travelled player has come; 0 with nobody.
    pub fn travel(&self) -> f64 {
        let least = self.players.iter().map(|p| p.travelled).reduce(f64::min);
        least.unwrap_or(0.0)
    }

    pub fn reset_travel(&mut self) {
        self.players.iter_mut().for_each(|p| p.travelled = 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: Rates = Rates {
        per_damage: 2.0,
        per_threat: 0.5,
        decay: 0.25,
    };

    fn two() -> Table {
        let mut t = Table::default();
        assert!(t.take(&[0.0; STRIDE * 2]));
        assert!(t.report(0, [0.0; 3], 1.0) && t.report(1, [5.0, 0.0, 0.0], 0.5));
        assert!(!t.report(2, [0.0; 3], 1.0));
        t
    }

    #[test]
    fn the_first_tick_seeds_and_later_losses_count() {
        let mut t = two();
        assert!(t.advance(&RATES, &[], 1.0));
        assert_eq!(t.stress(true), 0.0);
        t.report(0, [3.0, 9.0, 4.0], 0.75);
        assert!(t.advance(&RATES, &[0, 1], 1.0));
        assert_eq!(t.players()[0].last_loss, 0.25);
        assert_eq!(t.players()[0].travelled, 5.0, "only the horizontal counts");
        assert_eq!(t.players()[0].value, 0.25);
        assert_eq!(t.players()[1].value, 0.25);
        assert_eq!(t.travel(), 0.0);
        assert_eq!(t.stress(false), 0.25);
    }

    #[test]
    fn a_wrong_count_changes_nothing() {
        let mut t = two();
        let before = t.rows();
        assert!(!t.advance(&RATES, &[1], 1.0));
        assert!(!t.take(&[1.0]));
        assert_eq!(t.rows(), before);
    }

    #[test]
    fn rows_come_back_as_taken() {
        let mut t = two();
        t.advance(&RATES, &[3, 0], 0.1);
        t.report(0, [1.5, 2.0, -3.0], 0.2);
        t.advance(&RATES, &[3, 0], 0.1);
        let rows = t.rows();
        let mut other = Table::default();
        assert!(other.take(&rows));
        assert_eq!(other.players(), t.players());
        other.reset_travel();
        assert_eq!(other.travel(), 0.0);
        assert_eq!(Table::default().stress(true), 0.0);
    }
}
