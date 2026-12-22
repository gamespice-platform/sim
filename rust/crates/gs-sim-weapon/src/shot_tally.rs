//! Shots fired against damage applied, per shooter, and why a shot that touched nobody missed: Fatal Contact's
//! `fc_shot_stats.gd`. Distances are the script's floats: `f32` measures widened to `f64`.

/// Metres from a player's body axis that still count as on line.
pub const BODY_RADIUS: f64 = 0.3;
/// On-line misses kept.
pub const KEEP: usize = 32;

/// What became of a shot that reached the trace or was refused before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Damaged = 0,
    Refused = 1,
    Prevented = 2,
    MissAim = 3,
    MissBlocked = 4,
    MissOnLine = 5,
}

impl Fate {
    pub fn of(what: i64) -> Option<Self> {
        [Self::Damaged, Self::Refused, Self::Prevented]
            .into_iter()
            .find(|f| *f as i64 == what)
    }
}

/// One shooter's counts; `by` is indexed by [`Fate`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub fired: i64,
    pub by: [i64; 6],
}

/// The living player nearest a shot's line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub id: i64,
    pub lateral: f64,
    pub along: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnLine {
    pub attacker: i64,
    pub tick: i64,
    pub victim: i64,
    pub lateral: f64,
    pub distance: f64,
    pub impact: f64,
}

#[derive(Debug, Default)]
pub struct Tally {
    /// In the order they first fired, as the script's dictionary.
    rows: Vec<(i64, Row)>,
    log: std::collections::VecDeque<OnLine>,
}

impl Tally {
    pub fn clear(&mut self) {
        self.rows.clear();
        self.log.clear();
    }

    pub fn rows(&self) -> &[(i64, Row)] {
        &self.rows
    }

    pub fn log(&self) -> impl Iterator<Item = &OnLine> {
        self.log.iter()
    }

    /// A shooter's counts, made at zero when new.
    pub fn row(&mut self, attacker: i64) -> &mut Row {
        let at = match self.rows.iter().position(|r| r.0 == attacker) {
            Some(at) => at,
            None => {
                self.rows.push((attacker, Row::default()));
                self.rows.len() - 1
            }
        };
        &mut self.rows[at].1
    }

    pub fn count(&mut self, attacker: i64, fate: Fate) {
        let row = self.row(attacker);
        row.fired += 1;
        row.by[fate as usize] += 1;
    }

    /// Files a shot that touched nobody: aimed off, stopped by the level at `impact`, or on line and yet a miss.
    pub fn missed(&mut self, attacker: i64, tick: i64, impact: f64, near: Option<Near>) -> Fate {
        let near = near.unwrap_or(Near {
            id: 0,
            lateral: f64::INFINITY,
            along: 0.0,
        });
        let fate = if near.lateral > BODY_RADIUS {
            Fate::MissAim
        } else if impact < near.along - BODY_RADIUS {
            Fate::MissBlocked
        } else {
            self.log.push_back(OnLine {
                attacker,
                tick,
                victim: near.id,
                lateral: near.lateral,
                distance: near.along,
                impact,
            });
            if self.log.len() > KEEP {
                self.log.pop_front();
            }
            Fate::MissOnLine
        };
        self.count(attacker, fate);
        fate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(lateral: f64, along: f64) -> Option<Near> {
        Some(Near {
            id: 9,
            lateral,
            along,
        })
    }

    #[test]
    fn a_miss_is_aimed_off_blocked_or_on_line() {
        let mut t = Tally::default();
        assert_eq!(t.missed(1, 5, f64::INFINITY, None), Fate::MissAim);
        assert_eq!(t.missed(1, 5, 1.0, near(0.31, 9.0)), Fate::MissAim);
        assert_eq!(t.missed(1, 5, 1.0, near(0.3, 9.0)), Fate::MissBlocked);
        assert_eq!(t.missed(1, 5, 8.8, near(0.1, 9.0)), Fate::MissOnLine);
        assert_eq!(
            t.missed(1, 5, f64::INFINITY, near(0.1, 9.0)),
            Fate::MissOnLine
        );
        let row = *t.row(1);
        assert_eq!((row.fired, row.by), (5, [0, 0, 0, 2, 1, 2]));
        let entry = t.log().next().unwrap();
        assert_eq!((entry.victim, entry.distance, entry.impact), (9, 9.0, 8.8));
    }

    #[test]
    fn the_log_keeps_the_last_and_rows_keep_their_order() {
        let mut t = Tally::default();
        for tick in 0..40 {
            t.missed(7 - tick % 2, tick, f64::INFINITY, near(0.0, 3.0));
        }
        assert_eq!(t.log().count(), KEEP);
        assert_eq!(t.log().next().unwrap().tick, 8);
        t.count(2, Fate::Refused);
        let order: Vec<i64> = t.rows().iter().map(|r| r.0).collect();
        assert_eq!(order, [7, 6, 2]);
        t.clear();
        assert!(t.rows().is_empty() && t.log().next().is_none());
    }
}
