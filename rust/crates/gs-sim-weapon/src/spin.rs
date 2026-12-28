//! The minigun's barrel spin as sound: a start while the trigger is held, a loop once it is up to speed, a wind-down when
//! it lets go. The simulation has no spin, so this follows what the player holds.

/// Seconds of the start and wind-down recordings (fc-weapons `tools/make_fire_sounds.py`).
pub const UP_SEC: f64 = 0.61;
pub const DOWN_SEC: f64 = 1.0;

/// What the barrels are doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Up,
    Loop,
    Down,
}

/// One gun's barrels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spin {
    state: State,
    t: f64,
}

impl Spin {
    #[must_use]
    pub fn active(&self) -> bool {
        self.state != State::Idle
    }

    /// One tick of `dt` seconds with the barrels wanted spinning or not: the state whose sound starts now, if any.
    pub fn step(&mut self, want: bool, dt: f64) -> Option<State> {
        if matches!(self.state, State::Up | State::Down) {
            self.t += dt;
        }
        let next = match (self.state, want) {
            (State::Idle | State::Down, true) => State::Up,
            (State::Up | State::Loop, false) => State::Down,
            (State::Up, true) if self.t >= UP_SEC => State::Loop,
            (State::Down, false) if self.t >= DOWN_SEC => {
                self.stop();
                return None;
            }
            _ => return None,
        };
        *self = Self {
            state: next,
            t: 0.0,
        };
        Some(next)
    }

    /// Silence now, no wind-down. True when something was playing.
    pub fn stop(&mut self) -> bool {
        let was = self.active();
        *self = Self::default();
        was
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_loops_and_winds_down() {
        let dt = 1.0 / 64.0;
        let mut s = Spin::default();
        assert_eq!(s.step(false, dt), None);
        assert_eq!(s.step(true, dt), Some(State::Up));
        let ticks = (1..200)
            .find(|_| s.step(true, dt) == Some(State::Loop))
            .unwrap();
        assert!((f64::from(ticks) * dt - UP_SEC).abs() < 0.05);
        assert_eq!(s.step(true, dt), None);
        assert_eq!(s.step(false, dt), Some(State::Down));
        assert_eq!(s.step(true, dt), Some(State::Up));
        assert_eq!(s.step(false, dt), Some(State::Down));
        while s.active() {
            assert_eq!(s.step(false, dt), None);
        }
        assert!(!s.stop());
    }
}
