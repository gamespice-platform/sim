//! An arsenal's own state as plain rows of numbers, to seed it from a script `GSWeaponArsenal` and to write a script
//! one back: the clocks `snapshot`/`restore` carry, every carried weapon with its spread and recoil, and the pools.
//! A key the script's dictionary does not have is `NAN` here.

use crate::arsenal::{Arsenal, Slot};
use gs_sim_weapon::State;
use gs_sim_weapon::shot::RecoilState;

/// Values of [`Arsenal::clocks`]: slot in hand, slot before it, next use, use index, slot switched to, tick the switch
/// ends, holstering, reloading, tick the reload ends, burst shots left, tick the charge began, charge announced, ticks
/// the trigger is held, tick the fire buffer ends.
pub const CLOCKS: usize = 14;

/// Values per row of [`Arsenal::held`]: slot number, 1 on the shelf behind it, weapon, magazine, fire mode, then the
/// spread's `since, bloom, motion, factor, now` and the recoil's `n, tick, ax, ay`.
pub const HELD: usize = 14;

/// The whole number `v` is, if it is one.
fn whole(v: f64) -> Option<i64> {
    (v.is_finite() && v.fract() == 0.0 && v.abs() < 9.0e15).then_some(v as i64)
}

/// `None` = not a number this can be; `Some(None)` = the script's dictionary has no such key.
fn whole_or_absent(v: f64) -> Option<Option<i64>> {
    if v.is_nan() {
        Some(None)
    } else {
        whole(v).map(Some)
    }
}

fn real(v: f64) -> Option<f64> {
    (!v.is_nan()).then_some(v)
}

fn count(v: Option<i64>) -> f64 {
    v.map_or(f64::NAN, |n| n as f64)
}

fn row_of(number: i64, shelved: bool, s: &Slot) -> [f64; HELD] {
    [
        number as f64,
        f64::from(u8::from(shelved)),
        s.def as f64,
        s.magazine as f64,
        s.mode as f64,
        count(s.spread.since),
        s.spread.bloom.unwrap_or(f64::NAN),
        s.spread.motion.unwrap_or(f64::NAN),
        s.spread.factor.unwrap_or(f64::NAN),
        s.spread.now.unwrap_or(f64::NAN),
        count(s.recoil.n),
        count(s.recoil.tick),
        s.recoil.ax.unwrap_or(f64::NAN),
        s.recoil.ay.unwrap_or(f64::NAN),
    ]
}

fn slot_from(row: &[f64], defs: usize) -> Option<Slot> {
    Some(Slot {
        def: usize::try_from(whole(row[2])?).ok().filter(|d| *d < defs)?,
        magazine: whole(row[3])?,
        mode: whole(row[4])?,
        spread: State {
            since: whole_or_absent(row[5])?,
            bloom: real(row[6]),
            motion: real(row[7]),
            factor: real(row[8]),
            now: real(row[9]),
        },
        recoil: RecoilState {
            n: whole_or_absent(row[10])?,
            tick: whole_or_absent(row[11])?,
            ax: real(row[12]),
            ay: real(row[13]),
        },
    })
}

impl Arsenal {
    pub fn clocks(&self) -> [f64; CLOCKS] {
        let flag = |on: bool| f64::from(u8::from(on));
        [
            self.current as f64,
            self.previous as f64,
            self.next_use as f64,
            self.use_index as f64,
            self.switch_to as f64,
            self.switch_done as f64,
            flag(self.holstering),
            flag(self.reloading),
            self.reload_done as f64,
            self.burst_left as f64,
            self.charge_started as f64,
            flag(self.charge_announced),
            self.held_ticks as f64,
            self.buffer_until as f64,
        ]
    }

    /// Takes the clocks as they are; nothing is announced. Whether the row was one; a bad row changes nothing.
    pub fn set_clocks(&mut self, row: &[f64]) -> bool {
        if row.len() != CLOCKS {
            return false;
        }
        let mut n = [0i64; CLOCKS];
        for (to, from) in n.iter_mut().zip(row) {
            let Some(v) = whole(*from) else { return false };
            *to = v;
        }
        self.current = n[0];
        self.previous = n[1];
        self.next_use = n[2];
        self.use_index = n[3];
        self.switch_to = n[4];
        self.switch_done = n[5];
        self.holstering = n[6] != 0;
        self.reloading = n[7] != 0;
        self.reload_done = n[8];
        self.burst_left = n[9];
        self.charge_started = n[10];
        self.charge_announced = n[11] != 0;
        self.held_ticks = n[12];
        self.buffer_until = n[13];
        true
    }

    /// Every carried weapon, those in the slots first, then the shelves, each in the order it is kept.
    pub fn held(&self) -> Vec<[f64; HELD]> {
        let shown = self.slots.iter().map(|(n, s)| row_of(*n, false, s));
        let behind = self
            .shelf
            .iter()
            .flat_map(|(n, list)| list.iter().map(|s| row_of(*n, true, s)));
        shown.chain(behind).collect()
    }

    /// Carries exactly `rows` (whole rows of [`HELD`]) from now on, in that order. `defs` is how many weapons there
    /// are. Whether every row was a weapon in a slot of its own; one bad row changes nothing.
    pub fn set_held(&mut self, rows: &[f64], defs: usize) -> bool {
        if !rows.len().is_multiple_of(HELD) {
            return false;
        }
        let mut slots: Vec<(i64, Slot)> = Vec::new();
        let mut shelf: Vec<(i64, Vec<Slot>)> = Vec::new();
        for row in rows.as_chunks::<HELD>().0 {
            let (Some(number), Some(slot)) = (whole(row[0]), slot_from(row, defs)) else {
                return false;
            };
            if row[1] != 0.0 {
                match shelf.iter_mut().find(|(n, _)| *n == number) {
                    Some((_, list)) => list.push(slot),
                    None => shelf.push((number, vec![slot])),
                }
            } else if slots.iter().any(|(n, _)| *n == number) {
                return false;
            } else {
                slots.push((number, slot));
            }
        }
        self.slots = slots;
        self.shelf = shelf;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_round_trip() {
        let mut row = [0.0; HELD * 2];
        row[..HELD].copy_from_slice(&[
            1.0,
            0.0,
            0.0,
            12.0,
            1.0,
            40.0,
            0.5,
            f64::NAN,
            1.0,
            0.25,
            3.0,
            40.0,
            0.1,
            -0.2,
        ]);
        row[HELD..].fill(f64::NAN);
        row[HELD..HELD + 5].copy_from_slice(&[1.0, 1.0, 1.0, 7.0, 0.0]);
        let mut a = Arsenal::default();
        assert!(a.set_held(&row, 2));
        let out: Vec<f64> = a.held().into_iter().flatten().collect();
        assert_eq!(out.len(), row.len());
        for (x, y) in out.iter().zip(&row) {
            assert_eq!(x.to_bits(), y.to_bits());
        }
        let clocks: Vec<f64> = (0..CLOCKS as i64)
            .map(|i| {
                if matches!(i, 6 | 7 | 11) {
                    1.0
                } else {
                    i as f64
                }
            })
            .collect();
        assert!(a.set_clocks(&clocks));
        assert_eq!(a.clocks().to_vec(), clocks);
    }

    #[test]
    fn a_bad_row_changes_nothing() {
        let mut a = Arsenal::default();
        let mut row = [0.0; HELD];
        row[0] = 1.0;
        row[2] = 3.0;
        assert!(!a.set_held(&row, 2));
        assert!(!a.set_clocks(&[f64::NAN; CLOCKS]));
        assert!(a.held().is_empty());
    }
}
