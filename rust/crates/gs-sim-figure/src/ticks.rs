//! Which figures one ticker has to run this frame: gs-player-char's `gs_humanoid_figure_ticks.gd` asked every figure,
//! every frame, whether its drawn origin moved since the floor under it was last found. The places live here and are
//! written when a figure finds its floor, so a still figure costs one comparison and no script.

use gs_sim_math::Vec3;

#[derive(Clone, Copy)]
struct Row {
    /// Where the figure last stood on the floor found under it; infinite: nowhere yet.
    settled: Vec3,
    /// Runs every frame (a figure that measures its own movement).
    always: bool,
    used: bool,
}

/// The figures on one ticker, by slot.
#[derive(Default)]
pub struct Ticks {
    rows: Vec<Row>,
    free: Vec<usize>,
}

impl Ticks {
    /// A slot for one more figure, a left one first. It is due until it settles.
    pub fn join(&mut self, always: bool) -> usize {
        let row = Row {
            settled: Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
            always,
            used: true,
        };
        if let Some(slot) = self.free.pop() {
            self.rows[slot] = row;
            return slot;
        }
        self.rows.push(row);
        self.rows.len() - 1
    }

    /// Frees `slot`; false when it was not in use.
    pub fn leave(&mut self, slot: usize) -> bool {
        match self.rows.get_mut(slot) {
            Some(row) if row.used => {
                row.used = false;
                self.free.push(slot);
                true
            }
            _ => false,
        }
    }

    pub fn used(&self, slot: usize) -> bool {
        self.rows.get(slot).is_some_and(|r| r.used)
    }

    pub fn settle(&mut self, slot: usize, at: Vec3) {
        if let Some(row) = self.rows.get_mut(slot) {
            row.settled = at;
        }
    }

    pub fn set_always(&mut self, slot: usize, on: bool) {
        if let Some(row) = self.rows.get_mut(slot) {
            row.always = on;
        }
    }

    /// Whether the figure in `slot` runs every frame.
    pub fn always(&self, slot: usize) -> bool {
        self.rows.get(slot).is_some_and(|r| r.always)
    }

    /// Whether the figure in `slot`, now drawn at `at`, has a frame to run.
    pub fn due(&self, slot: usize, at: Vec3) -> bool {
        self.rows.get(slot).is_some_and(|r| {
            let s = r.settled;
            r.used && (r.always || at.x != s.x || at.y != s.y || at.z != s.z)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_is_due_until_it_settles_and_again_once_moved() {
        let mut t = Ticks::default();
        let a = t.join(false);
        let at = Vec3::new(1.0, 2.0, 3.0);
        assert!(t.due(a, at));
        t.settle(a, at);
        assert!(!t.due(a, at));
        assert!(t.due(a, Vec3::new(1.0, 2.000_001, 3.0)));
    }

    #[test]
    fn an_always_figure_is_due_standing_still() {
        let mut t = Ticks::default();
        let a = t.join(true);
        let at = Vec3::new(0.0, 0.0, 0.0);
        t.settle(a, at);
        assert!(t.due(a, at) && t.always(a) && !t.always(7));
        t.set_always(a, false);
        assert!(!t.due(a, at));
    }

    #[test]
    fn a_left_slot_is_never_due_and_is_given_out_unsettled() {
        let mut t = Ticks::default();
        let a = t.join(false);
        let b = t.join(false);
        let at = Vec3::new(0.0, 0.0, 0.0);
        t.settle(a, at);
        assert!(t.leave(a));
        assert!(!t.leave(a));
        assert!(!t.due(a, Vec3::new(9.0, 0.0, 0.0)));
        assert_eq!(t.join(false), a);
        assert!(t.due(a, at));
        assert!(t.used(b) && !t.used(7) && !t.due(7, at));
    }
}
