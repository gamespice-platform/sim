//! Lightning, thunder and wind as pure functions of (a seed, a time): GameSpice Weather's `gs_weather_schedule.gd` is the
//! specification. Script floats are `f64`, vector components `f32`, and the sums are in the script's order.

use gs_sim_brain::num::Stream;

const BLOCK: i64 = 8;
const PRESENT: i64 = 0;
const OFFSET: i64 = 1;
const ANGLE: i64 = 2;
const DISTANCE: i64 = 3;
const POWER: i64 = 4;
const SOUND: i64 = 5;
const EARLIEST: f64 = 0.25;
const LATEST: f64 = 0.75;
/// The listener reach `max_delay` sizes its look-back window for.
const REACH: f64 = 2000.0;
const TAU: f64 = std::f64::consts::TAU;

/// A document's thunder, as the schedule reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Storm {
    pub key: i64,
    pub has_thunder: bool,
    pub interval: f64,
    pub chance: f64,
    pub centre: [f32; 3],
    pub min_distance: f64,
    pub max_distance: f64,
    pub height: f64,
    pub flash_duration: f64,
    pub speed_of_sound: f64,
    /// How many thunder sounds there are to pick from.
    pub sounds: i64,
}

/// One strike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    pub slot: i64,
    pub time: f64,
    pub position: [f32; 3],
    pub distance: f64,
    pub power: f64,
    /// Which thunder sound, when the document has any.
    pub sound: Option<usize>,
}

/// `Vector3.distance_to`, in single precision.
pub fn distance(from: [f32; 3], to: [f32; 3]) -> f64 {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    f64::from((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
}

fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let s = ((x - from) / (to - from)).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// The wind at `t`: the steady vector times one plus the gust.
pub fn wind_at(key: i64, wind: [f32; 3], strength: f64, period: f64, t: f64) -> [f32; 3] {
    let phase = Stream::new(key, 0).unit_at(1 << 40) * TAU;
    let gust = f64::max(
        (TAU * t / period + phase).sin() * (TAU * t / (period * 0.43) + 1.3).sin(),
        0.0,
    );
    let scale = (1.0 + strength * gust) as f32;
    [wind[0] * scale, wind[1] * scale, wind[2] * scale]
}

impl Storm {
    fn unit(&self, index: i64) -> f64 {
        Stream::new(self.key, 0).unit_at(index)
    }

    fn slot_of(&self, t: f64) -> i64 {
        (t / self.interval).floor() as i64
    }

    /// When slot `n` strikes, if it does.
    pub fn strike_time(&self, n: i64) -> Option<f64> {
        if !self.has_thunder || n < 0 {
            return None;
        }
        let base = n.wrapping_mul(BLOCK);
        let present = if self.chance <= 0.0 {
            false
        } else if self.chance >= 1.0 {
            true
        } else {
            self.unit(base + PRESENT) < self.chance
        };
        present.then(|| {
            (n as f64 + EARLIEST + self.unit(base + OFFSET) * (LATEST - EARLIEST)) * self.interval
        })
    }

    fn strike_distance(&self, n: i64) -> f64 {
        let u = self.unit(n * BLOCK + DISTANCE);
        let lo = self.min_distance * self.min_distance;
        let hi = self.max_distance * self.max_distance;
        (lo + u * (hi - lo)).sqrt()
    }

    pub fn position(&self, n: i64) -> [f32; 3] {
        let angle = self.unit(n * BLOCK + ANGLE) * TAU;
        let dist = self.strike_distance(n);
        let off = [
            (angle.cos() * dist) as f32,
            0.0,
            (angle.sin() * dist) as f32,
        ];
        [
            self.centre[0] + off[0],
            self.centre[1] + off[1],
            self.centre[2] + off[2],
        ]
    }

    fn power(&self, n: i64) -> f64 {
        0.5 + 0.5 * self.unit(n * BLOCK + POWER)
    }

    fn strike(&self, n: i64, time: f64) -> Strike {
        let sound = (self.sounds > 0).then(|| {
            if self.sounds == 1 {
                0
            } else {
                (self.unit(n * BLOCK + SOUND) * self.sounds as f64) as i64 % self.sounds
            }
        });
        Strike {
            slot: n,
            time,
            position: self.position(n),
            distance: self.strike_distance(n),
            power: self.power(n),
            sound: sound.map(|s| s as usize),
        }
    }

    /// Every strike whose time is in (`t0`, `t1`], in order.
    pub fn strikes_between(&self, t0: f64, t1: f64) -> impl Iterator<Item = Strike> + '_ {
        let asked = self.has_thunder && t1 > t0;
        let (first, last) = if asked {
            (self.slot_of(t0).max(0), self.slot_of(t1))
        } else {
            (0, -1)
        };
        let range = first..=last;
        range.filter_map(move |n| {
            let time = self.strike_time(n)?;
            (time > t0 && time <= t1).then(|| self.strike(n, time))
        })
    }

    /// Strikes whose thunder reaches `listener` in (`t0`, `t1`], with the delay and the metres it travelled.
    pub fn thunders_between(
        &self,
        listener: [f32; 3],
        t0: f64,
        t1: f64,
    ) -> impl Iterator<Item = (Strike, f64, f64)> + '_ {
        let max_delay = (self.max_distance + REACH + self.height) / self.speed_of_sound;
        let t_lo = t0 - max_delay;
        let asked = self.has_thunder && t1 > t0;
        let (first, last) = if asked {
            (self.slot_of(t_lo).max(0), self.slot_of(t1))
        } else {
            (0, -1)
        };
        let range = first..=last;
        range.filter_map(move |n| {
            let time = self.strike_time(n)?;
            if time <= t_lo || time > t1 {
                return None;
            }
            let metres = distance(listener, self.position(n));
            let delay = metres / self.speed_of_sound;
            let arrives = time + delay;
            (arrives > t0 && arrives <= t1).then(|| (self.strike(n, time), delay, metres))
        })
    }

    /// A flash `d` seconds after its strike: a sharp rise, a fall and a weaker flicker.
    pub fn envelope(&self, d: f64, power: f64) -> f64 {
        if d < 0.0 || d > self.flash_duration {
            return 0.0;
        }
        let k = self.flash_duration * 0.2;
        let main = smoothstep(0.0, 0.02, d) * (-d / k).exp();
        let d2 = d - 0.14;
        let flicker = if d2 > 0.0 {
            0.6 * smoothstep(0.0, 0.02, d2) * (-d2 / k).exp()
        } else {
            0.0
        };
        (main + flicker).clamp(0.0, 1.0) * power
    }

    /// Brightness and loudness for a strike `metres` away: 1 close, down to 0.2 far.
    pub fn distance_dim(&self, metres: f64) -> f64 {
        (1.0 - metres / (self.max_distance * 1.5)).clamp(0.2, 1.0)
    }

    fn slot_level(&self, n: i64, time: f64, t: f64, listener: [f32; 3]) -> f64 {
        let mut level = self.envelope(t - time, self.power(n));
        if listener != [f32::INFINITY; 3] {
            level *= self.distance_dim(distance(listener, self.position(n)));
        }
        level
    }

    /// The strongest flash at `t`: its slot and level.
    pub fn brightest(&self, t: f64, listener: [f32; 3]) -> Option<(i64, f64)> {
        if !self.has_thunder {
            return None;
        }
        let t0 = t - self.flash_duration - 0.001;
        let mut best = None;
        let mut best_level = 0.0;
        for n in self.slot_of(t0).max(0)..=self.slot_of(t) {
            let Some(time) = self.strike_time(n) else {
                continue;
            };
            if time > t0 && time <= t {
                let level = self.slot_level(n, time, t, listener);
                if level > best_level {
                    best_level = level;
                    best = Some((n, level));
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storm() -> Storm {
        Storm {
            key: 0x1234_5678,
            has_thunder: true,
            interval: 10.0,
            chance: 1.0,
            min_distance: 60.0,
            max_distance: 800.0,
            height: 200.0,
            flash_duration: 0.45,
            speed_of_sound: 343.0,
            sounds: 2,
            ..Storm::default()
        }
    }

    #[test]
    fn a_strike_falls_inside_its_slot_and_flashes_once() {
        let s = storm();
        let hits: Vec<Strike> = s.strikes_between(0.0, 30.0).collect();
        assert_eq!(hits.len(), 3);
        for hit in hits {
            let into = hit.time - hit.slot as f64 * s.interval;
            assert!((2.5..=7.5).contains(&into));
            assert!((60.0..=800.0).contains(&hit.distance));
            let (slot, level) = s.brightest(hit.time + 0.03, [0.0; 3]).unwrap();
            assert_eq!(slot, hit.slot);
            assert!(level > 0.0 && level <= 1.0);
        }
    }

    #[test]
    fn thunder_arrives_after_its_distance() {
        let s = storm();
        let hit = s.strikes_between(0.0, 10.0).next().unwrap();
        let metres = distance([0.0; 3], hit.position);
        let at = hit.time + metres / s.speed_of_sound;
        assert_eq!(
            s.thunders_between([0.0; 3], at - 0.01, at + 0.01).count(),
            1
        );
        assert_eq!(
            s.thunders_between([0.0; 3], at + 0.01, at + 0.02).count(),
            0
        );
    }
}
