//! The resident player state table: one row per player, kept across ticks at a slot that stays its
//! own until removed (removed slots are reused). The script writes a value when it changes
//! ([`States::set`], push on write); native phases read it from here (pull on read), so nothing is
//! packed again each tick. Position, velocity, view yaw, mode and crouch are not columns the script
//! pushes: they are read from the player's resident motor row ([`States::sense`]'s `motor`), and
//! only a player without one uses the [`POSITION`], [`VELOCITY`] and [`YAW`] columns.

use crate::table::{COL_CROUCH, COL_MODE, COL_POSITION, COL_STRIDE, COL_VELOCITY};
use crate::vitals::Regen;

/// Columns of a row.
pub const TEAM: usize = 0;
/// 0 or 1.
pub const ALIVE: usize = 1;
pub const HEALTH: usize = 2;
pub const MAX_HEALTH: usize = 3;
pub const ARMOUR: usize = 4;
/// The tick the player last took damage on.
pub const LAST_HURT: usize = 5;
/// The eye and the point a bot aims at, metres above the feet.
pub const EYE_HEIGHT: usize = 6;
pub const AIM_HEIGHT: usize = 7;
pub const PITCH: usize = 8;
/// The weapon in hand as the game numbers it (0: none).
pub const WEAPON: usize = 9;
/// Feet x, y, z, of a player with no motor row.
pub const POSITION: usize = 10;
/// Velocity x, y, z, of a player with no motor row.
pub const VELOCITY: usize = 13;
/// View yaw, of a player with no motor row.
pub const YAW: usize = 16;
/// Columns per row.
pub const COLUMNS: usize = 17;

/// `GSFpsState`'s yaw column.
const COL_YAW: usize = 12;

/// Floats per row of [`Sense::write`].
pub const SENSE_STRIDE: usize = 17;

/// What another player can sense of one, joined from its row and its resident motor row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sense {
    pub id: i64,
    pub team: i64,
    pub alive: bool,
    /// Whether position to crouch came from the resident motor row.
    pub motor: bool,
    /// Health over max health; 1 with no max health.
    pub health: f64,
    pub eye_height: f64,
    pub aim_height: f64,
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub mode: i64,
    pub crouch: f64,
}

impl Sense {
    /// `[id, alive, motor, team, health, eye height, aim height, position xyz, velocity xyz, yaw,
    /// pitch, mode, crouch]`: [`SENSE_STRIDE`] floats.
    pub fn write(&self, out: &mut Vec<f64>) {
        let (p, v) = (self.position, self.velocity);
        out.extend_from_slice(&[
            self.id as f64,
            f64::from(u8::from(self.alive)),
            f64::from(u8::from(self.motor)),
            self.team as f64,
            self.health,
            self.eye_height,
            self.aim_height,
            p[0],
            p[1],
            p[2],
            v[0],
            v[1],
            v[2],
            self.yaw,
            self.pitch,
            self.mode as f64,
            self.crouch,
        ]);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    id: i64,
    cols: [f64; COLUMNS],
    regen: Regen,
}

/// The table.
#[derive(Default, Debug)]
pub struct States {
    rows: Vec<Option<Row>>,
    free: Vec<usize>,
    /// The players' slots in the order the tick runs them.
    roster: Vec<usize>,
    /// Values changed since the last [`Self::reset_writes`].
    pub writes: i64,
}

impl States {
    /// A row for player `id`, alive with 1 of 1 health; the row it already has, if any.
    pub fn add(&mut self, id: i64) -> usize {
        if let Some(slot) = self.slot_of(id) {
            return slot;
        }
        let mut cols = [0.0; COLUMNS];
        cols[ALIVE] = 1.0;
        cols[HEALTH] = 1.0;
        cols[MAX_HEALTH] = 1.0;
        let row = Some(Row {
            id,
            cols,
            regen: Regen::default(),
        });
        if let Some(slot) = self.free.pop() {
            self.rows[slot] = row;
            return slot;
        }
        self.rows.push(row);
        self.rows.len() - 1
    }

    /// Drops the row at `slot`, from the roster too; false when there was none.
    pub fn remove(&mut self, slot: usize) -> bool {
        if self.rows.get_mut(slot).and_then(Option::take).is_none() {
            return false;
        }
        self.free.push(slot);
        self.roster.retain(|&s| s != slot);
        true
    }

    pub fn slot_of(&self, id: i64) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| r.as_ref().is_some_and(|r| r.id == id))
    }

    pub fn id(&self, slot: usize) -> Option<i64> {
        Some(self.rows.get(slot)?.as_ref()?.id)
    }

    /// Rows held.
    pub fn len(&self) -> usize {
        self.rows.len() - self.free.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Writes `values` into `slot`'s columns from `col` on; false (nothing written) when there is
    /// no such row or the values run past its end.
    pub fn set(&mut self, slot: usize, col: usize, values: &[f64]) -> bool {
        let Some(row) = self.rows.get_mut(slot).and_then(Option::as_mut) else {
            return false;
        };
        let Some(into) = col
            .checked_add(values.len())
            .and_then(|end| row.cols.get_mut(col..end))
        else {
            return false;
        };
        for (held, &value) in into.iter_mut().zip(values) {
            if *held != value {
                *held = value;
                self.writes += 1;
            }
        }
        true
    }

    pub fn cols(&self, slot: usize) -> Option<&[f64; COLUMNS]> {
        Some(&self.rows.get(slot)?.as_ref()?.cols)
    }

    /// `slot`'s regeneration rules; false when there is no such row.
    pub fn set_regen(&mut self, slot: usize, regen: Regen) -> bool {
        let row = self.rows.get_mut(slot).and_then(Option::as_mut);
        row.map(|r| r.regen = regen).is_some()
    }

    pub fn regen(&self, slot: usize) -> Option<Regen> {
        Some(self.rows.get(slot)?.as_ref()?.regen)
    }

    /// The players in the order the tick runs them; false (roster unchanged) when a slot has no row.
    pub fn set_roster(&mut self, slots: &[i64]) -> bool {
        let found: Option<Vec<usize>> = slots
            .iter()
            .map(|&s| usize::try_from(s).ok().filter(|&s| self.cols(s).is_some()))
            .collect();
        let Some(roster) = found else {
            return false;
        };
        self.roster = roster;
        true
    }

    pub fn roster(&self) -> &[usize] {
        &self.roster
    }

    /// The roster ids, in the tick's order, whose hold must change: living and not in `held` while `want`, or
    /// held and either dead or not wanted.
    pub fn hold_moves(&self, held: &[i64], want: bool) -> Vec<i64> {
        let held: std::collections::HashSet<i64> = held.iter().copied().collect();
        let rows = self
            .roster
            .iter()
            .filter_map(|&s| self.rows.get(s)?.as_ref());
        rows.filter(|r| (want && r.cols[ALIVE] != 0.0) != held.contains(&r.id))
            .map(|r| r.id)
            .collect()
    }

    /// `slot`'s player as others sense it, `motor` its resident motor row's columns when it has any.
    pub fn sense(&self, slot: usize, motor: Option<&[f64]>) -> Option<Sense> {
        let row = self.rows.get(slot)?.as_ref()?;
        let c = &row.cols;
        let three = |a: &[f64], at: usize| [a[at], a[at + 1], a[at + 2]];
        let m = motor.filter(|m| m.len() >= COL_STRIDE);
        let (position, velocity, yaw, mode, crouch) = match m {
            Some(m) => (
                three(m, COL_POSITION),
                three(m, COL_VELOCITY),
                m[COL_YAW],
                m[COL_MODE] as i64,
                m[COL_CROUCH],
            ),
            None => (three(c, POSITION), three(c, VELOCITY), c[YAW], 0, 0.0),
        };
        Some(Sense {
            id: row.id,
            team: c[TEAM] as i64,
            alive: c[ALIVE] != 0.0,
            motor: m.is_some(),
            health: if c[MAX_HEALTH] > 0.0 {
                c[HEALTH] / c[MAX_HEALTH]
            } else {
                1.0
            },
            eye_height: c[EYE_HEIGHT],
            aim_height: c[AIM_HEIGHT],
            position,
            velocity,
            yaw,
            pitch: c[PITCH],
            mode,
            crouch,
        })
    }

    pub fn reset_writes(&mut self) {
        self.writes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_stays_until_removed_and_is_reused_clean() {
        let mut t = States::default();
        let a = t.add(7);
        let b = t.add(9);
        assert_eq!((a, b, t.add(7), t.len()), (0, 1, 0, 2));
        assert!(t.set(a, TEAM, &[2.0]));
        assert!(t.set_roster(&[1, 0]));
        assert!(t.remove(a));
        assert!(!t.remove(a));
        assert_eq!(t.roster(), &[1]);
        assert_eq!(t.slot_of(7), None);
        let c = t.add(11);
        assert_eq!((c, t.id(c), t.cols(c).unwrap()[TEAM]), (0, Some(11), 0.0));
    }

    #[test]
    fn only_a_changed_value_counts_as_a_write() {
        let mut t = States::default();
        let a = t.add(1);
        assert!(t.set(a, ALIVE, &[1.0, 40.0, 100.0]));
        assert_eq!(t.writes, 2);
        assert!(t.set(a, ALIVE, &[1.0, 40.0, 100.0]));
        assert_eq!(t.writes, 2);
    }

    #[test]
    fn only_players_whose_hold_must_change_are_named() {
        let mut t = States::default();
        let slots: Vec<i64> = [5, 6, 7, 8].iter().map(|&id| t.add(id) as i64).collect();
        assert!(t.set_roster(&slots));
        assert!(t.set(1, ALIVE, &[0.0]));
        assert!(t.set(2, ALIVE, &[0.0]));
        assert_eq!(t.hold_moves(&[], true), [5, 8]);
        assert_eq!(t.hold_moves(&[5, 6], true), [6, 8]);
        assert_eq!(t.hold_moves(&[5, 6], false), [5, 6]);
        assert!(t.hold_moves(&[5, 8], true).is_empty());
    }

    #[test]
    fn a_write_out_of_range_changes_nothing() {
        let mut t = States::default();
        let a = t.add(1);
        assert!(!t.set(a, COLUMNS - 1, &[1.0, 2.0]));
        assert!(!t.set(a, usize::MAX, &[1.0]));
        assert!(!t.set(5, TEAM, &[1.0]));
        assert_eq!((t.writes, t.cols(a).unwrap()[YAW]), (0, 0.0));
        assert!(!t.set_roster(&[0, 4]));
        assert!(!t.set_roster(&[-1]));
        assert!(t.roster().is_empty());
    }

    #[test]
    fn senses_come_from_the_motor_row_when_there_is_one() {
        let mut t = States::default();
        let a = t.add(3);
        t.set(a, TEAM, &[2.0, 1.0, 25.0, 125.0]);
        t.set(a, EYE_HEIGHT, &[1.6, 1.2, -10.0]);
        t.set(a, POSITION, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 90.0]);
        let bare = t.sense(a, None).unwrap();
        assert_eq!((bare.team, bare.alive, bare.motor), (2, true, false));
        assert_eq!((bare.health, bare.pitch, bare.yaw), (0.2, -10.0, 90.0));
        assert_eq!(bare.position, [1.0, 2.0, 3.0]);
        let m: Vec<f64> = (0..COL_STRIDE).map(|i| i as f64 + 100.0).collect();
        let s = t.sense(a, Some(&m)).unwrap();
        assert_eq!(s.position, [100.0, 101.0, 102.0]);
        assert_eq!(s.velocity, [103.0, 104.0, 105.0]);
        assert_eq!(
            (s.motor, s.yaw, s.mode, s.crouch),
            (true, 112.0, 109, 130.0)
        );
        assert_eq!(t.sense(a, Some(&m[..5])), Some(bare));
        let mut out = Vec::new();
        s.write(&mut out);
        assert_eq!(out.len(), SENSE_STRIDE);
    }

    #[test]
    fn no_max_health_reads_as_full() {
        let mut t = States::default();
        let a = t.add(3);
        t.set(a, HEALTH, &[0.0, 0.0]);
        assert_eq!(t.sense(a, None).unwrap().health, 1.0);
    }
}
