//! For each point, the nearest spot whose own reach covers it, as gs-map's `GSMapVolumes` picks the
//! soundscape a body hears: an f32 distance held against an f64 reach, the first of equals winning.

use gs_sim_math::Vec3;

/// Per point of `points`, the index of the nearest spot of `at` no farther than its `reach` (infinite
/// covers everywhere), or -1. Spots beyond the shorter of `at` and `reach` are not read.
pub fn nearest_covering(points: &[Vec3], at: &[Vec3], reach: &[f64]) -> Vec<i32> {
    points
        .iter()
        .map(|p| {
            let mut best = -1;
            let mut best_d = f64::INFINITY;
            for (i, (spot, r)) in at.iter().zip(reach).enumerate() {
                let d = f64::from(p.distance_to(*spot));
                if d <= *r && d < best_d {
                    best = i as i32;
                    best_d = d;
                }
            }
            best
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32) -> Vec3 {
        Vec3::new(x, 0.0, 0.0)
    }

    #[test]
    fn the_nearest_covering_spot_wins() {
        let at = [v(0.0), v(10.0), v(12.0)];
        let got = nearest_covering(&[v(1.0), v(9.0), v(5.0), v(40.0)], &at, &[2.0, 3.0, 9.0]);
        assert_eq!(got, [0, 1, 2, -1]);
    }

    #[test]
    fn the_edge_counts_and_the_first_of_equals_wins() {
        assert_eq!(nearest_covering(&[v(2.0)], &[v(0.0)], &[2.0]), [0]);
        assert_eq!(
            nearest_covering(&[v(1.0)], &[v(0.0), v(2.0)], &[5.0, 5.0]),
            [0]
        );
    }

    #[test]
    fn an_infinite_reach_covers_everywhere_and_no_number_covers_nothing() {
        assert_eq!(
            nearest_covering(&[v(9e9)], &[v(0.0)], &[f64::INFINITY]),
            [0]
        );
        assert_eq!(
            nearest_covering(&[v(f32::NAN)], &[v(0.0)], &[f64::INFINITY]),
            [-1]
        );
    }
}
