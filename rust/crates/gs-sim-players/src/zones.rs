//! Which players' hulls lie in any of a map's boxes: the prefilter of a hurt volume, a resupply locker or a button.

/// Metres a box is grown by, so an f32 rounding of the script's own test never finds a player this one missed.
const MARGIN: f64 = 0.05;

/// The body every player shares, feet at its origin.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Body {
    pub radius: f64,
    /// Metres the hull reaches below the feet.
    pub below: f64,
    pub height: f64,
}

/// Boxes as corner pairs, and the bounds of all of them.
#[derive(Debug, Default)]
pub struct Zones {
    boxes: Vec<[[f64; 3]; 2]>,
    bounds: [[f64; 3]; 2],
}

impl Zones {
    /// Takes six floats a box, `[position xyz, size xyz]`; an unfinished last one is dropped.
    pub fn set(&mut self, rows: &[f32]) {
        self.boxes = rows
            .as_chunks::<6>()
            .0
            .iter()
            .map(|b| {
                let near = |i: usize| f64::from(b[i]) - MARGIN;
                let far = |i: usize| f64::from(b[i]) + f64::from(b[i + 3]) + MARGIN;
                [[near(0), near(1), near(2)], [far(0), far(1), far(2)]]
            })
            .collect();
        self.bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
        for [near, far] in &self.boxes {
            for i in 0..3 {
                self.bounds[0][i] = self.bounds[0][i].min(near[i]);
                self.bounds[1][i] = self.bounds[1][i].max(far[i]);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }

    /// Whether a `body` with its feet at `feet` touches any box.
    pub fn touched(&self, feet: [f64; 3], body: &Body) -> bool {
        let near = [
            feet[0] - body.radius,
            feet[1] - body.below,
            feet[2] - body.radius,
        ];
        let far = [
            feet[0] + body.radius,
            feet[1] + body.height,
            feet[2] + body.radius,
        ];
        let hit = |b: &[[f64; 3]; 2]| (0..3).all(|i| near[i] <= b[1][i] && far[i] >= b[0][i]);
        !self.is_empty() && hit(&self.bounds) && self.boxes.iter().any(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: Body = Body {
        radius: 0.4,
        below: 0.05,
        height: 1.8,
    };

    #[test]
    fn a_hull_touches_a_box_from_every_side() {
        let mut z = Zones::default();
        z.set(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 50.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        for feet in [
            [0.5, 0.0, 0.5],
            [-0.39, 0.0, 0.5],
            [1.39, 0.0, 0.5],
            [0.5, 1.04, 0.5],
            [0.5, -1.79, 0.5],
            [50.5, 0.0, 0.5],
        ] {
            assert!(z.touched(feet, &BODY), "{feet:?}");
        }
        for feet in [
            [-0.5, 0.0, 0.5],
            [0.5, 1.2, 0.5],
            [0.5, -1.9, 0.5],
            [25.0, 0.0, 0.5],
        ] {
            assert!(!z.touched(feet, &BODY), "{feet:?}");
        }
    }

    #[test]
    fn no_boxes_touch_nobody() {
        let mut z = Zones::default();
        assert!(z.is_empty() && !z.touched([0.0; 3], &BODY));
        z.set(&[0.0; 5]);
        assert!(z.is_empty());
    }
}
