//! Which runners and props are near enough to a bus for the script to ask about them.
//!
//! A narrowing only: every test here is wider than the script's by [`SLACK`], far more than the two can differ by
//! rounding, so nothing the script would pick is left out and the script's own test decides.

/// Metres added to every bound.
pub const SLACK: f64 = 0.01;

/// A bus's frame, turned round once: `to_local` is `transform.affine_inverse() * point`.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    origin: [f64; 3],
    inverse: [[f64; 3]; 3],
}

impl Frame {
    /// From the basis's rows and the origin; `None` when the basis cannot be turned round.
    #[must_use]
    pub fn new(rows: [[f32; 3]; 3], origin: [f32; 3]) -> Option<Self> {
        let m = rows.map(|row| row.map(f64::from));
        let cof = |r: usize, c: usize| {
            let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
            let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let det = m[0][0] * cof(0, 0) + m[0][1] * cof(0, 1) + m[0][2] * cof(0, 2);
        if !det.is_finite() || det.abs() < 1e-9 {
            return None;
        }
        let mut inverse = [[0.0; 3]; 3];
        for (r, row) in inverse.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = cof(c, r) / det;
            }
        }
        Some(Self {
            origin: origin.map(f64::from),
            inverse,
        })
    }

    #[must_use]
    pub fn to_local(&self, point: [f32; 3]) -> [f64; 3] {
        let d = offset(point, self.origin);
        self.inverse
            .map(|row| row[0] * d[0] + row[1] * d[1] + row[2] * d[2])
    }

    /// Whether `point` may be inside the box of these half sizes. A position that is not a number may be.
    #[must_use]
    pub fn may_cover(&self, point: [f32; 3], half: [f64; 3]) -> bool {
        let local = self.to_local(point);
        !(0..3).any(|i| local[i].abs() > half[i] + SLACK)
    }

    /// Whether `point` may be within `reach` of the origin. A position that is not a number may be.
    #[must_use]
    pub fn may_reach(&self, point: [f32; 3], reach: f64) -> bool {
        let d = offset(point, self.origin);
        let far = reach + SLACK;
        let outside = d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > far * far;
        !outside
    }
}

fn offset(point: [f32; 3], origin: [f64; 3]) -> [f64; 3] {
    [
        f64::from(point[0]) - origin[0],
        f64::from(point[1]) - origin[1],
        f64::from(point[2]) - origin[2],
    ]
}

pub mod pilot;
pub mod ramp;
pub mod roads;
pub mod streets;

#[cfg(test)]
mod tests;
