//! The commands this tick's bot minds and net input told the player table (`GSSimPlayerState.begin_told`), by player slot,
//! so that asking whose command moved reads no script object.

/// What the walk asks of a command: its buttons and the weapon slot wanted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Told {
    pub buttons: i64,
    pub wanted: i64,
}

/// The commands told since the last [`Commands::begin`].
#[derive(Debug, Default)]
pub struct Commands {
    rows: Vec<Option<Told>>,
}

impl Commands {
    /// A new tick: nobody has told a command.
    pub fn begin(&mut self) {
        self.rows.fill(None);
    }

    /// Player `slot`'s command, in place of one told before.
    pub fn tell(&mut self, slot: usize, told: Told) {
        if self.rows.len() <= slot {
            self.rows.resize(slot + 1, None);
        }
        self.rows[slot] = Some(told);
    }

    pub fn get(&self, slot: usize) -> Option<Told> {
        self.rows.get(slot).copied().flatten()
    }

    /// Player `slot` is gone.
    pub fn clear(&mut self, slot: usize) {
        if let Some(row) = self.rows.get_mut(slot) {
            *row = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELD: Told = Told {
        buttons: 5,
        wanted: 2,
    };

    #[test]
    fn a_command_lasts_its_tick() {
        let mut c = Commands::default();
        assert_eq!(c.get(3), None);
        c.tell(3, HELD);
        assert_eq!((c.get(3), c.get(0), c.get(9)), (Some(HELD), None, None));
        c.begin();
        assert_eq!(c.get(3), None);
    }

    #[test]
    fn the_last_word_stands_until_the_player_leaves() {
        let mut c = Commands::default();
        c.tell(1, HELD);
        let last = Told { buttons: 0, ..HELD };
        c.tell(1, last);
        assert_eq!(c.get(1), Some(last));
        c.clear(1);
        c.clear(40);
        assert_eq!(c.get(1), None);
    }
}
