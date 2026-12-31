//! The shape of a visible lightning bolt: a jagged ribbon from cloud to ground with two branches, turned to face a
//! viewer. The jags come from the strike's own random stream, so every client draws the same bolt; the facing and width
//! come from where the viewer stands. Script floats are `f64`, vector components `f32`.

use gs_sim_brain::num::Stream;

use crate::distance;

/// Straight pieces in the trunk.
pub const SEGMENTS: usize = 18;
/// Pieces in a branch.
const BRANCH: usize = 6;

type P = [f32; 3];

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn times(a: P, s: f64) -> P {
    let s = s as f32;
    [a[0] * s, a[1] * s, a[2] * s]
}

fn unit(a: P) -> P {
    let squared = a[0] * a[0] + a[1] * a[1] + a[2] * a[2];
    if squared == 0.0 {
        return [0.0; 3];
    }
    let length = squared.sqrt();
    [a[0] / length, a[1] / length, a[2] / length]
}

fn level(stream: &mut Stream, reach: f64) -> P {
    let x = stream.next_range_f(-reach, reach) as f32;
    [x, 0.0, stream.next_range_f(-reach, reach) as f32]
}

/// The trunk and its two branches, from `top` down to `bottom`. `key` is the strike's own stream.
pub fn points(key: i64, top: P, bottom: P) -> [Vec<P>; 3] {
    let mut stream = Stream::new(key, 0);
    let length = distance(top, bottom);
    let jag = length * 0.045;
    let mut trunk = Vec::with_capacity(SEGMENTS + 1);
    for i in 0..=SEGMENTS {
        let f = (i as f64 / SEGMENTS as f64) as f32;
        let mut p = [0, 1, 2].map(|a| top[a] + (bottom[a] - top[a]) * f);
        if i > 0 && i < SEGMENTS {
            p = add(p, level(&mut stream, jag));
        }
        trunk.push(p);
    }
    let mut branch = || {
        let from = stream.next_range_i(SEGMENTS as i64 / 3, SEGMENTS as i64 * 2 / 3);
        let mut p = trunk[from as usize];
        let drift = times(times(unit(level(&mut stream, 1.0)), length), 0.03);
        let fall = [0.0, (-length / SEGMENTS as f64 * 0.9) as f32, 0.0];
        let mut line = vec![p];
        for _ in 0..BRANCH {
            let step = add(add(fall, drift), times(level(&mut stream, jag), 0.5));
            p = add(p, step);
            line.push(p);
        }
        line
    };
    let (first, second) = (branch(), branch());
    [trunk, first, second]
}

/// The triangles of `lines`, `width` metres wide, facing `viewer`: vertices, and three indices a triangle.
pub fn ribbon(lines: &[Vec<P>], viewer: P, width: f64) -> (Vec<P>, Vec<i32>) {
    let mut vertices: Vec<P> = Vec::new();
    let mut indices = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        // Branches are thinner than the trunk.
        let w = width * if n == 0 { 1.0 } else { 0.45 };
        for (i, &p) in line.iter().enumerate() {
            let to = [viewer[0] - p[0], viewer[1] - p[1], viewer[2] - p[2]];
            let side = [to[2], 0.0, -to[0]];
            let side = if f64::from(side[0] * side[0] + side[2] * side[2]) > 1e-6 {
                unit(side)
            } else {
                [1.0, 0.0, 0.0]
            };
            // Taper towards the ground end.
            let taper = 1.0 - 0.6 * i as f64 / (line.len().max(2) - 1) as f64;
            let half = times(times(times(side, w), 0.5), taper);
            let base = vertices.len() as i32;
            vertices.push([p[0] - half[0], p[1] - half[1], p[2] - half[2]]);
            vertices.push(add(p, half));
            if i > 0 {
                indices.extend([base - 2, base - 1, base, base - 1, base + 1, base]);
            }
        }
    }
    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bolt_runs_from_the_cloud_to_the_ground_the_same_way_twice() {
        let (top, ground) = ([10.0, 220.0, -5.0], [10.0, 0.0, -5.0]);
        let bolt = points(77, top, ground);
        assert_eq!(bolt, points(77, top, ground));
        assert_ne!(bolt, points(78, top, ground));
        assert_eq!(bolt[0].len(), SEGMENTS + 1);
        assert_eq!((bolt[0][0], bolt[0][SEGMENTS]), (top, ground));
        assert!(bolt[1..].iter().all(|b| b.len() == BRANCH + 1));
    }

    #[test]
    fn the_ribbon_has_two_triangles_a_piece() {
        let bolt = points(77, [0.0, 100.0, 0.0], [0.0; 3]);
        let (vertices, indices) = ribbon(&bolt, [50.0, 2.0, 0.0], 1.0);
        assert_eq!(vertices.len(), 2 * (SEGMENTS + 1 + 2 * (BRANCH + 1)));
        assert_eq!(indices.len(), 6 * (SEGMENTS + 2 * BRANCH));
        assert!(indices.iter().all(|&i| (i as usize) < vertices.len()));
    }
}
