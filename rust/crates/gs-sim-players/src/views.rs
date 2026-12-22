//! Where each player looks, by player slot: the pitch the script told for a tick (the motor's row holds the yaw alone), and
//! the aim a settled turn left, which stands until the player's next turn (`GSSimPlayerState.leave_turns`).

#[derive(Clone, Copy, Debug, Default)]
struct View {
    /// The tick a pitch was told for, and the pitch in degrees.
    told: Option<(i64, f64)>,
    /// Yaw and pitch in degrees.
    aim: Option<[f64; 2]>,
}

/// Every player's view.
#[derive(Debug, Default)]
pub struct Views {
    rows: Vec<View>,
}

impl Views {
    /// Player `slot`'s view pitch on `tick`; NaN tells nothing.
    pub fn tell(&mut self, slot: usize, tick: i64, pitch: f64) {
        if self.rows.len() <= slot {
            self.rows.resize(slot + 1, View::default());
        }
        self.rows[slot].told = (!pitch.is_nan()).then_some((tick, pitch));
    }

    /// The pitch told for `tick`.
    pub fn pitch(&self, slot: usize, tick: i64) -> Option<f64> {
        let (at, pitch) = self.rows.get(slot)?.told?;
        (at == tick).then_some(pitch)
    }

    /// Player `slot`'s turn of `tick` left him looking along `yaw` and the pitch told for it. False, with the aim forgotten,
    /// when none was told.
    pub fn leave(&mut self, slot: usize, tick: i64, yaw: f64) -> bool {
        let pitch = self.pitch(slot, tick);
        let Some(row) = self.rows.get_mut(slot) else {
            return false;
        };
        row.aim = pitch.map(|p| [yaw, p]);
        row.aim.is_some()
    }

    /// The yaw and pitch the player's last turn left here.
    pub fn aim(&self, slot: usize) -> Option<[f64; 2]> {
        self.rows.get(slot)?.aim
    }

    /// The caller walked the turn whole after all: its aim is his own.
    pub fn forget(&mut self, slot: usize) {
        if let Some(row) = self.rows.get_mut(slot) {
            row.aim = None;
        }
    }

    /// Player `slot` is gone.
    pub fn clear(&mut self, slot: usize) {
        if let Some(row) = self.rows.get_mut(slot) {
            *row = View::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pitch_is_told_for_one_tick() {
        let mut v = Views::default();
        assert_eq!(v.pitch(2, 7), None);
        v.tell(2, 7, -12.5);
        assert_eq!((v.pitch(2, 7), v.pitch(0, 7)), (Some(-12.5), None));
        assert_eq!(v.pitch(2, 8), None);
        v.tell(2, 8, f64::NAN);
        assert_eq!(v.pitch(2, 8), None);
    }

    #[test]
    fn a_left_aim_stands_until_the_next_turn() {
        let mut v = Views::default();
        assert!(!v.leave(1, 7, 90.0));
        v.tell(1, 7, 5.0);
        assert!(v.leave(1, 7, 90.0));
        v.tell(1, 8, 6.0);
        assert_eq!(v.aim(1), Some([90.0, 5.0]));
        assert!(!v.leave(1, 9, 91.0));
        assert_eq!(v.aim(1), None);
    }

    #[test]
    fn a_player_walked_whole_or_gone_has_no_aim() {
        let mut v = Views::default();
        for slot in [0, 3] {
            v.tell(slot, 7, 5.0);
            assert!(v.leave(slot, 7, 1.0));
        }
        v.forget(0);
        v.clear(3);
        v.forget(40);
        v.clear(40);
        assert_eq!((v.aim(0), v.pitch(0, 7)), (None, Some(5.0)));
        assert_eq!((v.aim(3), v.pitch(3, 7)), (None, None));
    }
}
