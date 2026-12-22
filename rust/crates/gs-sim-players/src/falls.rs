//! How fast each living player fell as the tick began: what a landing on somebody's head is judged by.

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
