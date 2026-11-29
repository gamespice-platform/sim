//! A contact table kept from tick to tick ([`Resident`]): the caller hands this tick's records,
//! and only the rows whose record differs, to the bit, from the one kept in the same place are
//! worked out again; the rest keep last tick's values. The columns are those of a fresh
//! [`Columns::of`] on the same records, to the bit, whatever came before.

use crate::{Contact, ROW_FLOATS, STRIDE, contact, lift, row_flags, row_floats};

/// gs-bot's `GSBotContactTable` columns, one row per record.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Columns {
    pub points: Vec<[f32; 3]>,
    pub eyes: Vec<[f32; 3]>,
    pub positions: Vec<[f32; 3]>,
    pub velocities: Vec<[f32; 3]>,
    pub teams: Vec<i32>,
    pub alive: Vec<u8>,
    /// [`ROW_FLOATS`] per row.
    pub floats: Vec<f64>,
    pub flags: Vec<i32>,
}

impl Columns {
    /// The columns of every [`STRIDE`] record in `records`; `None` when they are not whole.
    pub fn of(records: &[f64], eye: f64, aim: f64, launch_enabled: bool) -> Option<Columns> {
        if !records.len().is_multiple_of(STRIDE) {
            return None;
        }
        let mut cols = Columns::default();
        for rec in records.as_chunks::<STRIDE>().0 {
            cols.push(&contact(rec, launch_enabled), eye, aim);
        }
        Some(cols)
    }

    /// Rows held.
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Keeps the first `n` rows.
    pub fn truncate(&mut self, n: usize) {
        self.points.truncate(n);
        self.eyes.truncate(n);
        self.positions.truncate(n);
        self.velocities.truncate(n);
        self.teams.truncate(n);
        self.alive.truncate(n);
        self.floats.truncate(n * ROW_FLOATS);
        self.flags.truncate(n);
    }

    /// Adds a row for `c`.
    pub fn push(&mut self, c: &Contact, eye: f64, aim: f64) {
        self.points.push(lift(c.position, aim));
        self.eyes.push(lift(c.position, eye));
        self.positions.push(c.position);
        self.velocities.push(c.velocity);
        self.teams.push(c.team as i32);
        self.alive.push(u8::from(c.alive));
        self.floats.extend_from_slice(&row_floats(c, eye, aim));
        self.flags.push(row_flags(c));
    }

    /// Writes row `i` (one of [`Columns::len`]) for `c`.
    pub fn set(&mut self, i: usize, c: &Contact, eye: f64, aim: f64) {
        self.points[i] = lift(c.position, aim);
        self.eyes[i] = lift(c.position, eye);
        self.positions[i] = c.position;
        self.velocities[i] = c.velocity;
        self.teams[i] = c.team as i32;
        self.alive[i] = u8::from(c.alive);
        self.floats[i * ROW_FLOATS..(i + 1) * ROW_FLOATS].copy_from_slice(&row_floats(c, eye, aim));
        self.flags[i] = row_flags(c);
    }
}

/// [`Columns`] kept from one [`Resident::update`] to the next with the records they came from.
#[derive(Clone, Debug, Default)]
pub struct Resident {
    records: Vec<f64>,
    cols: Columns,
    /// The eye and aim heights' bits and the launch flag the rows were worked out with.
    key: Option<(u64, u64, bool)>,
    /// Rows kept as they were, over every update.
    pub reused: u64,
    /// Rows worked out again (changed, new, or after a [`Resident::forget`]), over every update.
    pub written: u64,
    /// The rows the last update worked out, in order.
    rows: Vec<usize>,
}

impl Resident {
    /// The rows as the last [`Resident::update`] left them.
    pub fn columns(&self) -> &Columns {
        &self.cols
    }

    /// The rows the last [`Resident::update`] worked out (changed or new), in order; every other
    /// row holds what it held before.
    pub fn written_rows(&self) -> &[usize] {
        &self.rows
    }

    /// Drops the kept rows: the next update works every row out.
    pub fn forget(&mut self) {
        self.key = None;
        self.rows.clear();
        self.records.clear();
        self.cols.truncate(0);
    }

    /// Brings the rows to `records` (as [`Columns::of`] would make them): a row whose record is the
    /// one kept in its place, to the bit, under the same heights and launch flag, keeps its values.
    /// The rows written; `None`, with everything forgotten, when the records are not whole.
    pub fn update(
        &mut self,
        records: &[f64],
        eye: f64,
        aim: f64,
        launch_enabled: bool,
    ) -> Option<usize> {
        self.rows.clear();
        if !records.len().is_multiple_of(STRIDE) {
            self.forget();
            return None;
        }
        let key = (eye.to_bits(), aim.to_bits(), launch_enabled);
        if self.key != Some(key) {
            self.forget();
            self.key = Some(key);
        }
        let n = records.len() / STRIDE;
        let keep = self.cols.len().min(n);
        self.cols.truncate(keep);
        self.records.truncate(keep * STRIDE);
        let mut wrote = 0;
        for (i, rec) in records.as_chunks::<STRIDE>().0.iter().enumerate() {
            if i < keep {
                let held = &mut self.records[i * STRIDE..(i + 1) * STRIDE];
                if same_bits(held, rec) {
                    continue;
                }
                held.copy_from_slice(rec);
                self.cols.set(i, &contact(rec, launch_enabled), eye, aim);
            } else {
                self.records.extend_from_slice(rec);
                self.cols.push(&contact(rec, launch_enabled), eye, aim);
            }
            self.rows.push(i);
            wrote += 1;
        }
        self.written += wrote as u64;
        self.reused += (n - wrote) as u64;
        Some(wrote)
    }
}

fn same_bits(a: &[f64], b: &[f64]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ALIVE, CONTROLLER, HEAD, HEALTH};

    fn record(seed: u64, flags: u32) -> Vec<f64> {
        let mut r = vec![0.0; STRIDE];
        r[0] = flags as f64;
        r[1] = (seed % 3) as f64;
        r[2] = -0.25 + seed as f64 * 0.01;
        r[3] = 30.0 + seed as f64;
        r[4] = 120.0;
        for (i, v) in r[HEAD..].iter_mut().enumerate() {
            *v = 0.1 * i as f64 + 0.123_456_789 * seed as f64;
        }
        r
    }

    fn live(seed: u64) -> Vec<f64> {
        record(seed, CONTROLLER | ALIVE | HEALTH)
    }

    fn pack(rows: &[Vec<f64>]) -> Vec<f64> {
        rows.concat()
    }

    /// The kept columns equal a fresh fill of the same records, to the bit.
    fn check(res: &mut Resident, rows: &[Vec<f64>], eye: f64, aim: f64, launch: bool) -> usize {
        let r = pack(rows);
        let wrote = res.update(&r, eye, aim, launch).unwrap();
        let fresh = Columns::of(&r, eye, aim, launch).unwrap();
        assert_eq!(format!("{:?}", res.columns()), format!("{fresh:?}"));
        wrote
    }

    #[test]
    fn only_changed_rows_are_written_and_the_table_matches_a_fresh_one() {
        let mut res = Resident::default();
        let mut rows: Vec<Vec<f64>> = (1..=5).map(live).collect();
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 5);
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 0);
        // Moved.
        rows[2][HEAD] += 0.5;
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 1);
        assert_eq!(res.written_rows(), &[2]);
        // Death, then respawn somewhere else.
        rows[3] = record(4, CONTROLLER | HEALTH);
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 1);
        rows[3] = live(40);
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 1);
        // Join at the end.
        rows.push(live(6));
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 1);
        // Leave in the middle: the rows after it move up.
        rows.remove(1);
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 4);
        assert_eq!(res.written_rows(), &[1, 2, 3, 4]);
        // Leave at the end.
        rows.pop();
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 0);
        // Another height or launch flag works every row out.
        assert_eq!(check(&mut res, &rows, 1.5, 1.2, true), 4);
        assert_eq!(check(&mut res, &rows, 1.5, 1.2, false), 4);
        // -0.0 against 0.0 and a NaN, to the bit.
        rows[0][3] = -0.0;
        assert_eq!(check(&mut res, &rows, 1.5, 1.2, false), 1);
        rows[0][3] = 0.0;
        assert_eq!(check(&mut res, &rows, 1.5, 1.2, false), 1);
        rows[0][HEAD + 3] = f64::NAN;
        assert_eq!(check(&mut res, &rows, 1.5, 1.2, false), 1);
        assert_eq!(check(&mut res, &rows, 1.5, 1.2, false), 0);
        // No one.
        assert_eq!(check(&mut res, &[], 1.5, 1.2, false), 0);
        assert!(res.columns().is_empty());
    }

    #[test]
    fn broken_records_forget_and_forget_rewrites_every_row() {
        let mut res = Resident::default();
        let rows: Vec<Vec<f64>> = (1..=3).map(live).collect();
        check(&mut res, &rows, 1.6, 1.2, true);
        assert_eq!(res.update(&[1.0, 2.0], 1.6, 1.2, true), None);
        assert!(res.columns().is_empty());
        assert!(res.written_rows().is_empty());
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 3);
        res.forget();
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 3);
        assert_eq!(res.written, 9);
        assert_eq!(res.reused, 0);
        assert_eq!(check(&mut res, &rows, 1.6, 1.2, true), 0);
        assert_eq!(res.reused, 3);
    }
}
