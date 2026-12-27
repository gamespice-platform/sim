//! What a tick decides for the vehicles on a map before the driving: a command made safe, who is parked, what a spawn
//! pad does next, and when a wreck ends. gs-vehicle's `GSVehicleCommand.sanitise`, `GSVehicleSpawner._command_for`,
//! `gs_vehicle_pads.gd` and `GSVehicleWreck` are the originals; floats are theirs, `f64`.

use std::f64::consts::{FRAC_PI_2, TAU};

/// [param v] in range, 0 when it is not a number.
fn held(v: f64, low: f64, high: f64) -> f64 {
    let v = if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    };
    if v.is_finite() { v } else { 0.0 }
}

/// As [`held`], but an infinite number is 0 too.
fn finite(v: f64, low: f64, high: f64) -> f64 {
    if v.is_finite() {
        held(v, low, high)
    } else {
        0.0
    }
}

/// The engine's `fposmod`.
fn fposmod(x: f64, y: f64) -> f64 {
    let mut v = x % y;
    if (v < 0.0 && y > 0.0) || (v > 0.0 && y < 0.0) {
        v += y;
    }
    v + 0.0
}

/// How many numbers of a command [`sanitise`] checks: throttle, steer, brake, aim yaw, aim pitch, pitch, roll, yaw.
pub const AXES: usize = 8;

/// A driver's numbers as the physics may have them.
pub fn sanitise(raw: [f64; AXES]) -> [f64; AXES] {
    let [throttle, steer, brake, aim_yaw, aim_pitch, pitch, roll, yaw] = raw;
    [
        held(throttle, -1.0, 1.0),
        held(steer, -1.0, 1.0),
        held(brake, 0.0, 1.0),
        if aim_yaw.is_finite() {
            fposmod(aim_yaw, TAU)
        } else {
            0.0
        },
        finite(aim_pitch, -FRAC_PI_2, FRAC_PI_2),
        finite(pitch, -1.0, 1.0),
        finite(roll, -1.0, 1.0),
        finite(yaw, -1.0, 1.0),
    ]
}

/// A pad's limits as its author wrote them, 0 for none.
#[derive(Clone, Copy, Debug, Default)]
pub struct PadRules {
    pub low: i64,
    pub high: i64,
    pub abandon_sec: f64,
}

/// What a pad remembers between two looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    pub wait: f64,
    pub away: f64,
    /// Whether the player count has it on; `None` until somebody is in.
    pub on: Option<bool>,
    pub turn: f64,
}

/// A pad's vehicle as it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    /// None is out.
    None,
    /// Its body went without the spawner hearing of it.
    Gone,
    /// It is out: with nobody in it, and at its pad the right way up.
    There { empty: bool, home: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadAct {
    Nothing,
    /// Due a vehicle, once its space is clear.
    Fill,
    Gone,
    LetGo,
}

/// The seconds that go with them: how long a count has to last, and an abandoned vehicle's time on a pad without one.
#[derive(Clone, Copy, Debug)]
pub struct PadTimes {
    pub hold: f64,
    pub abandon: f64,
}

impl PadState {
    /// Whether [param players] in the match (`None`: nobody counts them) has this pad on.
    pub fn wanted(
        &mut self,
        rules: &PadRules,
        players: Option<i64>,
        hold: f64,
        delta: f64,
    ) -> bool {
        let Some(count) = players.filter(|_| rules.low > 0 || rules.high > 0) else {
            return true;
        };
        let fits = count >= rules.low && (rules.high <= 0 || count <= rules.high);
        match self.on {
            None if count <= 0 => return rules.low <= 0,
            None => {
                self.on = Some(fits);
                self.turn = 0.0;
            }
            Some(on) if on == fits => self.turn = 0.0,
            Some(_) => {
                self.turn += delta;
                if self.turn >= hold {
                    self.on = Some(fits);
                    self.turn = 0.0;
                }
            }
        }
        self.on == Some(true)
    }

    /// One look at the pad, [param delta] seconds after the last.
    pub fn step(
        &mut self,
        rules: &PadRules,
        out: Out,
        players: Option<i64>,
        times: &PadTimes,
        delta: f64,
    ) -> PadAct {
        let wanted = self.wanted(rules, players, times.hold, delta);
        let (empty, home) = match out {
            Out::None => {
                self.wait -= delta;
                return if wanted && self.wait <= 0.0 {
                    PadAct::Fill
                } else {
                    PadAct::Nothing
                };
            }
            Out::Gone => return PadAct::Gone,
            Out::There { empty, home } => (empty, home),
        };
        if !wanted && empty && home {
            return PadAct::LetGo;
        }
        let limit = if rules.abandon_sec <= 0.0 && !wanted {
            times.abandon
        } else {
            rules.abandon_sec
        };
        if limit <= 0.0 || !empty || home {
            self.away = 0.0;
            return PadAct::Nothing;
        }
        self.away += delta;
        if self.away >= limit {
            PadAct::LetGo
        } else {
            PadAct::Nothing
        }
    }
}

/// How broken a vehicle looks, 0 to 1: the mean of what each part and wheel has lost.
pub fn distress(lost: impl IntoIterator<Item = f64>) -> f64 {
    let (total, count) = lost
        .into_iter()
        .fold((0.0, 0_u32), |(t, n), l| (t + l, n + 1));
    if count > 0 {
        total / f64::from(count)
    } else {
        0.0
    }
}

/// How long a crash may last, and what ends it sooner.
#[derive(Clone, Copy, Debug)]
pub struct Crash {
    pub fuse: f64,
    pub min_tumble: f64,
    pub rest_speed: f64,
}

impl Crash {
    /// Whether a crash [param time] seconds old, at [param speed] after [param impacts], ends in the explosion now.
    pub fn over(&self, time: f64, impacts: i64, speed: f64) -> bool {
        time >= self.fuse || (time >= self.min_tumble && impacts > 0 && speed < self.rest_speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMES: PadTimes = PadTimes {
        hold: 10.0,
        abandon: 60.0,
    };
    const PARKED: Out = Out::There {
        empty: true,
        home: true,
    };
    const LEFT: Out = Out::There {
        empty: true,
        home: false,
    };

    #[test]
    fn a_command_never_reaches_the_physics_unbounded() {
        let out = sanitise([
            f64::INFINITY,
            f64::NAN,
            -3.0,
            -1.0,
            9.0,
            f64::INFINITY,
            -2.0,
            0.25,
        ]);
        assert_eq!(out[..3], [1.0, 0.0, 0.0]);
        assert!((out[3] - (TAU - 1.0)).abs() < 1e-12);
        assert_eq!(out[4..], [FRAC_PI_2, 0.0, -1.0, 0.25]);
        assert_eq!(sanitise(out), out);
    }

    #[test]
    fn a_pad_waits_then_fills() {
        let mut pad = PadState {
            wait: 1.0,
            ..Default::default()
        };
        let rules = PadRules::default();
        assert_eq!(
            pad.step(&rules, Out::None, None, &TIMES, 0.5),
            PadAct::Nothing
        );
        assert_eq!(pad.step(&rules, Out::None, None, &TIMES, 0.5), PadAct::Fill);
        assert_eq!(pad.step(&rules, Out::Gone, None, &TIMES, 0.5), PadAct::Gone);
    }

    #[test]
    fn the_player_count_has_to_last() {
        let mut pad = PadState::default();
        let rules = PadRules {
            low: 4,
            ..Default::default()
        };
        assert!(!pad.wanted(&rules, Some(0), 10.0, 0.5));
        assert_eq!(pad.on, None);
        assert!(pad.wanted(&rules, Some(4), 10.0, 0.5));
        for _ in 0..19 {
            assert!(pad.wanted(&rules, Some(3), 10.0, 0.5));
        }
        assert_eq!(
            pad.step(&rules, PARKED, Some(3), &TIMES, 0.5),
            PadAct::LetGo
        );
    }

    #[test]
    fn an_abandoned_vehicle_is_taken_back() {
        let rules = PadRules {
            abandon_sec: 1.0,
            ..Default::default()
        };
        let mut pad = PadState::default();
        assert_eq!(pad.step(&rules, LEFT, None, &TIMES, 0.5), PadAct::Nothing);
        assert_eq!(pad.step(&rules, PARKED, None, &TIMES, 0.5), PadAct::Nothing);
        assert_eq!(pad.away, 0.0);
        assert_eq!(pad.step(&rules, LEFT, None, &TIMES, 0.5), PadAct::Nothing);
        assert_eq!(pad.step(&rules, LEFT, None, &TIMES, 0.5), PadAct::LetGo);
        let never = PadRules::default();
        assert_eq!(pad.step(&never, LEFT, None, &TIMES, 99.0), PadAct::Nothing);
    }

    #[test]
    fn a_crash_ends_at_rest_or_at_the_fuse() {
        let crash = Crash {
            fuse: 5.0,
            min_tumble: 1.2,
            rest_speed: 3.0,
        };
        assert!(!crash.over(1.0, 1, 0.0));
        assert!(!crash.over(2.0, 0, 0.0));
        assert!(!crash.over(2.0, 1, 3.0));
        assert!(crash.over(2.0, 1, 1.0));
        assert!(crash.over(5.0, 0, 50.0));
        assert_eq!(distress([1.0, 0.5, 0.0]), 0.5);
        assert_eq!(distress([]), 0.0);
    }
}
