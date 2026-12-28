//! A hitbox against a point or a sphere: `GSHitbox.closest_point` and `overlaps_sphere`, in its order and precision.

use crate::bullet::{Hitbox, Shape, V3, add, distance, length, normalized, scale, sub};

impl Hitbox {
    /// The point of a capsule's axis nearest to `p`, both in the box's own space.
    #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
    fn on_axis(&self, p: V3) -> V3 {
        let half = (self.height * 0.5 - self.radius).max(0.0);
        [0.0, f64::from(p[1]).clamp(-half, half) as f32, 0.0]
    }

    fn clamped(&self, p: V3) -> V3 {
        std::array::from_fn(|i| p[i].max(-self.half[i]).min(self.half[i]))
    }

    /// Whether a sphere touches the box; never for one that is off.
    #[must_use]
    pub fn overlaps_sphere(&self, centre: V3, r: f64) -> bool {
        if !self.enabled {
            return false;
        }
        let p = self.inverse.xform(centre);
        match self.shape {
            Shape::Sphere => f64::from(length(p)) <= self.radius + r,
            Shape::Box => f64::from(distance(p, self.clamped(p))) <= r,
            Shape::Capsule => f64::from(distance(p, self.on_axis(p))) <= self.radius + r,
        }
    }

    /// The point of the box nearest to `point`: `point` itself when inside.
    #[must_use]
    pub fn closest_point(&self, point: V3) -> V3 {
        let p = self.inverse.xform(point);
        let out = match self.shape {
            Shape::Sphere if f64::from(length(p)) > self.radius => {
                scale(normalized(p), self.radius)
            }
            Shape::Sphere => p,
            Shape::Box => self.clamped(p),
            Shape::Capsule => {
                let axis = self.on_axis(p);
                let off = sub(p, axis);
                if f64::from(length(off)) > self.radius {
                    add(axis, scale(normalized(off), self.radius))
                } else {
                    p
                }
            }
        };
        self.global.xform(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bullet::Xform;

    fn at(shape: Shape, radius: f64, height: f64, half: V3) -> Hitbox {
        let b = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        Hitbox::new(
            Xform {
                b,
                o: [10.0, 0.0, 0.0],
            },
            shape,
            radius,
            height,
            half,
        )
    }

    #[test]
    fn a_blast_beside_a_ball_meets_its_near_side() {
        let ball = at(Shape::Sphere, 0.5, 0.0, [0.0; 3]);
        assert_eq!(ball.closest_point([8.0, 0.0, 0.0]), [9.5, 0.0, 0.0]);
        assert!(ball.overlaps_sphere([8.0, 0.0, 0.0], 1.5));
        assert!(!ball.overlaps_sphere([8.0, 0.0, 0.0], 1.4));
    }

    #[test]
    fn a_point_inside_is_its_own_nearest() {
        let crate_ = at(Shape::Box, 0.0, 0.0, [1.0, 1.0, 1.0]);
        assert_eq!(crate_.closest_point([10.5, 0.25, 0.0]), [10.5, 0.25, 0.0]);
        assert_eq!(crate_.closest_point([13.0, 0.0, 0.0]), [11.0, 0.0, 0.0]);
    }

    #[test]
    fn a_box_that_is_off_is_never_touched() {
        let mut leg = at(Shape::Capsule, 0.25, 2.0, [0.0; 3]);
        assert!(leg.overlaps_sphere([10.0, 1.5, 0.0], 0.6));
        leg.enabled = false;
        assert!(!leg.overlaps_sphere([10.0, 0.0, 0.0], 1.0));
    }
}
