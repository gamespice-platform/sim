//! A bot world's records gathered per player in one native call (FC's `bot_native_gather`), as
//! the script's contact build puts them together: [`Head`] is the head row it carries from player
//! to player and tick to tick, and [`ArmKeys`] picks the weapon rows whose contact, arsenal,
//! revision or slot in hand moved since the last call.

use crate::{ALIVE, CONTROLLER, FLAGS, HEAD, HEALTH, HEALTH_MAX, HEALTH_NOW, PITCH, TEAM};

/// The head row, kept between players and calls as the script keeps its `_head`: pitch is only
/// written for a player with a controller and health only for one with a health component, so a
/// player without one keeps the last player's values, to the bit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    row: [f64; HEAD],
}

impl Head {
    /// The head of one player: `alive` (`p.is_alive()`), `team` (0 outside team modes), its health
    /// and max health if it has a health component, its state's pitch if it has a controller.
    pub fn put(
        &mut self,
        alive: bool,
        team: f64,
        health: Option<(f64, f64)>,
        pitch: Option<f64>,
    ) -> &[f64; HEAD] {
        let flags = (if pitch.is_some() { CONTROLLER } else { 0 })
            | (if alive { ALIVE } else { 0 })
            | (if health.is_some() { HEALTH } else { 0 });
        self.row[FLAGS] = f64::from(flags);
        self.row[TEAM] = team;
        if let Some((now, max)) = health {
            self.row[HEALTH_NOW] = now;
            self.row[HEALTH_MAX] = max;
        }
        if let Some(p) = pitch {
            self.row[PITCH] = p;
        }
        &self.row
    }
}

/// What one weapon row was worked out from: the contact's, arsenal's and slot's instance ids (0:
/// none) and the arsenal's revision (-1: none, or an arsenal without `revision()`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArmKey {
    pub contact: i64,
    pub arsenal: i64,
    pub revision: i64,
    pub slot: i64,
}

/// Per weapon row, the [`ArmKey`] it was last worked out from, and the rows a call must work out
/// again.
#[derive(Clone, Debug, Default)]
pub struct ArmKeys {
    keys: Vec<ArmKey>,
    changed: Vec<i32>,
    keep: bool,
}

impl ArmKeys {
    /// Starts a call over `rows` weapon rows; without `keep` (or when the row count moved) every
    /// row is worked out again.
    pub fn begin(&mut self, rows: usize, keep: bool) {
        self.keep = keep && self.keys.len() == rows;
        self.keys.resize(rows, ArmKey::default());
        self.changed.clear();
    }

    /// Row `i` now has `key`: kept when [`Self::begin`] kept the rows, the key has a revision and
    /// it is the row's last key, else noted as changed. Whether it was kept.
    pub fn row(&mut self, i: usize, key: ArmKey) -> bool {
        if self.keep && key.revision >= 0 && self.keys[i] == key {
            return true;
        }
        self.keys[i] = key;
        self.changed.push(i as i32);
        false
    }

    /// The rows the last call worked out again, in order.
    pub fn changed(&self) -> &[i32] {
        &self.changed
    }

    /// Row `i`'s last key; `None` when the last call had no such row.
    pub fn key(&self, i: usize) -> Option<&ArmKey> {
        self.keys.get(i)
    }

    /// Drops every key, so the next call works out every row.
    pub fn forget(&mut self) {
        self.keys.clear();
        self.changed.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_carries_pitch_and_health_like_the_script() {
        let mut h = Head::default();
        assert_eq!(
            *h.put(true, 2.0, Some((80.0, 100.0)), Some(0.25)),
            [7.0, 2.0, 0.25, 80.0, 100.0, 0.0]
        );
        // No controller, no health: flags and team move, pitch and health stay.
        assert_eq!(
            *h.put(false, 1.0, None, None),
            [0.0, 1.0, 0.25, 80.0, 100.0, 0.0]
        );
        assert_eq!(
            *h.put(true, 0.0, Some((5.0, 50.0)), None),
            [6.0, 0.0, 0.25, 5.0, 50.0, 0.0]
        );
    }

    fn key(contact: i64, revision: i64) -> ArmKey {
        ArmKey {
            contact,
            arsenal: contact + 100,
            revision,
            slot: contact + 200,
        }
    }

    #[test]
    fn arm_keys_keep_only_rows_whose_key_held() {
        let mut k = ArmKeys::default();
        k.begin(3, true);
        for i in 0..3 {
            assert!(!k.row(i, key(i as i64 + 1, 4)));
        }
        assert_eq!(k.changed(), &[0, 1, 2]);
        k.begin(3, true);
        assert!(k.row(0, key(1, 4)));
        assert!(!k.row(1, key(2, 5)));
        assert!(k.row(2, key(3, 4)));
        assert_eq!(k.changed(), &[1]);
        // No revision: always worked out again.
        k.begin(3, true);
        assert!(!k.row(0, key(1, -1)));
        // Not kept, or a new row count: every row.
        k.begin(3, false);
        assert!(!k.row(1, key(2, 5)));
        k.begin(2, true);
        assert!(!k.row(0, key(1, 4)));
        k.forget();
        k.begin(2, true);
        assert!(!k.row(0, key(1, 4)));
    }
}
