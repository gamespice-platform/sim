//! Where a query starts and ends: the engine looks at every triangle and takes the first of the nearest. Boxes and the
//! grid leave out only polygons that cannot be it.

use crate::geometry::face_closest;
use crate::mesh::{PAD, RouteMesh, fans};
use gs_sim_math::Vec3;

/// A point on a polygon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct On {
    pub polygon: u32,
    pub at: Vec3,
}

/// The nearest point so far.
struct Nearest {
    distance: f32,
    on: Option<On>,
}

/// How far a box is from `at`, at most: a little under, for the rounding of the true distance.
fn under(bounds: (Vec3, Vec3), at: Vec3) -> f32 {
    let (lo, hi) = bounds;
    let off = Vec3::new(
        (lo.x - at.x).max(at.x - hi.x).max(0.0),
        (lo.y - at.y).max(at.y - hi.y).max(0.0),
        (lo.z - at.z).max(at.z - hi.z).max(0.0),
    );
    off.length() * 0.999 - 0.05
}

impl RouteMesh {
    /// The point of the mesh nearest to `at`, the first of equals; `None` without a triangle (or for a point that is
    /// no number).
    pub(crate) fn nearest(&self, at: Vec3) -> Option<On> {
        let mut best = Nearest {
            distance: f32::MAX,
            on: None,
        };
        for &id in self.around(at) {
            self.look(id, at, &mut best);
        }
        if best.distance < PAD - 0.1 {
            return best.on;
        }
        self.nearest_of_all(at)
    }

    fn nearest_of_all(&self, at: Vec3) -> Option<On> {
        let mut best = Nearest {
            distance: f32::MAX,
            on: None,
        };
        // a first guess, so few polygons are looked at in the pass that keeps the engine's order
        let mut guess = (f32::MAX, None);
        for (id, &bounds) in self.boxes.iter().enumerate() {
            let d = under(bounds, at);
            if d < guess.0 {
                guess = (d, Some(id as u32));
            }
        }
        self.look(guess.1?, at, &mut best);
        let bound = best.distance;
        best = Nearest {
            distance: f32::MAX,
            on: None,
        };
        for (id, &bounds) in self.boxes.iter().enumerate() {
            if under(bounds, at) <= bound.min(best.distance) {
                self.look(id as u32, at, &mut best);
            }
        }
        best.on
    }

    fn look(&self, polygon: u32, at: Vec3, best: &mut Nearest) {
        for [a, b, c] in fans(self.corners(polygon)) {
            let on = face_closest(a, b, c, at);
            let d = on.distance_to(at);
            if d < best.distance {
                best.distance = d;
                best.on = Some(On { polygon, at: on });
            }
        }
    }
}
