//! The exact volume test after the box cull: whether a body's segment touches any brush of a volume
//! (`GSMapVolume.touches_segment`), with the script's own mix of single and double precision.

/// What a column reaches below its feet, as `GSMapVolume.COLUMN_SLACK`.
pub const COLUMN_SLACK: f64 = 0.03;

/// One plane: its normal, then its distance.
pub type Plane = [f32; 4];

fn dot(p: &Plane, v: [f32; 3]) -> f64 {
    f64::from(p[0] * v[0] + p[1] * v[1] + p[2] * v[2])
}

/// Whether the segment from `from` along `span` touches any of `brushes`.
pub fn touches_segment(brushes: &[Vec<Plane>], from: [f32; 3], span: [f32; 3]) -> bool {
    brushes.iter().any(|planes| {
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for p in planes {
            let start = dot(p, from) - f64::from(p[3]) - 0.0001;
            let rate = dot(p, span);
            if rate.abs() < 0.000001 {
                if start > 0.0 {
                    return false;
                }
            } else if rate > 0.0 {
                t1 = t1.min(-start / rate);
            } else {
                t0 = t0.max(-start / rate);
            }
        }
        t0 <= t1
    })
}

/// Whether an upright column, its feet at `feet`, touches any of `brushes` (`GSMapVolume.touches_column`).
pub fn touches_column(brushes: &[Vec<Plane>], feet: [f32; 3], height: f64) -> bool {
    let from = [feet[0], feet[1] - COLUMN_SLACK as f32, feet[2]];
    touches_segment(brushes, from, [0.0, (height + COLUMN_SLACK) as f32, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_touches_the_brush_it_stands_in() {
        let cube = vec![
            [1.0, 0.0, 0.0, 1.0],
            [-1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, -1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 0.0, -1.0, 1.0],
        ];
        let brushes = [cube];
        assert!(touches_column(&brushes, [0.0, 0.0, 0.0], 1.8));
        assert!(touches_column(&brushes, [0.0, -2.5, 0.0], 1.8));
        assert!(touches_column(&brushes, [0.0, 1.02, 0.0], 1.8));
        assert!(!touches_column(&brushes, [0.0, 1.05, 0.0], 1.8));
        assert!(!touches_column(&brushes, [1.5, 0.0, 0.0], 1.8));
        assert!(!touches_column(&[], [0.0, 0.0, 0.0], 1.8));
    }
}
