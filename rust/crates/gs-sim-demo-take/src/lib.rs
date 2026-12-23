//! One open episode of gs-bot-record's `GSBotDemoRecorder`: every tick offered, one frame kept per
//! `stride` ticks, its action the mean (or, for a discrete value, the mode) held over the gap.

/// One action value over the current gap.
#[derive(Clone, Debug)]
enum Held {
    Sum(f32),
    /// Each value seen and how often, in the order first seen: a tie goes to the earliest.
    Seen(Vec<(f32, u32)>),
}

impl Held {
    fn add(&mut self, value: f32) {
        match self {
            Held::Sum(sum) => *sum = (f64::from(*sum) + f64::from(value)) as f32,
            Held::Seen(seen) => {
                let same = |v: f32| v == value || (v.is_nan() && value.is_nan());
                match seen.iter_mut().find(|(v, _)| same(*v)) {
                    Some((_, n)) => *n += 1,
                    None => seen.push((value, 1)),
                }
            }
        }
    }

    /// The value held over `ticks` ticks, starting the next gap.
    fn take(&mut self, ticks: u32) -> f32 {
        match self {
            Held::Sum(sum) => {
                let mean = f64::from(*sum) / f64::from(ticks.max(1));
                *sum = 0.0;
                mean as f32
            }
            Held::Seen(seen) => {
                let mut best = (0.0, 0);
                for &(value, n) in seen.iter() {
                    if n > best.1 {
                        best = (value, n);
                    }
                }
                seen.clear();
                best.0
            }
        }
    }
}

/// What became of one offered tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// The wrong number of values.
    Bad,
    /// Counted into the gap, or a tick already offered.
    Held,
    /// Closed the gap: a frame was kept.
    Kept,
}

/// An open episode.
#[derive(Clone, Debug, Default)]
pub struct Take {
    observation_size: usize,
    stride: u32,
    held: Vec<Held>,
    gap: u32,
    last_tick: i64,
    last_observation: Vec<f32>,
    frames: Vec<f32>,
}

impl Take {
    /// `discrete` has one flag per action value.
    pub fn new(discrete: &[bool], observation_size: usize, stride: u32) -> Self {
        let held = discrete.iter().map(|&mode| {
            if mode {
                Held::Seen(Vec::new())
            } else {
                Held::Sum(0.0)
            }
        });
        Self {
            observation_size,
            stride,
            held: held.collect(),
            last_tick: -1,
            ..Self::default()
        }
    }

    /// Offers one tick; a negative `tick` is never a repeat.
    pub fn offer(&mut self, observation: &[f32], action: &[f32], tick: i64) -> Offer {
        if observation.len() != self.observation_size || action.len() != self.held.len() {
            return Offer::Bad;
        }
        if tick >= 0 {
            if tick == self.last_tick {
                return Offer::Held;
            }
            self.last_tick = tick;
        }
        for (held, &value) in self.held.iter_mut().zip(action) {
            held.add(value);
        }
        self.gap += 1;
        self.last_observation.clear();
        self.last_observation.extend_from_slice(observation);
        if self.gap < self.stride {
            return Offer::Held;
        }
        self.keep();
        Offer::Kept
    }

    /// Closes a gap still open and hands the frames over, each an observation then its action.
    pub fn finish(&mut self) -> Vec<f32> {
        if self.gap > 0 {
            self.keep();
        }
        std::mem::take(&mut self.frames)
    }

    fn keep(&mut self) {
        self.frames.extend_from_slice(&self.last_observation);
        let gap = self.gap;
        self.frames
            .extend(self.held.iter_mut().map(|held| held.take(gap)));
        self.gap = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_the_last_observation_and_the_action_over_the_gap() {
        let mut take = Take::new(&[false, true], 1, 3);
        assert_eq!(take.offer(&[1.0], &[1.0, 5.0], 1), Offer::Held);
        assert_eq!(take.offer(&[2.0], &[2.0, 7.0], 2), Offer::Held);
        assert_eq!(take.offer(&[3.0], &[6.0, 7.0], 3), Offer::Kept);
        assert_eq!(take.finish(), vec![3.0, 3.0, 7.0]);
    }

    #[test]
    fn a_repeated_tick_counts_once_and_a_tie_goes_to_the_first_value() {
        let mut take = Take::new(&[true], 0, 4);
        assert_eq!(take.offer(&[], &[2.0], 1), Offer::Held);
        assert_eq!(take.offer(&[], &[9.0], 1), Offer::Held);
        assert_eq!(take.offer(&[], &[1.0], 2), Offer::Held);
        assert_eq!(take.finish(), vec![2.0]);
        assert_eq!(take.finish(), Vec::<f32>::new());
    }

    #[test]
    fn the_wrong_sizes_are_refused() {
        let mut take = Take::new(&[false], 2, 1);
        assert_eq!(take.offer(&[1.0], &[1.0], 1), Offer::Bad);
        assert_eq!(take.offer(&[1.0, 2.0], &[], 1), Offer::Bad);
        assert_eq!(take.offer(&[1.0, 2.0], &[4.0], 1), Offer::Kept);
    }
}
