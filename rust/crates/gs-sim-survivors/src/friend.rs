//! A friend's hitboxes against a shot: whether one holds the muzzle, and whether one is on the line of fire.

use crate::Vec3;

/// Metres a box's radius is widened by on the line of fire.
const SLACK: f64 = 0.1;

/// `GSHitbox.Shape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Capsule,
    Box,
    Sphere,
}

/// A hitbox's size, in its own space.
#[derive(Clone, Copy, Debug)]
pub struct Hitbox {
    pub shape: Shape,
    pub radius: f64,
    pub height: f64,
    pub half_extents: Vec3,
}

impl Hitbox {
    /// Half the length of a capsule's axis; nothing for the other shapes.
    pub fn half_axis(&self) -> f64 {
        if self.shape == Shape::Capsule {
            (self.height * 0.5 - self.radius).max(0.0)
        } else {
            0.0
        }
    }

    /// `GSHitbox.overlaps_sphere` of a point, given in the box's own space.
    pub fn holds(&self, local: Vec3) -> bool {
        match self.shape {
            Shape::Sphere => f64::from(local.distance_to(Vec3::new(0.0, 0.0, 0.0))) <= self.radius,
            Shape::Box => {
                let half = self.half_extents;
                let inside = Vec3::new(
                    clamp(local.x, half.x),
                    clamp(local.y, half.y),
                    clamp(local.z, half.z),
                );
                local.distance_to(inside) <= 0.0
            }
            Shape::Capsule => {
                let half = self.half_axis();
                let y = f64::from(local.y).max(-half).min(half) as f32;
                f64::from(local.distance_to(Vec3::new(0.0, y, 0.0))) <= self.radius
            }
        }
    }

    /// Whether a shot passes the box: `apart` metres from its axis at the nearest, `along` metres down the line, with
    /// the line widening by `cone` a metre.
    pub fn met(&self, apart: f64, along: f64, cone: f64) -> bool {
        apart < self.radius + SLACK + along * cone
    }
}

fn clamp(value: f32, half: f32) -> f32 {
    value.max(-half).min(half)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hitbox(shape: Shape) -> Hitbox {
        Hitbox {
            shape,
            radius: 0.2,
            height: 1.0,
            half_extents: Vec3::new(0.5, 0.1, 0.5),
        }
    }

    #[test]
    fn a_capsule_holds_what_is_near_its_axis() {
        let capsule = hitbox(Shape::Capsule);
        assert!(capsule.holds(Vec3::new(0.1, 0.3, 0.0)));
        assert!(capsule.holds(Vec3::new(0.0, 0.49, 0.0)));
        assert!(!capsule.holds(Vec3::new(0.0, 0.51, 0.0)));
        assert!(!capsule.holds(Vec3::new(0.21, 0.0, 0.0)));
    }

    #[test]
    fn a_box_and_a_sphere_hold_their_inside() {
        assert!(hitbox(Shape::Box).holds(Vec3::new(0.4, 0.1, -0.4)));
        assert!(!hitbox(Shape::Box).holds(Vec3::new(0.0, 0.2, 0.0)));
        assert!(hitbox(Shape::Sphere).holds(Vec3::new(0.0, 0.19, 0.0)));
        assert!(!hitbox(Shape::Sphere).holds(Vec3::new(0.0, 0.3, 0.0)));
    }

    #[test]
    fn the_line_widens_with_the_way() {
        let sphere = hitbox(Shape::Sphere);
        assert!(!sphere.met(0.5, 1.0, 0.05));
        assert!(sphere.met(0.5, 10.0, 0.05));
        assert!(sphere.half_axis() == 0.0);
    }
}
