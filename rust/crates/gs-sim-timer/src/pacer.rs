//! Paces a sim host's frames to its tick rate: one precise sleep, then a short spin, and what the waits measured.
//! The clock is the caller's (microseconds), so the schedule is tested on a made-up one.

use crate::Sleeper;
use std::time::Instant;

/// The share of the period a frame may wake late of the tick (usec): a tick only runs once the accumulator holds a whole period.
pub const WAKE_LATE_USEC: i64 = 150;
/// The shortest stretch worth a sleep (usec).
const STEP_USEC: i64 = 1000;
/// The wait the spin always keeps (usec), however well the sleeps behave.
const MIN_MARGIN_USEC: i64 = 600;
/// A gap between two reads of the spin loop over this is the thread having been descheduled (usec).
const STALL_USEC: i64 = 1000;
/// Weights of one sleep's overshoot in the average the margin follows, rising and falling. An average, not the worst: a
/// coarse timer holds it up, a busy box's rare long wake is soon forgotten (spinning there takes a core from the client).
const HINT_UP: f64 = 0.5;
const HINT_DOWN: f64 = 0.05;
/// Decay per frame of a hint no sleep measured (the whole wait spun), so a timer that got better is tried again.
const HINT_IDLE_DECAY: f64 = 0.999;
/// The longest gap kept (usec).
const GAP_CAP_USEC: i64 = 1_000_000;

/// When the next frame is due, from the last one's `deadline` (0: none yet), at `now`. With `catching_up` a late frame is
/// not followed by a wait: the engine already owes the ticks, and a wait would add a period to the debt, so one spike kept
/// every later frame at several ticks. Without it a frame late by a period waits a whole one.
pub fn next_deadline(deadline: i64, now: i64, period: i64, catching_up: bool) -> i64 {
    let due = deadline + period;
    if deadline == 0 {
        now + period
    } else if catching_up {
        if now > due + period { now } else { due }
    } else if now > due {
        now + period
    } else {
        due
    }
}

/// One report window: the gaps between tick starts against the period, and what the waits measured (usec).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub gaps: i64,
    pub gap_p50: i64,
    pub gap_p95: i64,
    pub gap_max: i64,
    /// Gaps over one and a half periods.
    pub late: i64,
    pub over_max: i64,
    pub stalls: i64,
    pub stall_max: i64,
    pub spin: i64,
    /// Frames, and how many worked for more than a period before their wait.
    pub frames: i64,
    pub frames_over: i64,
    pub wall: i64,
}

pub struct Pacer {
    sleeper: Sleeper,
    born: Instant,
    deadline: i64,
    over_hint: f64,
    last_tick: i64,
    last_exit: i64,
    window_start: i64,
    gaps: Vec<i32>,
    seen: Window,
}

impl Default for Pacer {
    fn default() -> Self {
        Pacer {
            sleeper: Sleeper::new(),
            born: Instant::now(),
            deadline: 0,
            over_hint: 0.0,
            last_tick: 0,
            last_exit: 0,
            window_start: 0,
            gaps: Vec::new(),
            seen: Window::default(),
        }
    }
}

impl Pacer {
    /// Microseconds since this pacer was made, never 0 (which means "none yet" here).
    fn now(&self) -> i64 {
        self.born.elapsed().as_micros() as i64 + 1
    }

    pub fn sleeper(&self) -> &Sleeper {
        &self.sleeper
    }

    /// A tick starts now.
    pub fn note_tick(&mut self) {
        let now = self.now();
        if self.last_tick > 0 {
            self.gaps
                .push((now - self.last_tick).min(GAP_CAP_USEC) as i32);
        }
        self.last_tick = now;
    }

    /// Waits until the next tick of `period` usec is due and returns how long it waited (usec).
    pub fn pace(&mut self, period: i64, catching_up: bool) -> i64 {
        let from = self.now();
        if self.last_exit > 0 {
            self.seen.frames += 1;
            self.seen.frames_over += i64::from(from - self.last_exit > period);
        }
        if self.window_start == 0 {
            self.window_start = from;
        }
        self.deadline = next_deadline(self.deadline, from, period, catching_up);
        let target = self.deadline + WAKE_LATE_USEC;
        let margin = ((self.over_hint * 1.25) as i64 + MIN_MARGIN_USEC).min(period);
        let mut now = from;
        let mut slept = false;
        while target - now > margin + STEP_USEC {
            let ask = target - now - margin;
            self.sleeper.sleep_usec(ask as u64);
            let after = self.now();
            let over = (after - now - ask).max(0);
            self.seen.over_max = self.seen.over_max.max(over);
            let over = over as f64;
            let weight = if over > self.over_hint {
                HINT_UP
            } else {
                HINT_DOWN
            };
            self.over_hint += (over - self.over_hint) * weight;
            slept = true;
            now = after;
        }
        if !slept {
            self.over_hint *= HINT_IDLE_DECAY;
        }
        let spin_from = now;
        while now < target {
            std::hint::spin_loop();
            let read = self.now();
            if read - now > STALL_USEC {
                self.seen.stall_max = self.seen.stall_max.max(read - now);
                self.seen.stalls += 1;
            }
            now = read;
        }
        self.seen.spin += now - spin_from;
        self.last_exit = now;
        now - from
    }

    /// The window so far against `period`; [`Pacer::reset_window`] starts the next.
    pub fn window(&self, period: i64) -> Window {
        let mut sorted = self.gaps.clone();
        sorted.sort_unstable();
        let pick = |share: f64| -> i64 {
            let last = sorted.len().saturating_sub(1);
            sorted
                .get((last as f64 * share) as usize)
                .map_or(0, |g| i64::from(*g))
        };
        Window {
            gaps: sorted.len() as i64,
            gap_p50: pick(0.5),
            gap_p95: pick(0.95),
            gap_max: pick(1.0),
            late: sorted
                .iter()
                .filter(|g| i64::from(**g) > period * 3 / 2)
                .count() as i64,
            wall: (self.now() - self.window_start).max(1),
            ..self.seen
        }
    }

    pub fn reset_window(&mut self) {
        self.gaps.clear();
        self.seen = Window::default();
        self.window_start = self.now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: i64 = 15151;

    /// The engine's accumulator and the schedule on a made-up clock: (frames a second, most ticks in one frame) well
    /// after one 60 ms spike.
    fn paced_frames(tick_usec: i64, catching_up: bool) -> (i64, i64) {
        let (mut now, mut last, mut owed, mut deadline) = (0, 0, 0, 0);
        let (mut frames, mut most, mut spiked) = (0, 0, false);
        while now < 12_000_000 {
            owed += now - last;
            last = now;
            let ticks = (owed / PERIOD).min(8);
            owed -= ticks * PERIOD;
            now += ticks * tick_usec + 1500;
            if !spiked && now > 1_000_000 {
                spiked = true;
                now += 60_000;
            }
            deadline = next_deadline(deadline, now, PERIOD, catching_up);
            now = now.max(deadline + WAKE_LATE_USEC);
            if now > 2_000_000 {
                frames += 1;
                most = most.max(ticks);
            }
        }
        (frames / 10, most)
    }

    #[test]
    fn a_spike_is_caught_up_only_without_the_wait() {
        let (fps, most) = paced_frames(9500, true);
        assert!(fps >= 65 && most == 1, "{fps} {most}");
        let (fps, most) = paced_frames(9500, false);
        assert!(fps < 30 && most >= 3, "{fps} {most}");
    }

    #[test]
    fn the_schedule_holds() {
        assert_eq!(next_deadline(0, 500, PERIOD, true), 500 + PERIOD);
        assert_eq!(
            next_deadline(1000, 1000 + PERIOD / 2, PERIOD, true),
            1000 + PERIOD
        );
        let late = 1000 + PERIOD * 2;
        assert_eq!(next_deadline(1000, late, PERIOD, true), 1000 + PERIOD);
        assert_eq!(next_deadline(1000, late + 1, PERIOD, true), late + 1);
        assert_eq!(next_deadline(1000, late, PERIOD, false), late + PERIOD);
    }

    #[test]
    fn frames_never_end_early_and_the_window_counts_them() {
        let mut p = Pacer::default();
        let t0 = Instant::now();
        for _ in 0..10 {
            p.note_tick();
            assert!(p.pace(5000, true) >= 0);
        }
        assert!(t0.elapsed().as_micros() >= 9 * 5000);
        let w = p.window(5000);
        assert_eq!((w.gaps, w.frames), (9, 9));
        assert!(w.gap_p50 <= w.gap_p95 && w.gap_p95 <= w.gap_max && w.wall > 0);
        p.reset_window();
        let w = p.window(5000);
        assert_eq!((w.gaps, w.frames, w.gap_max, w.spin), (0, 0, 0, 0));
    }
}
