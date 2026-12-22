//! The goal each player is nearest to (Fatal Contact's challenge bar) and the seconds each has played. Values and unlocks
//! are written when they change; the script's walk over the catalogue is the specification.

/// One countable goal: reach `target` of `stat`.
#[derive(Clone, Copy, Debug)]
struct Goal {
    /// The caller's name for it.
    index: i64,
    stat: usize,
    target: f64,
}

#[derive(Clone, Debug, Default)]
struct Seat {
    id: i64,
    /// By stat.
    held: Vec<f64>,
    /// By goal, in the order added.
    earned: Vec<bool>,
}

/// The goals and every seated player's standing.
#[derive(Clone, Debug, Default)]
pub struct Goals {
    goals: Vec<Goal>,
    seats: Vec<Seat>,
}

impl Goals {
    /// Adds a goal; goals are compared in the order added.
    pub fn add_goal(&mut self, index: i64, stat: usize, target: f64) {
        self.goals.push(Goal {
            index,
            stat,
            target,
        });
    }

    /// Seats a player with nothing held or earned, or empties their seat.
    pub fn seat(&mut self, id: i64) {
        self.unseat(id);
        let stats = self.goals.iter().map(|g| g.stat + 1).max().unwrap_or(0);
        self.seats.push(Seat {
            id,
            held: vec![0.0; stats],
            earned: vec![false; self.goals.len()],
        });
    }

    pub fn unseat(&mut self, id: i64) {
        self.seats.retain(|s| s.id != id);
    }

    fn of(&mut self, id: i64) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|s| s.id == id)
    }

    /// Writes what a player holds of a stat.
    pub fn hold(&mut self, id: i64, stat: usize, value: f64) {
        if let Some(held) = self.of(id).and_then(|s| s.held.get_mut(stat)) {
            *held = value;
        }
    }

    /// Takes a goal out of a player's running.
    pub fn earn(&mut self, id: i64, index: i64) {
        let at = self.goals.iter().position(|g| g.index == index);
        if let (Some(at), Some(seat)) = (at, self.of(id)) {
            seat.earned[at] = true;
        }
    }

    /// The unearned goal with the greatest fraction below 1, the first of equals, and the whole part of what is held.
    /// `(-1, 0)` when there is none.
    pub fn nearest(&self, id: i64) -> (i64, i64) {
        let mut best = (-1, 0);
        let Some(seat) = self.seats.iter().find(|s| s.id == id) else {
            return best;
        };
        let mut most = -1.0;
        for (goal, _) in self.goals.iter().zip(&seat.earned).filter(|(_, e)| !**e) {
            let held = seat.held[goal.stat];
            let fraction = held / goal.target;
            if fraction < 1.0 && fraction > most {
                most = fraction;
                best = (goal.index, held as i64);
            }
        }
        best
    }
}

/// Seconds played and not yet filed, in the order the players came.
#[derive(Clone, Debug, Default)]
pub struct PlayClock {
    rows: Vec<(i64, f64)>,
}

impl PlayClock {
    pub fn set(&mut self, id: i64, seconds: f64) {
        match self.rows.iter_mut().find(|r| r.0 == id) {
            Some(row) => row.1 = seconds,
            None => self.rows.push((id, seconds)),
        }
    }

    pub fn remove(&mut self, id: i64) {
        self.rows.retain(|r| r.0 != id);
    }

    pub fn seconds(&self, id: i64) -> f64 {
        self.rows.iter().find(|r| r.0 == id).map_or(0.0, |r| r.1)
    }

    /// Adds `delta` to everybody; the ids that now hold a whole second.
    pub fn tick(&mut self, delta: f64) -> Vec<i64> {
        let mut due = Vec::new();
        for row in &mut self.rows {
            row.1 += delta;
            if row.1 >= 1.0 {
                due.push(row.0);
            }
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_of_the_closest_unearned_goals_is_named() {
        let mut g = Goals::default();
        g.add_goal(3, 0, 10.0);
        g.add_goal(5, 1, 4.0);
        g.add_goal(8, 0, 20.0);
        assert_eq!(g.nearest(1), (-1, 0));
        g.seat(1);
        // Nothing held: all at 0, the first wins.
        assert_eq!(g.nearest(1), (3, 0));
        g.hold(1, 1, 2.9);
        assert_eq!(g.nearest(1), (5, 2));
        g.earn(1, 5);
        assert_eq!(g.nearest(1), (3, 0));
        // Reached but not earned: no longer a goal to be close to.
        g.hold(1, 0, 10.0);
        assert_eq!(g.nearest(1), (8, 10));
        g.seat(1);
        assert_eq!(g.nearest(1), (3, 0));
        g.unseat(1);
        assert_eq!(g.nearest(1), (-1, 0));
    }

    #[test]
    fn a_whole_second_is_due_until_taken() {
        let mut c = PlayClock::default();
        c.set(7, 0.75);
        c.set(4, 0.0);
        assert_eq!(c.tick(0.25), vec![7]);
        c.set(7, c.seconds(7) - 1.0);
        assert!(c.tick(0.25).is_empty());
        assert_eq!(c.seconds(4), 0.5);
        c.remove(4);
        assert_eq!(c.seconds(4), 0.0);
    }
}
