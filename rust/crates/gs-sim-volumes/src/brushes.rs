//! The exact volume test after the box cull: whether a body's segment touches any brush of a volume
//! (`GSMapVolume.touches_segment`), with the script's own mix of single and double precision.

/// What a column reaches below its feet, as `GSMapVolume.COLUMN_SLACK`.
pub const COLUMN_SLACK: f64 = 0.03;

/// One plane: its normal, then its distance.
pub type Plane = [f32; 4];

fn dot(p: &Plane, v: [f32; 3]) -> f64 {
    f64::from(p[0] * v[0] + p[1] * v[1] + p[2] * v[2])
}

/// How much narrower than its body the box of [`touches_body`] is, so one flush against a wall does not reach what
/// begins at the wall's far side.
pub const SIDE_SLACK: f64 = 0.01;

/// Whether the segment from `from` along `span` touches any of `brushes`.
pub fn touches_segment(brushes: &[Vec<Plane>], from: [f32; 3], span: [f32; 3]) -> bool {
    touches_swept(brushes, from, span, &[])
}

/// [`touches_segment`] for a box around the segment: `sides` are its half widths as vectors, in the brushes' frame.
/// Each plane is moved out by what the box reaches along it, as the engine sweeps a player's box; a brush wants the
/// planes [`boxed`] adds, or a sharp edge is reached from too far away.
pub fn touches_swept(
    brushes: &[Vec<Plane>],
    from: [f32; 3],
    span: [f32; 3],
    sides: &[[f32; 3]],
) -> bool {
    brushes.iter().any(|planes| {
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for p in planes {
            let reach: f64 = sides.iter().map(|s| dot(p, *s).abs()).sum();
            let start = dot(p, from) - f64::from(p[3]) - 0.0001 - reach;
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

/// Whether an upright body `radius` to each side touches any of `brushes`: its box, not the line up its middle.
pub fn touches_body(brushes: &[Vec<Plane>], feet: [f32; 3], height: f64, radius: f64) -> bool {
    let from = [feet[0], feet[1] - COLUMN_SLACK as f32, feet[2]];
    let span = [0.0, (height + COLUMN_SLACK) as f32, 0.0];
    let r = side(radius);
    touches_swept(brushes, from, span, &[[r, 0.0, 0.0], [0.0, 0.0, r]])
}

/// The half width [`touches_body`] tests for a body of `radius`.
pub fn side(radius: f64) -> f32 {
    (radius - SIDE_SLACK).max(0.0) as f32
}

fn corner(a: &Plane, b: &Plane, c: &Plane) -> Option<[f64; 3]> {
    let [a, b, c] = [a, b, c].map(|p| p.map(f64::from));
    let cross = |u: &[f64; 4], v: &[f64; 4]| {
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    };
    let (bc, ca, ab) = (cross(&b, &c), cross(&c, &a), cross(&a, &b));
    let det = a[0] * bc[0] + a[1] * bc[1] + a[2] * bc[2];
    (det.abs() > 1e-6)
        .then(|| [0, 1, 2].map(|k| (a[3] * bc[k] + b[3] * ca[k] + c[3] * ab[k]) / det))
}

/// The brush with the six planes of its own box added: the same solid, and one [`touches_swept`] reaches from no
/// further than the box. Unchanged when it has no corners.
pub fn boxed(mut planes: Vec<Plane>) -> Vec<Plane> {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for (i, a) in planes.iter().enumerate() {
        for (j, b) in planes.iter().enumerate().skip(i + 1) {
            for c in &planes[j + 1..] {
                let Some(v) = corner(a, b, c) else { continue };
                let inside = planes.iter().all(|p| {
                    let [x, y, z, d] = p.map(f64::from);
                    x * v[0] + y * v[1] + z * v[2] <= d + 0.001
                });
                if inside {
                    for k in 0..3 {
                        lo[k] = lo[k].min(v[k]);
                        hi[k] = hi[k].max(v[k]);
                    }
                }
            }
        }
    }
    if lo.iter().chain(&hi).all(|c| c.is_finite()) {
        for k in 0..3 {
            let (mut up, mut down) = ([0.0; 4], [0.0; 4]);
            (up[k], up[3]) = (1.0, hi[k] as f32);
            (down[k], down[3]) = (-1.0, -lo[k] as f32);
            planes.extend([up, down]);
        }
    }
    planes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_touches_with_its_sides() {
        // A thin trigger in front of a door at x = 0.27: a body stopped by the door has its middle 0.4 away from it.
        let slab = |lo: [f32; 3], hi: [f32; 3]| {
            boxed(vec![
                [1.0, 0.0, 0.0, hi[0]],
                [-1.0, 0.0, 0.0, -lo[0]],
                [0.0, 1.0, 0.0, hi[1]],
                [0.0, -1.0, 0.0, -lo[1]],
                [0.0, 0.0, 1.0, hi[2]],
                [0.0, 0.0, -1.0, -lo[2]],
            ])
        };
        let door = [slab([0.0, 0.0, -1.0], [0.27, 2.0, 1.0])];
        assert!(!touches_column(&door, [0.4, 0.0, 0.0], 1.8));
        assert!(touches_body(&door, [0.4, 0.0, 0.0], 1.8, 0.4));
        assert!(!touches_body(&door, [0.7, 0.0, 0.0], 1.8, 0.4));
        // Flush against a wall whose far side is where the trigger begins.
        assert!(!touches_body(&door, [0.67, 0.0, 0.0], 1.8, 0.4));
        assert!(!touches_body(&door, [0.0, 2.1, 0.0], 1.8, 0.4));
        // Turned a quarter: the sides turn with it.
        let sides = [[0.0, 0.0, 0.39], [-0.39, 0.0, 0.0]];
        let up = [0.0, 1.8, 0.0];
        assert!(touches_swept(&door, [0.4, 0.0, 0.0], up, &sides));
        assert!(!touches_swept(&door, [0.7, 0.0, 0.0], up, &sides));
    }

    #[test]
    fn a_sharp_edge_is_reached_from_no_further_than_its_box() {
        // A wedge whose tip is at x = 0, 0.2 high at x = -2.
        let n = (0.01f32 + 1.0).sqrt();
        let wedge = vec![
            [0.1 / n, 1.0 / n, 0.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 2.0],
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 0.0, -1.0, 1.0],
        ];
        assert_eq!(boxed(wedge.clone()).len(), 11);
        let brushes = [boxed(wedge)];
        assert!(touches_body(&brushes, [0.3, 0.0, 0.0], 1.8, 0.4));
        assert!(!touches_body(&brushes, [0.45, 0.0, 0.0], 1.8, 0.4));
        assert_eq!(boxed(vec![[1.0, 0.0, 0.0, 1.0]]).len(), 1);
    }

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
