//! The interpolation buffer of gs-net's `GSNetInterpolator`: how many snapshots remote entities are drawn behind, sized
//! from how evenly and how late the snapshots arrive, and the newest snapshot ticks it brackets a render time with.
//!
//! Numbers are `f64` in the script's order, so a delay is the script's to the bit.

/// The most the delay may move toward its target, in snapshots per snapshot interval.
const GROW_RATE: f64 = 0.2;
/// How many snapshots the lateness percentile looks back over.
const LATENESS_WINDOW: usize = 64;
/// The delay's limits, in snapshots.
const DELAY_MIN: f64 = 1.0;
const DELAY_MAX: f64 = 10.0;

/// What of `GSNetConfig` the buffer reads.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub adaptive: bool,
    pub tick_rate: f64,
    pub ticks_per_snapshot: f64,
    pub max_extrapolation_sec: f64,
    pub ease_max: f64,
    pub ease_sec: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            adaptive: true,
            tick_rate: 60.0,
            ticks_per_snapshot: 2.0,
            max_extrapolation_sec: 0.0,
            ease_max: 0.0,
            ease_sec: 0.0,
        }
    }
}

/// A change of the whole-snapshot delay worth a log line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub from: f64,
    pub to: f64,
}

#[derive(Debug)]
pub struct Buffer {
    pub settings: Settings,
    timeline: Vec<i64>,
    pub delay: f64,
    pub target: f64,
    pub interval_ms: f64,
    pub jitter_ms: f64,
    last_arrival_ms: i64,
    pub frame_elapsed: f64,
    frame_driven: bool,
    lateness: Vec<(f64, bool)>,
    last_late_tick: i64,
    late_fed: bool,
    sorted: Vec<f64>,
}

impl Default for Buffer {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            timeline: Vec::new(),
            delay: 2.0,
            target: 2.0,
            interval_ms: 0.0,
            jitter_ms: 0.0,
            last_arrival_ms: 0,
            frame_elapsed: 0.0,
            frame_driven: false,
            lateness: Vec::new(),
            last_late_tick: -1,
            late_fed: false,
            sorted: Vec::new(),
        }
    }
}

impl Buffer {
    /// Starts the delay at `snapshots`.
    pub fn start(&mut self, snapshots: f64) {
        self.delay = snapshots;
        self.target = snapshots;
    }

    /// Notes that a sample at `tick` is held; the oldest tick past `capacity` goes.
    pub fn note_tick(&mut self, tick: i64, capacity: usize) {
        match self.timeline.last() {
            Some(&last) if last == tick => return,
            Some(&last) if last > tick => match self.timeline.binary_search(&tick) {
                Ok(_) => return,
                Err(at) => self.timeline.insert(at, tick),
            },
            _ => self.timeline.push(tick),
        }
        if self.timeline.len() > capacity {
            self.timeline.remove(0);
        }
    }

    /// The two snapshot ticks around `render`: `(-1, -1)` before the oldest or with none held, the newest twice at or
    /// past it, one tick twice when exactly on it.
    pub fn bracket(&self, render: f64) -> (i64, i64) {
        let (Some(&first), Some(&last)) = (self.timeline.first(), self.timeline.last()) else {
            return (-1, -1);
        };
        if render < first as f64 {
            return (-1, -1);
        }
        if render >= last as f64 {
            return (last, last);
        }
        let after = self.timeline.partition_point(|&t| t as f64 <= render);
        let older = self.timeline[after - 1];
        if older as f64 == render {
            return (older, older);
        }
        (older, self.timeline[after])
    }

    /// A snapshot arrived at `now_ms`.
    pub fn arrival(&mut self, now_ms: i64) -> Option<Moved> {
        if self.last_arrival_ms > 0 {
            let gap = (now_ms - self.last_arrival_ms) as f64;
            if self.interval_ms <= 0.0 {
                self.interval_ms = gap;
            } else {
                self.interval_ms = self.interval_ms * 0.9 + gap * 0.1;
                self.jitter_ms = self.jitter_ms * 0.9 + (gap - self.interval_ms).abs() * 0.1;
            }
        }
        self.last_arrival_ms = now_ms;
        (self.settings.adaptive && !self.late_fed)
            .then(|| self.adapt())
            .flatten()
    }

    /// The snapshot of `tick` was read while the receive timeline stood at `received`.
    pub fn late(&mut self, tick: i64, received: i64) -> Option<Moved> {
        self.late_fed = true;
        let period = self.settings.ticks_per_snapshot;
        let lost =
            self.last_late_tick >= 0 && (tick - self.last_late_tick) as f64 > period * 1.5;
        self.last_late_tick = self.last_late_tick.max(tick);
        self.lateness.push(((received - tick).max(0) as f64, lost));
        if self.lateness.len() > LATENESS_WINDOW {
            self.lateness.remove(0);
        }
        self.settings.adaptive.then(|| self.adapt()).flatten()
    }

    /// The 95th percentile of the window's lateness, in ticks.
    pub fn late_ticks(&mut self) -> f64 {
        if self.lateness.is_empty() {
            return 0.0;
        }
        self.sorted.clear();
        self.sorted.extend(self.lateness.iter().map(|l| l.0));
        self.sorted.sort_unstable_by(f64::total_cmp);
        let top = self.sorted.len() - 1;
        self.sorted[((0.95 * top as f64).ceil() as usize).min(top)]
    }

    pub fn lost_in_window(&self) -> i64 {
        self.lateness.iter().filter(|l| l.1).count() as i64
    }

    /// Moves the delay toward its target by what `elapsed` seconds of frame allow.
    pub fn advance(&mut self, elapsed: f64) {
        self.frame_driven = true;
        self.frame_elapsed = elapsed.max(0.0);
        let step = GROW_RATE * self.frame_elapsed * self.settings.tick_rate.max(1.0)
            / self.settings.ticks_per_snapshot.max(1.0);
        self.delay = if (self.target - self.delay).abs() <= step {
            self.target
        } else {
            self.delay + (self.target - self.delay).signum() * step
        };
    }

    fn adapt(&mut self) -> Option<Moved> {
        if self.interval_ms <= 0.0 && self.lateness.is_empty() {
            return None;
        }
        let s = self.settings;
        let interval = s.ticks_per_snapshot / s.tick_rate.max(1.0) * 1000.0;
        let mut needed = 1.0 + self.jitter_ms * 2.0 / interval.max(1.0);
        if !self.lateness.is_empty() {
            let period = s.ticks_per_snapshot.max(1.0);
            let mut ticks = period + self.late_ticks();
            if self.lateness.iter().any(|l| l.1) {
                ticks += period;
            }
            needed = needed.max(ticks / period);
        }
        needed = needed.clamp(DELAY_MIN, DELAY_MAX);
        let (from, before) = (self.target, self.delay);
        // Up at once, down slowly: a buffer that shrinks on one good window starves on the next.
        self.target = if needed > from {
            needed
        } else {
            from + (needed - from) * 0.01
        };
        if !self.frame_driven {
            self.delay = self.target;
        }
        (before.floor() != self.delay.floor()).then_some(Moved {
            from: before,
            to: self.delay,
        })
    }

    pub fn delay_ticks(&self) -> f64 {
        self.delay * self.settings.ticks_per_snapshot
    }

    pub fn delay_ms(&self) -> f64 {
        self.delay_ticks() / self.settings.tick_rate.max(1.0) * 1000.0
    }

    pub fn max_ticks(&self) -> f64 {
        self.settings.max_extrapolation_sec * self.settings.tick_rate
    }

    /// Forgets the ticks held and the arrival times; the delay stays.
    pub fn clear(&mut self) {
        self.timeline.clear();
        self.interval_ms = 0.0;
        self.jitter_ms = 0.0;
        self.last_arrival_ms = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brackets_the_held_ticks() {
        let mut b = Buffer::default();
        assert_eq!(b.bracket(3.0), (-1, -1));
        for tick in [10, 14, 12, 12] {
            b.note_tick(tick, 32);
        }
        assert_eq!(b.bracket(9.5), (-1, -1));
        assert_eq!(b.bracket(12.0), (12, 12));
        assert_eq!(b.bracket(13.0), (12, 14));
        assert_eq!(b.bracket(20.0), (14, 14));
        b.note_tick(16, 3);
        assert_eq!(b.bracket(11.0), (-1, -1));
    }

    #[test]
    fn grows_through_advance_only() {
        let mut b = Buffer::default();
        b.advance(0.0);
        b.late(2, 12);
        assert_eq!(b.delay, 2.0);
        assert_eq!(b.target, 6.0);
        b.advance(0.1);
        assert!((b.delay - 2.6).abs() < 1e-9);
    }
}
