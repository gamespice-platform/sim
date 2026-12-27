//! Keys that fall due at a tick: the owner pushes a key's tick when it writes it, and asks once a tick which have passed.

/// (key, due tick), in the order the keys were first set.
#[derive(Default, Debug)]
pub struct Deadlines {
    rows: Vec<(i64, i64)>,
}

impl Deadlines {
    /// Sets or moves [`key`]'s tick. A key already held keeps its place in the order.
    pub fn set(&mut self, key: i64, due: i64) {
        match self.rows.iter_mut().find(|r| r.0 == key) {
            Some(r) => r.1 = due,
            None => self.rows.push((key, due)),
        }
    }

    pub fn clear(&mut self, key: i64) {
        self.rows.retain(|r| r.0 != key);
    }

    pub fn reset(&mut self) {
        self.rows.clear();
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The keys due at [`tick`] or before, in order. They stay held until cleared.
    pub fn due(&self, tick: i64) -> impl Iterator<Item = i64> + '_ {
        self.rows.iter().filter(move |r| tick >= r.1).map(|r| r.0)
    }

    /// [`Self::due`], with those keys held no longer.
    pub fn take_due(&mut self, tick: i64) -> Vec<i64> {
        let out: Vec<i64> = self.due(tick).collect();
        self.rows.retain(|r| tick < r.1);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Deadlines;

    #[test]
    fn due_in_first_set_order_until_cleared() {
        let mut d = Deadlines::default();
        d.set(5, 10);
        d.set(2, 8);
        d.set(9, 20);
        assert_eq!(d.due(7).count(), 0);
        assert_eq!(d.due(10).collect::<Vec<_>>(), [5, 2]);
        d.set(5, 30);
        assert_eq!(d.due(20).collect::<Vec<_>>(), [2, 9]);
        assert_eq!(d.due(30).collect::<Vec<_>>(), [5, 2, 9]);
        d.clear(2);
        assert_eq!(d.len(), 2);
        assert_eq!(d.take_due(20), [9]);
        assert_eq!((d.take_due(20).len(), d.len()), (0, 1));
        d.reset();
        assert!(d.is_empty());
    }
}
