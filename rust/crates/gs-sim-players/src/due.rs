//! The settled players of a tick whose lent spread is ticked with no script asking for it (`GSSimPlayerState.run_due_spreads`):
//! the walk ([`crate::settled::Asks::reach`]) offers each one it took.

/// The sprint bit of a motor row's buttons (`GSFpsCommand.BUTTON_SPRINT`).
pub const BUTTON_SPRINT: i64 = 4;

/// The slots waiting for their spread's tick.
#[derive(Default)]
pub struct Due {
    on: bool,
    slots: Vec<i64>,
}

impl Due {
    /// A new walk: nothing waits, and offers are taken only when `on`.
    pub fn begin(&mut self, on: bool) {
        self.on = on;
        self.slots.clear();
    }

    /// Queues player `slot` whose motor row ended with `buttons`; false leaves its spread to the caller. A row says
    /// only that sprint is held, not that the body sprints, so one that holds it is the script's.
    pub fn offer(&mut self, slot: usize, buttons: i64) -> bool {
        let takes = self.on && buttons & BUTTON_SPRINT == 0;
        if takes {
            self.slots.push(slot as i64);
        }
        takes
    }

    /// Takes player `slot` out again; whether it waited.
    pub fn withdraw(&mut self, slot: usize) -> bool {
        let before = self.slots.len();
        self.slots.retain(|&s| s != slot as i64);
        self.slots.len() != before
    }

    /// The waiting slots in the order they were offered; none wait after it.
    pub fn take(&mut self) -> Vec<i64> {
        std::mem::take(&mut self.slots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_queues_who_does_not_hold_sprint() {
        let mut due = Due::default();
        assert!(!due.offer(1, 0));
        due.begin(true);
        assert!(due.offer(3, 0));
        assert!(due.offer(1, !BUTTON_SPRINT));
        assert!(!due.offer(2, BUTTON_SPRINT | 1));
        assert_eq!(due.take(), [3, 1]);
        assert!(due.take().is_empty());
    }

    #[test]
    fn a_withdrawn_slot_and_the_last_walk_are_forgotten() {
        let mut due = Due::default();
        due.begin(true);
        for slot in [5, 6, 7] {
            due.offer(slot, 0);
        }
        assert!(due.withdraw(6));
        assert!(!due.withdraw(6));
        assert_eq!(due.take(), [5, 7]);
        due.offer(8, 0);
        due.begin(false);
        assert!(!due.offer(9, 0));
        assert!(due.take().is_empty());
    }
}
