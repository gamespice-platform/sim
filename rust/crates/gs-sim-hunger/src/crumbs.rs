//! The crumbs on screen as one triangle list: a disc each, the bigger tiers over a faint halo.

use crate::V2;
use crate::scatter::{Scatter, tier};

/// Rim points of a disc. The biggest crumb is 17 units across the radius, so 24 is off a circle by 0.15.
pub const RIM: usize = 24;
/// The first tier that glows. A glow on every crumb would double the triangles.
const GLOWS_FROM: usize = 2;
const HALO_SCALE: f64 = 2.1;
const HALO_ALPHA: f32 = 0.13;

/// Triangles ready to hand over: one colour a point, three indexes a triangle.
#[derive(Debug, Default)]
pub struct Discs {
    pub points: Vec<V2>,
    pub colours: Vec<[f32; 4]>,
    pub indexes: Vec<i32>,
}

impl Discs {
    fn disc(&mut self, rim: &[V2; RIM], at: V2, radius: f64, colour: [f32; 4]) {
        let centre = self.points.len() as i32;
        self.points.push(at);
        self.points
            .extend(rim.iter().map(|&out| at.plus(out.times(radius))));
        self.colours.extend([colour; RIM + 1]);
        for step in 0..RIM as i32 {
            let next = (step + 1) % RIM as i32;
            self.indexes
                .extend([centre, centre + 1 + step, centre + 1 + next]);
        }
    }
}

/// The discs of `slots`, in order. `radii` and `colours` are by tier; a tier with neither is left out.
pub fn discs(
    field: &Scatter,
    slots: &[i64],
    cutoffs: &[f64],
    radii: &[f64],
    colours: &[[f32; 4]],
) -> Discs {
    let rim: [V2; RIM] = std::array::from_fn(|step| {
        V2::from_angle(std::f64::consts::TAU * step as f64 / RIM as f64)
    });
    let mut out = Discs::default();
    out.points.reserve(slots.len() * (RIM + 1));
    out.colours.reserve(slots.len() * (RIM + 1));
    out.indexes.reserve(slots.len() * RIM * 3);
    for &slot in slots {
        let step = tier(field.variant(slot), cutoffs);
        let (Some(&radius), Some(&colour)) = (radii.get(step), colours.get(step)) else {
            continue;
        };
        let at = field.position(slot);
        if step >= GLOWS_FROM {
            let halo = [colour[0], colour[1], colour[2], HALO_ALPHA];
            out.disc(&rim, at, radius * HALO_SCALE, halo);
        }
        out.disc(&rim, at, radius, colour);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUTOFFS: [f64; 4] = [0.58, 0.84, 0.96, 1.0];
    const RADII: [f64; 4] = [5.0, 8.0, 12.0, 17.0];

    #[test]
    fn every_crumb_is_a_disc_and_the_big_ones_glow() {
        let field = Scatter::new(77, V2::new(-500.0, -500.0), V2::new(1000.0, 1000.0), 30.0);
        let slots: Vec<i64> = (0..400).collect();
        let colours = [[1.0, 0.5, 0.25, 1.0]; 4];
        let drawn = discs(&field, &slots, &CUTOFFS, &RADII, &colours);
        let big = slots
            .iter()
            .filter(|&&slot| tier(field.variant(slot), &CUTOFFS) >= GLOWS_FROM)
            .count();
        assert!(big > 0);
        let count = slots.len() + big;
        assert_eq!(drawn.points.len(), count * (RIM + 1));
        assert_eq!(drawn.colours.len(), drawn.points.len());
        assert_eq!(drawn.indexes.len(), count * RIM * 3);
        assert!(
            drawn
                .indexes
                .iter()
                .all(|&index| (index as usize) < drawn.points.len())
        );
        let halos = drawn
            .colours
            .iter()
            .filter(|colour| colour[3] == HALO_ALPHA)
            .count();
        assert_eq!(halos, big * (RIM + 1));
    }

    #[test]
    fn a_disc_is_as_wide_as_its_tier() {
        let field = Scatter::new(5, V2::ZERO, V2::new(900.0, 900.0), 10.0);
        let drawn = discs(&field, &[3], &CUTOFFS, &RADII, &[[1.0; 4]; 4]);
        let at = field.position(3);
        let radius = RADII[tier(field.variant(3), &CUTOFFS)] as f32;
        let last = &drawn.points[drawn.points.len() - RIM..];
        assert!(
            last.iter()
                .all(|point| (point.minus(at).length() - radius).abs() < 0.01)
        );
    }

    #[test]
    fn a_tier_with_no_look_is_left_out() {
        let field = Scatter::new(5, V2::ZERO, V2::new(900.0, 900.0), 10.0);
        assert!(
            discs(&field, &[1, 2, 3], &CUTOFFS, &[], &[])
                .points
                .is_empty()
        );
    }
}
