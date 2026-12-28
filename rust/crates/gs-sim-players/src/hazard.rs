//! Ground that hurts (GameSpice Effects' `GSHazardPool`): how wide a puddle is, what it does to somebody standing in it
//! and when it pays.

/// The numbers of a `GSHazardProfile` a tick reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Profile {
    pub dps_start: f64,
    pub ramp_seconds: f64,
    pub tick_interval: f64,
    pub slow_factor: f64,
    pub grow_seconds: f64,
    pub start_fraction: f64,
}

impl Profile {
    /// The radius `age` seconds after the puddle landed.
    pub fn radius(&self, full: f64, age: f64) -> f64 {
        if self.grow_seconds <= 0.0 {
            return full;
        }
        // Not `clamp`, which panics on a start fraction over 1.
        full * (age / self.grow_seconds).max(self.start_fraction).min(1.0)
    }

    /// Damage a second to somebody who has stood in it for `stood` seconds.
    pub fn rate(&self, full: f64, stood: f64) -> f64 {
        if self.ramp_seconds <= 0.0 {
            return full;
        }
        let t = (stood / self.ramp_seconds).clamp(0.0, 1.0);
        self.dps_start + (full - self.dps_start) * t
    }

    /// `(payment, owed after)` for a tick of `delta` with `owed` seconds unpaid; no payment while the interval runs.
    pub fn pay(&self, rate: f64, owed: f64, delta: f64) -> (Option<f64>, f64) {
        if self.tick_interval <= 0.0 {
            return (Some(rate * delta), 0.0);
        }
        let owed = owed + delta;
        if owed >= self.tick_interval {
            (Some(rate * owed), 0.0)
        } else {
            (None, owed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_puddle_grows_ramps_and_pays_by_interval() {
        let p = Profile {
            dps_start: 2.0,
            ramp_seconds: 2.0,
            tick_interval: 0.5,
            slow_factor: 1.0,
            grow_seconds: 1.0,
            start_fraction: 0.25,
        };
        assert_eq!(p.radius(4.0, 0.0), 1.0);
        assert_eq!(p.radius(4.0, 9.0), 4.0);
        assert_eq!(p.rate(12.0, 1.0), 7.0);
        assert_eq!(p.pay(8.0, 0.0, 0.25), (None, 0.25));
        assert_eq!(p.pay(8.0, 0.25, 0.25), (Some(4.0), 0.0));
        let flat = Profile::default();
        assert_eq!(flat.pay(8.0, 0.0, 0.25), (Some(2.0), 0.0));
        assert_eq!(flat.rate(12.0, 0.0), 12.0);
    }
}
