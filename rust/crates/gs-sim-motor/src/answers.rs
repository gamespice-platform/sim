//! The answers a players' loop's rows already gave, by row: a row taken back and ticked again with
//! the same question to the bit is answered from here instead of by the engine's casts.
//!
//! A map volume that moves one player takes every later row back, though only the rows whose
//! gathered hulls hold that player can come out differently. A whole tick is a function of its
//! input row, its tunables, its masks and the boxes it gathered (the engine's space stands still
//! between a loop's rows, as it must for a row to be ticked ahead of its turn at all), so equal
//! bits in means equal bits out. Answers live for one loop ([`Answers::begin`]).

/// One row's last question and answer.
#[derive(Default)]
struct Kept {
    /// The loop it was asked in; another loop's answer is never used.
    tick: u64,
    ints: Vec<i64>,
    bits: Vec<u64>,
    out: Vec<f64>,
}

/// The rows' kept answers, and the question being asked.
#[derive(Default)]
pub struct Answers {
    tick: u64,
    rows: Vec<Kept>,
    ints: Vec<i64>,
    bits: Vec<u64>,
    /// Rows answered from here since the count was last cleared.
    pub reused: i64,
}

impl Answers {
    /// Starts a players' loop: no earlier answer holds any more.
    pub fn begin(&mut self) {
        self.tick += 1;
    }

    /// Sets the question: `ints` (the body, masks and modes), then every float of `floats` by its
    /// bits (-0.0 is not 0.0, a NaN equals itself), each slice with its length.
    pub fn ask<'a>(&mut self, ints: &[i64], floats: impl IntoIterator<Item = &'a [f64]>) {
        self.ints.clear();
        self.ints.extend_from_slice(ints);
        self.bits.clear();
        for f in floats {
            self.bits.push(f.len() as u64);
            self.bits.extend(f.iter().map(|v| v.to_bits()));
        }
    }

    /// Adds a gathered box's six values to the question.
    pub fn ask_box(&mut self, b: [f32; 6]) {
        self.bits.extend(b.iter().map(|v| v.to_bits() as u64));
    }

    /// Appends row `row`'s kept answer to `out` if it was asked this very question in this loop.
    pub fn answer(&mut self, row: usize, out: &mut Vec<f64>) -> bool {
        let Some(k) = self.rows.get(row) else {
            return false;
        };
        if self.tick == 0 || k.tick != self.tick || k.ints != self.ints || k.bits != self.bits {
            return false;
        }
        out.extend_from_slice(&k.out);
        self.reused += 1;
        true
    }

    /// Keeps `out` as row `row`'s answer to the question asked.
    pub fn keep(&mut self, row: usize, out: &[f64]) {
        if self.rows.len() <= row {
            self.rows.resize_with(row + 1, Kept::default);
        }
        let k = &mut self.rows[row];
        k.tick = self.tick;
        std::mem::swap(&mut k.ints, &mut self.ints);
        std::mem::swap(&mut k.bits, &mut self.bits);
        k.out.clear();
        k.out.extend_from_slice(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(
        a: &mut Answers,
        row: usize,
        ints: &[i64],
        sp: &[f64],
        b: [f32; 6],
    ) -> Option<Vec<f64>> {
        a.ask(ints, [sp]);
        a.ask_box(b);
        let mut out = vec![9.0];
        a.answer(row, &mut out).then_some(out)
    }

    fn told(a: &mut Answers, row: usize, ints: &[i64], sp: &[f64], b: [f32; 6], out: &[f64]) {
        a.ask(ints, [sp]);
        a.ask_box(b);
        a.keep(row, out);
    }

    #[test]
    fn same_question_same_loop() {
        let mut a = Answers::default();
        a.begin();
        assert!(asked(&mut a, 2, &[1], &[1.0, f64::NAN], [0.5; 6]).is_none());
        told(&mut a, 2, &[1], &[1.0, f64::NAN], [0.5; 6], &[3.0, 4.0]);
        let again = asked(&mut a, 2, &[1], &[1.0, f64::NAN], [0.5; 6]);
        assert_eq!(again, Some(vec![9.0, 3.0, 4.0]));
        assert_eq!(a.reused, 1);
        // Another row, body, input or box asks something else.
        assert!(asked(&mut a, 1, &[1], &[1.0, f64::NAN], [0.5; 6]).is_none());
        assert!(asked(&mut a, 2, &[2], &[1.0, f64::NAN], [0.5; 6]).is_none());
        assert!(asked(&mut a, 2, &[1], &[1.5, f64::NAN], [0.5; 6]).is_none());
        assert!(asked(&mut a, 2, &[1], &[1.0, f64::NAN], [0.25; 6]).is_none());
        a.begin();
        assert!(asked(&mut a, 2, &[1], &[1.0, f64::NAN], [0.5; 6]).is_none());
    }

    #[test]
    fn signed_zero_and_no_loop() {
        let mut a = Answers::default();
        told(&mut a, 0, &[], &[0.0], [0.0; 6], &[1.0]);
        assert!(asked(&mut a, 0, &[], &[0.0], [0.0; 6]).is_none());
        a.begin();
        told(&mut a, 0, &[], &[0.0], [0.0; 6], &[1.0]);
        assert!(asked(&mut a, 0, &[], &[-0.0], [0.0; 6]).is_none());
        assert!(asked(&mut a, 0, &[], &[0.0], [-0.0; 6]).is_none());
        assert!(asked(&mut a, 0, &[], &[0.0], [0.0; 6]).is_some());
    }
}
