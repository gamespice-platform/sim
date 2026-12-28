//! What a stretch of road does to a truck on it: ice and gravel patches, the grip a sky leaves, the side wind.

use gs_sim_math::{Vec3, clampf};

use crate::{Road, forward_of, right_of};

/// A patch laid on the road: `length` metres centred on `d`, `width` across centred on `lateral`; no width is the
/// whole road.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub d: f64,
    pub length: f64,
    pub across: Option<(f64, f64)>,
}

impl Patch {
    pub fn covers(&self, d: f64, lateral: f64) -> bool {
        (d - self.d).abs() <= self.length * 0.5
            && self
                .across
                .is_none_or(|(at, width)| (lateral - at).abs() <= width * 0.5)
    }
}

impl Road {
    /// Metres along the road and right of its centreline at `position`, from the sample nearest it round `hint`.
    pub fn place(&self, position: Vec3, hint: i64) -> Option<(f64, f64)> {
        if !self.is_whole() {
            return None;
        }
        let i = self.nearest_index(position, hint) as usize;
        let yaw = f64::from(*self.yaws.get(i)?);
        let rel = position - self.points[i];
        let along = f64::from(self.distances[i]) + f64::from(forward_of(yaw).dot(rel));
        Some((
            clampf(along, 0.0, self.length()),
            f64::from(right_of(yaw).dot(rel)),
        ))
    }
}

/// Grip under each falling sky, 1 for dry; `storm` is on top of `rain`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grips {
    pub snow: f64,
    pub rain: f64,
    pub storm: f64,
}

impl Grips {
    pub fn under(&self, snowing: bool, raining: bool, storm: bool) -> f64 {
        match (snowing, raining, storm) {
            (true, _, _) => self.snow,
            (_, true, true) => self.rain * self.storm,
            (_, true, false) => self.rain,
            _ => 1.0,
        }
    }
}

/// How one zone's wind blows for a whole match, from two rolls in 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    side: f64,
    phase: f64,
}

impl Wind {
    pub fn new(side_roll: f64, phase_roll: f64) -> Self {
        Self {
            side: if side_roll < 0.5 { 1.0 } else { -1.0 },
            phase: phase_roll * std::f64::consts::TAU,
        }
    }

    /// The side force `seconds` into the match, -1 to 1: a slow swell with gusts on it.
    pub fn at(&self, seconds: f64) -> f64 {
        let swell = 0.55 + 0.45 * (seconds * 0.35 + self.phase).sin();
        let gusts = ((seconds * 1.7).sin() * (seconds * 0.61 + 1.3).sin()).max(0.0);
        self.side * clampf(swell * 0.6 + gusts * 0.8, 0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_covers_its_length_and_width() {
        let ice = Patch {
            d: 100.0,
            length: 10.0,
            across: Some((2.0, 3.0)),
        };
        assert!(ice.covers(105.0, 3.5) && ice.covers(95.0, 0.5));
        assert!(!ice.covers(105.1, 2.0) && !ice.covers(100.0, 3.6));
        let gravel = Patch {
            across: None,
            ..ice
        };
        assert!(gravel.covers(100.0, 40.0) && !gravel.covers(94.0, 0.0));
    }

    #[test]
    fn a_place_is_along_and_right_of_the_road() {
        let mut road = Road::default();
        for k in 0..10 {
            road.points.push(Vec3::new(0.0, 0.0, -2.0 * k as f32));
            road.distances.push(2.0 * k as f32);
            road.yaws.push(0.0);
        }
        assert_eq!(road.place(Vec3::new(1.5, 0.0, -8.5), 4), Some((8.5, 1.5)));
        assert_eq!(road.place(Vec3::new(0.0, 0.0, 5.0), -1), Some((0.0, 0.0)));
        assert_eq!(Road::default().place(Vec3::default(), 0), None);
    }

    #[test]
    fn a_storm_holds_less_than_rain() {
        let grips = Grips {
            snow: 0.4,
            rain: 0.7,
            storm: 0.8,
        };
        assert_eq!(grips.under(true, false, false), 0.4);
        assert_eq!(grips.under(false, true, false), 0.7);
        assert!((grips.under(false, true, true) - 0.56).abs() < 1e-12);
        assert_eq!(grips.under(false, false, true), 1.0);
    }

    #[test]
    fn wind_keeps_its_side_and_stays_within_one() {
        for (roll, side) in [(0.2, 1.0), (0.8, -1.0)] {
            let wind = Wind::new(roll, 0.3);
            let mut most = 0.0f64;
            for t in 0..6000 {
                let force = wind.at(f64::from(t) / 60.0) * side;
                assert!((0.0..=1.0).contains(&force));
                most = most.max(force);
            }
            assert!(most > 0.8);
        }
    }
}
