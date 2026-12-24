//! How fast each living player fell as the tick began: what a landing on somebody's head is judged by.

/// Metres a landing's tests are loosened by, so an f32 rounding of the script's own never finds a head this one missed.
const MARGIN: f64 = 0.05;

/// The feet of somebody falling, and the hull and head gap every head is tested with.
#[derive(Debug, Clone, Copy)]
pub struct Landing {
    pub feet: [f64; 3],
    pub radius: f64,
    pub height: f64,
    /// Metres between the feet and a head, up or down, that still land on it.
    pub tolerance: f64,
}

impl Landing {
    /// Whether a head of a player whose feet are at `other` may be under these feet.
    pub fn over(&self, other: [f64; 3]) -> bool {
        let gap = self.feet[1] - (other[1] + self.height);
        let reach = self.radius * 2.0 + MARGIN;
        let (dx, dz) = (self.feet[0] - other[0], self.feet[2] - other[2]);
        gap.abs() <= self.tolerance + MARGIN && dx * dx + dz * dz <= reach * reach
    }
}

/// One tick's players in the order they were noted; a speed still owed by the caller is None.
#[derive(Debug, Default)]
pub struct Falls {
    rows: Vec<(i64, Option<f64>)>,
}

impl Falls {
    pub fn clear(&mut self) {
        self.rows.clear();
    }

    /// Adds a player with their vertical speed, or None when only the caller knows it ([`Self::tell`]).
    pub fn note(&mut self, id: i64, up: Option<f64>) {
        self.rows.push((id, up));
    }

    /// Fills in a noted player's vertical speed, keeping their place; false for somebody never noted.
    pub fn tell(&mut self, id: i64, up: f64) -> bool {
        let row = self.rows.iter_mut().find(|r| r.0 == id);
        row.map(|r| r.1 = Some(up)).is_some()
    }

    /// Everybody who fell at `least` metres a second or faster, with that speed, in the order noted.
    pub fn at_least(&self, least: f64) -> impl Iterator<Item = (i64, f64)> + '_ {
        self.rows
            .iter()
            .filter_map(|&(id, up)| Some((id, -up?)))
            .filter(move |&(_, fall)| fall >= least)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_landing_is_over_the_head_beneath_it_alone() {
        let on = Landing {
            feet: [1.0, 1.8, 2.0],
            radius: 0.4,
            height: 1.8,
            tolerance: 0.3,
        };
        for other in [[1.0, 0.0, 2.0], [1.8, 0.3, 2.0], [1.0, -0.3, 1.2]] {
            assert!(on.over(other), "{other:?}");
        }
        for other in [[1.0, 1.8, 2.0], [1.9, 0.0, 2.0], [1.0, -0.4, 2.0]] {
            assert!(!on.over(other), "{other:?}");
        }
    }

    #[test]
    fn the_fast_fallers_come_in_the_order_noted() {
        let mut f = Falls::default();
        f.note(7, Some(-9.0));
        f.note(3, None);
        f.note(5, Some(2.0));
        f.note(1, Some(-4.0));
        assert_eq!(f.at_least(4.0).collect::<Vec<_>>(), [(7, 9.0), (1, 4.0)]);
        assert!(f.tell(3, -6.0));
        assert!(!f.tell(99, -6.0));
        assert_eq!(f.at_least(4.5).collect::<Vec<_>>(), [(7, 9.0), (3, 6.0)]);
        f.clear();
        assert_eq!(f.at_least(0.0).count(), 0);
    }
}
