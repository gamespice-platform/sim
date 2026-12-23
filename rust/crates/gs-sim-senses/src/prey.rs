//! gs-npc's loops over the candidate list outside the senses: which of them a brain's attack reaches,
//! and how near the nearest is to each NPC, for the reclaim check.

use gs_sim_math::{Vec3, minf};

/// Whom an attack from `from` reaches.
#[derive(Clone, Copy, Debug)]
pub struct Reach {
    pub from: Vec3,
    /// The way the attacker faces; only its horizontal part counts.
    pub forward: Vec3,
    /// Furthest horizontal distance, in metres.
    pub radius: f64,
    /// Furthest difference in height, in metres.
    pub height: f64,
    /// Least cosine between the facing and the way to a candidate; -1.5 or less asks for no facing.
    pub cone: f64,
}

/// A candidate reached: its index in the list and its horizontal distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub index: i32,
    pub distance: f32,
}

/// Fills `out` with the candidates within `reach`, nearest first and equal ones in list order.
pub fn within(positions: impl Iterator<Item = Vec3>, reach: &Reach, out: &mut Vec<Hit>) {
    out.clear();
    let ahead = Vec3::new(reach.forward.x, 0.0, reach.forward.z).normalized();
    for (index, at) in positions.enumerate() {
        let (dx, dz) = (reach.from.x - at.x, reach.from.z - at.z);
        let distance = (dx * dx + dz * dz).sqrt();
        let rise = (f64::from(at.y) - f64::from(reach.from.y)).abs();
        if f64::from(distance) > reach.radius || rise > reach.height {
            continue;
        }
        if reach.cone > -1.5 && f64::from(distance) > 0.5 {
            let way = Vec3::new(at.x - reach.from.x, 0.0, at.z - reach.from.z).normalized();
            if f64::from(ahead.dot(way)) < reach.cone {
                continue;
            }
        }
        out.push(Hit {
            index: index as i32,
            distance,
        });
    }
    out.sort_by(|a, b| a.distance.total_cmp(&b.distance));
}

/// The squared distance from `at` to the nearest of `positions`; infinite when there is none.
pub fn nearest_sq(positions: impl Iterator<Item = Vec3>, at: Vec3) -> f64 {
    positions.fold(f64::INFINITY, |nearest, p| {
        minf(nearest, f64::from((p - at).length_squared()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AHEAD: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: -1.0,
    };

    fn reached(positions: &[Vec3], radius: f64, cone: f64) -> Vec<i32> {
        let reach = Reach {
            from: Vec3::new(0.0, 0.0, 0.0),
            forward: AHEAD,
            radius,
            height: 3.5,
            cone,
        };
        let mut out = Vec::new();
        within(positions.iter().copied(), &reach, &mut out);
        out.iter().map(|h| h.index).collect()
    }

    #[test]
    fn nearest_first_within_radius_and_height() {
        let list = [
            Vec3::new(0.0, 0.0, -4.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 4.0, -1.0),
            Vec3::new(9.0, 0.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
        ];
        assert_eq!(reached(&list, 5.0, -2.0), [1, 4, 0]);
    }

    #[test]
    fn a_cone_passes_only_what_is_ahead_or_underfoot() {
        let list = [
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(0.0, 0.0, 0.4),
        ];
        assert_eq!(reached(&list, 5.0, 0.5), [2, 0]);
    }

    #[test]
    fn nearest_of_none_is_infinite() {
        let at = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(nearest_sq([].into_iter(), at), f64::INFINITY);
        let two = [Vec3::new(4.0, 0.0, 0.0), Vec3::new(1.0, 2.0, 0.0)];
        assert_eq!(nearest_sq(two.into_iter(), at), 4.0);
    }
}
