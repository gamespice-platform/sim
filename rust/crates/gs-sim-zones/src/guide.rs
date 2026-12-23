//! The line a course's cache draws from start to goal, asked for the way along it and its height.

/// A polyline; fewer than two points answer nothing useful, so a caller keeps its own rule there.
#[derive(Clone, Debug, Default)]
pub struct GuideLine {
    pub points: Vec<[f32; 3]>,
}

impl GuideLine {
    /// The leg nearest `p` on the floor plan and the place on it, 0 to 1; `long` squares its length.
    fn nearest(&self, p: [f32; 3], long: impl Fn(f32) -> f64) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        let mut best_d = f64::INFINITY;
        for (i, leg) in self.points.windows(2).enumerate() {
            let (a, b) = (leg[0], leg[1]);
            let seg = [b[0] - a[0], b[2] - a[2]];
            let from = [p[0] - a[0], p[2] - a[2]];
            let dot = f64::from(from[0] * seg[0] + 0.0 + from[1] * seg[1]);
            let square = seg[0] * seg[0] + 0.0 + seg[1] * seg[1];
            let t = clamp(dot / long(square).max(0.0001));
            let s = t as f32;
            let off = [a[0] + seg[0] * s - p[0], a[2] + seg[1] * s - p[2]];
            let d = f64::from(off[0] * off[0] + 0.0 + off[1] * off[1]);
            if d < best_d {
                best_d = d;
                best = Some((i, t));
            }
        }
        best
    }

    /// Metres along the line at its nearest place to `p`, on the floor plan.
    pub fn progress(&self, p: [f32; 3]) -> f64 {
        // The script squares a length it took the root of, which is not the sum of squares.
        let Some((at, t)) = self.nearest(p, |square| {
            let length = f64::from(square.sqrt());
            length * length
        }) else {
            return 0.0;
        };
        let mut along = 0.0;
        for leg in self.points.windows(2).take(at) {
            along += flat_length(leg);
        }
        along + t * flat_length(&self.points[at..])
    }

    /// The line's height at its nearest place to `p` on the floor plan; `p`'s own without a line.
    pub fn height(&self, p: [f32; 3]) -> f64 {
        match self.nearest(p, f64::from) {
            Some((i, t)) => {
                let (a, b) = (
                    f64::from(self.points[i][1]),
                    f64::from(self.points[i + 1][1]),
                );
                a + (b - a) * t
            }
            None => f64::from(p[1]),
        }
    }
}

fn flat_length(leg: &[[f32; 3]]) -> f64 {
    let d = [leg[1][0] - leg[0][0], leg[1][2] - leg[0][2]];
    f64::from((d[0] * d[0] + 0.0 + d[1] * d[1]).sqrt())
}

/// `clampf` to 0..1: a NaN goes through.
fn clamp(t: f64) -> f64 {
    t.clamp(0.0, 1.0)
}
