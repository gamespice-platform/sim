//! Where the first-person sleeve ends inside the glove: gs-player-char's
//! `GSPlayerViewArms._sleeve_plane`, in the script's order and precision.

use crate::{PoseXform, Vec3 as V3};

/// The plane across the glove's mouth (`mouth` its pose in the world, `low` its rest height), `lap`
/// inside it, in the space of `body`: the normal, and the distance along it.
pub fn plane(mouth: &PoseXform, low: f32, body: &PoseXform, lap: f64) -> (V3, f32) {
    let [a, b, c] = mouth.rows;
    let way = V3::new(a.y, b.y, c.y).normalized();
    let [a, b, c] = body.rows;
    let normal = V3::new(
        V3::new(a.x, b.x, c.x).dot(way),
        V3::new(a.y, b.y, c.y).dot(way),
        V3::new(a.z, b.z, c.z).dot(way),
    );
    let at = mouth.xform(V3::new(0.0, low, 0.0)) - body.origin;
    (normal, (way.dot(at) as f64 + lap) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_on_the_mouth_is_the_lap_short_of_the_plane() {
        // A mouth turned a quarter about z (its fingers along -x), in a body scaled by two.
        let mouth = PoseXform {
            rows: [
                V3::new(0.0, -1.0, 0.0),
                V3::new(1.0, 0.0, 0.0),
                V3::new(0.0, 0.0, 1.0),
            ],
            origin: V3::new(1.0, 2.0, 3.0),
        };
        let body = PoseXform {
            rows: [
                V3::new(2.0, 0.0, 0.0),
                V3::new(0.0, 2.0, 0.0),
                V3::new(0.0, 0.0, 2.0),
            ],
            origin: V3::new(0.5, 0.0, 0.0),
        };
        let (normal, w) = plane(&mouth, -0.25, &body, 0.125);
        for (x, z) in [(0.0, 0.0), (0.5, -0.5), (-1.0, 0.25)] {
            let world = mouth.xform(V3::new(x, -0.25, z));
            let local = (world - body.origin).times(0.5);
            assert!((normal.dot(local) - w + 0.125).abs() < 1e-6);
        }
        assert!(normal.x < 0.0);
    }
}
