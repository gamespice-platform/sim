//! Which traps a frame has to place again. A trap at rest poses the same every frame, so it is posed once and skipped.

use gs_sim_math::maxf;
use gs_sim_traps::{Presses, Timing};

/// How a trap is drawn at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posed {
    /// 0 at rest, 1 at full.
    pub extension: f64,
    /// Seconds its parts have been running.
    pub running: f64,
    /// Whether the tell's flash is on.
    pub lit: bool,
    /// Whether its button can be pressed.
    pub ready: bool,
}

/// One trap's drawing rules, and what it was last drawn as.
#[derive(Clone, Copy, Debug)]
pub struct TrapPose {
    /// Seconds after a press from which nothing about the trap changes.
    settle: f64,
    cooldown: f64,
    tell: f64,
    /// The press it was last posed at rest after (-1: never pressed), or `None` while it runs.
    rested: Option<i32>,
    last: Option<Posed>,
}

/// The inputs as the script compares them, in `f32`.
fn same(a: &Posed, b: &Posed) -> bool {
    a.extension as f32 == b.extension as f32
        && a.running as f32 == b.running as f32
        && a.lit == b.lit
        && a.ready == b.ready
}

impl TrapPose {
    pub fn new(settle: f64, cooldown: f64, tell: f64) -> Self {
        Self {
            settle,
            cooldown,
            tell,
            rested: None,
            last: None,
        }
    }

    fn ready(&self, timing: &Timing, fired: Option<i32>, tick: i64, hertz: f64) -> bool {
        match fired {
            None => false,
            Some(at) if at < 0 => true,
            Some(_) if self.cooldown <= 0.0 => false,
            Some(at) => {
                (tick - i64::from(at)) as f64 / hertz >= maxf(self.cooldown, timing.duration())
            }
        }
    }

    /// How trap `index` is drawn at `seconds`, or `None` when that is how it was drawn last.
    pub fn at(
        &mut self,
        index: usize,
        timing: &Timing,
        seconds: f64,
        presses: Presses,
    ) -> Option<Posed> {
        let hertz = presses.hertz();
        let fired = presses.fired.get(index).copied();
        let at_fire = fired.unwrap_or(-1);
        let settled =
            at_fire < 0 || seconds - f64::from(at_fire) / hertz >= self.settle + 1.0 / hertz;
        if settled && self.rested == Some(at_fire) {
            return None;
        }
        self.rested = settled.then_some(at_fire);

        let since = presses.since(index, seconds);
        let telling = self.tell > 0.0 && since >= 0.0 && since < timing.delay;
        let posed = Posed {
            extension: timing.extension(since),
            running: timing.running(since),
            lit: telling && (since * 10.0) as i64 % 2 == 0,
            ready: self.ready(timing, fired, (seconds * hertz).round() as i64, hertz),
        };
        if self.last.is_some_and(|last| same(&last, &posed)) {
            return None;
        }
        self.last = Some(posed);
        Some(posed)
    }
}
