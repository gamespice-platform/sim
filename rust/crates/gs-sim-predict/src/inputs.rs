//! The client's unacknowledged inputs, a copy of `GSNetInput.Buffer` pushed on every write.

use std::collections::VecDeque;

/// Inputs by tick, oldest first, plus the newest one acknowledged.
#[derive(Debug)]
pub struct Inputs<T> {
    held: VecDeque<(i64, T)>,
    acknowledged: Option<(i64, T)>,
}

impl<T> Default for Inputs<T> {
    fn default() -> Self {
        Self {
            held: VecDeque::new(),
            acknowledged: None,
        }
    }
}

impl<T: Clone> Inputs<T> {
    /// Inserts in tick order and drops the oldest past `capacity`. A tick already held keeps its first input.
    pub fn push(&mut self, tick: i64, input: T, capacity: usize) {
        let mut at = self.held.len();
        while at > 0 && self.held[at - 1].0 > tick {
            at -= 1;
        }
        if at > 0 && self.held[at - 1].0 == tick {
            return;
        }
        self.held.insert(at, (tick, input));
        while self.held.len() > capacity {
            self.held.pop_front();
        }
    }

    /// Removes the input of one tick.
    pub fn take(&mut self, tick: i64) {
        if let Some(at) = self.held.iter().position(|(t, _)| *t == tick) {
            self.held.remove(at);
        }
    }

    /// Drops everything through `tick`, remembering the newest dropped.
    pub fn acknowledge(&mut self, tick: i64) {
        while self.held.front().is_some_and(|(t, _)| *t <= tick) {
            self.acknowledged = self.held.pop_front();
        }
    }

    /// Sets the acknowledged input, for a copy made from a buffer already in use.
    pub fn set_acknowledged(&mut self, tick: i64, input: T) {
        self.acknowledged = Some((tick, input));
    }

    pub fn clear(&mut self) {
        self.held.clear();
        self.acknowledged = None;
    }

    pub fn len(&self) -> usize {
        self.held.len()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The input a replay of `tick` runs on: its own, or over a hole (inputs on both sides) the one before it.
    pub fn for_replay(&self, tick: i64) -> Option<T> {
        let after = self.held.partition_point(|(t, _)| *t < tick);
        match self.held.get(after) {
            Some((t, input)) if *t == tick => return Some(input.clone()),
            // Nothing newer: not a hole, but a tick this client has not played yet.
            None => return None,
            Some(_) => {}
        }
        if after > 0 {
            return Some(self.held[after - 1].1.clone());
        }
        self.acknowledged
            .as_ref()
            .filter(|(t, _)| *t < tick)
            .map(|(_, input)| input.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(ticks: &[i64]) -> Inputs<i64> {
        let mut out = Inputs::default();
        for &t in ticks {
            out.push(t, t * 10, 120);
        }
        out
    }

    #[test]
    fn keeps_order_and_the_first_of_a_tick() {
        let mut inputs = of(&[3, 1, 2]);
        inputs.push(2, 99, 120);
        assert_eq!(inputs.len(), 3);
        assert_eq!(inputs.for_replay(2), Some(20));
    }

    #[test]
    fn drops_the_oldest_past_capacity() {
        let mut inputs = Inputs::default();
        for t in 1..=5 {
            inputs.push(t, t, 3);
        }
        assert_eq!(inputs.len(), 3);
        // Tick 2 was dropped unacknowledged: nothing before it to stand in.
        assert_eq!(inputs.for_replay(2), None);
        assert_eq!(inputs.for_replay(3), Some(3));
    }

    #[test]
    fn a_hole_runs_on_the_input_before_it() {
        let inputs = of(&[1, 2, 5]);
        assert_eq!(inputs.for_replay(3), Some(20));
        assert_eq!(inputs.for_replay(4), Some(20));
        assert_eq!(inputs.for_replay(6), None);
    }

    #[test]
    fn a_hole_after_the_acknowledged_input_runs_on_it() {
        let mut inputs = of(&[1, 2, 5]);
        inputs.acknowledge(2);
        assert_eq!(inputs.for_replay(3), Some(20));
        assert_eq!(inputs.for_replay(2), None);
        inputs.clear();
        assert!(inputs.is_empty());
        assert_eq!(inputs.for_replay(3), None);
    }

    #[test]
    fn take_removes_one() {
        let mut inputs = of(&[1, 2, 3]);
        inputs.take(2);
        inputs.take(9);
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs.for_replay(2), Some(10));
    }
}
