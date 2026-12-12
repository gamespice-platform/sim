//! A self-paced server child's process settings on Windows: power throttling (EcoQoS) off, a raised timer resolution and a
//! priority floor, applied once at boot.
//!
//! Windows 11 may run a hidden child with no window at a low quality of service: slower cores, coarse timers and
//! `Sleep` waking late, so a loop with a cheap tick still falls behind real time. [`apply`] opts the process out of
//! both throttles (execution speed and ignored timer resolution), holds a timer resolution and raises a priority class
//! that is below the floor (it never lowers one). Every other system has none of these settings: a no-op there.
//!
//! The decision is pure ([`plan`], [`raise_to`], [`Applied::line`]) so `cargo test` covers it on any host; only the
//! Win32 calls are Windows-only.

use crate::Resolution;

/// A Windows process priority class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Idle,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
    Realtime,
}

impl Priority {
    /// Its `SetPriorityClass` value.
    pub const fn win32(self) -> u32 {
        match self {
            Priority::Idle => 0x0040,
            Priority::BelowNormal => 0x4000,
            Priority::Normal => 0x0020,
            Priority::AboveNormal => 0x8000,
            Priority::High => 0x0080,
            Priority::Realtime => 0x0100,
        }
    }

    /// The class of a `GetPriorityClass` value; None for 0 (the call failed) or an unknown value.
    pub fn from_win32(v: u32) -> Option<Priority> {
        [
            Priority::Idle,
            Priority::BelowNormal,
            Priority::Normal,
            Priority::AboveNormal,
            Priority::High,
            Priority::Realtime,
        ]
        .into_iter()
        .find(|p| p.win32() == v)
    }

    const fn rank(self) -> u8 {
        match self {
            Priority::Idle => 0,
            Priority::BelowNormal => 1,
            Priority::Normal => 2,
            Priority::AboveNormal => 3,
            Priority::High => 4,
            Priority::Realtime => 5,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Priority::Idle => "idle",
            Priority::BelowNormal => "below normal",
            Priority::Normal => "normal",
            Priority::AboveNormal => "above normal",
            Priority::High => "high",
            Priority::Realtime => "realtime",
        }
    }
}

/// What a mode asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Opt out of power throttling: execution speed (EcoQoS) and ignored timer resolution.
    pub throttling_off: bool,
    /// The timer resolution to hold in ms, 0 for none.
    pub resolution_ms: u32,
    /// The lowest priority class to run at, None to leave it.
    pub priority_floor: Option<Priority>,
}

impl Plan {
    /// Mode 0: nothing is touched (the old path).
    pub const NONE: Plan = Plan {
        throttling_off: false,
        resolution_ms: 0,
        priority_floor: None,
    };
}

/// The plan for the caller's mode (its cvar): 0 or less = nothing (the old path); 1 = power throttling off, a 1 ms timer
/// and at least normal priority; 2 or more = the same with at least above-normal priority.
pub fn plan(mode: i64) -> Plan {
    match mode {
        i64::MIN..=0 => Plan::NONE,
        1 => Plan {
            throttling_off: true,
            resolution_ms: 1,
            priority_floor: Some(Priority::Normal),
        },
        _ => Plan {
            throttling_off: true,
            resolution_ms: 1,
            priority_floor: Some(Priority::AboveNormal),
        },
    }
}

/// The class to set: the floor when the current class is below it or unknown, else None (never lowers a class, so a
/// high or realtime class set by someone else stays).
pub fn raise_to(current: Option<Priority>, floor: Option<Priority>) -> Option<Priority> {
    let floor = floor?;
    match current {
        Some(c) if c.rank() >= floor.rank() => None,
        _ => Some(floor),
    }
}

/// One setting's outcome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// The plan did not ask for it, or the system has no such setting.
    #[default]
    NotAsked,
    Done,
    /// The system refused it (an older Windows lacks the power throttling class).
    Refused,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Step::NotAsked => "not asked",
            Step::Done => "done",
            Step::Refused => "refused",
        }
    }
}

/// What [`apply`] set, for the caller's log line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub mode: i64,
    /// Whether this is Windows, the only system with these settings.
    pub windows: bool,
    pub throttling: Step,
    pub resolution: Step,
    /// The resolution held in ms, 0 when none.
    pub resolution_ms: u32,
    pub priority: Step,
    pub priority_before: Option<Priority>,
    pub priority_after: Option<Priority>,
}

impl Applied {
    /// One line for a log, e.g. "process qos 2: power throttling off, timer 1 ms, priority normal -> above normal".
    pub fn line(&self) -> String {
        if plan(self.mode) == Plan::NONE {
            return format!("process qos {}: off (old path)", self.mode);
        }
        if !self.windows {
            return format!("process qos {}: nothing to set (not Windows)", self.mode);
        }
        let mut parts: Vec<String> = Vec::new();
        match self.throttling {
            Step::Done => parts.push("power throttling off".into()),
            Step::Refused => parts.push("power throttling opt-out refused".into()),
            Step::NotAsked => {}
        }
        match self.resolution {
            Step::Done => parts.push(format!("timer {} ms", self.resolution_ms)),
            Step::Refused => parts.push("timer resolution refused".into()),
            Step::NotAsked => {}
        }
        let name = |p: Option<Priority>| p.map_or("unknown", Priority::name);
        match self.priority {
            Step::Done => parts.push(format!(
                "priority {} -> {}",
                name(self.priority_before),
                name(self.priority_after)
            )),
            Step::Refused => parts.push(format!(
                "priority {} (raise refused)",
                name(self.priority_before)
            )),
            Step::NotAsked => parts.push(format!("priority {} kept", name(self.priority_before))),
        }
        format!("process qos {}: {}", self.mode, parts.join(", "))
    }
}

/// Applies [`plan`]`(mode)` to this process. The returned guard holds the timer resolution: keep it for the process'
/// life. On every system but Windows nothing is set and the guard is None.
pub fn apply(mode: i64) -> (Applied, Option<Resolution>) {
    let p = plan(mode);
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut a = Applied {
        mode,
        windows: cfg!(windows),
        ..Applied::default()
    };
    if p == Plan::NONE {
        return (a, None);
    }
    #[cfg(windows)]
    {
        if p.throttling_off {
            a.throttling = if crate::win::power_throttling_off() {
                Step::Done
            } else {
                Step::Refused
            };
        }
        let mut guard = None;
        if p.resolution_ms > 0 {
            if crate::win::begin_period(p.resolution_ms) {
                guard = Some(Resolution {
                    ms: p.resolution_ms,
                });
                a.resolution = Step::Done;
                a.resolution_ms = p.resolution_ms;
            } else {
                a.resolution = Step::Refused;
            }
        }
        a.priority_before = Priority::from_win32(crate::win::priority_class());
        a.priority_after = a.priority_before;
        if let Some(t) = raise_to(a.priority_before, p.priority_floor) {
            if crate::win::set_priority_class(t.win32()) {
                a.priority = Step::Done;
                a.priority_after = Some(t);
            } else {
                a.priority = Step::Refused;
            }
        }
        (a, guard)
    }
    #[cfg(not(windows))]
    {
        (a, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_zero_or_less_touches_nothing() {
        assert_eq!(plan(0), Plan::NONE);
        assert_eq!(plan(-3), Plan::NONE);
    }

    #[test]
    fn mode_one_floors_at_normal_mode_two_at_above_normal() {
        let one = plan(1);
        assert!(one.throttling_off);
        assert_eq!(one.resolution_ms, 1);
        assert_eq!(one.priority_floor, Some(Priority::Normal));
        let two = plan(2);
        assert!(two.throttling_off);
        assert_eq!(two.resolution_ms, 1);
        assert_eq!(two.priority_floor, Some(Priority::AboveNormal));
        assert_eq!(plan(9), two);
    }

    #[test]
    fn priority_is_only_ever_raised() {
        let an = Some(Priority::AboveNormal);
        assert_eq!(raise_to(Some(Priority::Idle), an), an);
        assert_eq!(raise_to(Some(Priority::BelowNormal), an), an);
        assert_eq!(raise_to(Some(Priority::Normal), an), an);
        assert_eq!(raise_to(Some(Priority::AboveNormal), an), None);
        assert_eq!(raise_to(Some(Priority::High), an), None);
        assert_eq!(
            raise_to(Some(Priority::Realtime), Some(Priority::Normal)),
            None
        );
        assert_eq!(
            raise_to(Some(Priority::BelowNormal), Some(Priority::Normal)),
            Some(Priority::Normal)
        );
        assert_eq!(raise_to(None, an), an, "an unknown class gets the floor");
        assert_eq!(
            raise_to(Some(Priority::Idle), None),
            None,
            "no floor, no change"
        );
    }

    #[test]
    fn win32_values_round_trip() {
        for p in [
            Priority::Idle,
            Priority::BelowNormal,
            Priority::Normal,
            Priority::AboveNormal,
            Priority::High,
            Priority::Realtime,
        ] {
            assert_eq!(Priority::from_win32(p.win32()), Some(p));
        }
        assert_eq!(Priority::from_win32(0), None);
        assert_eq!(Priority::from_win32(0x8000), Some(Priority::AboveNormal));
    }

    #[test]
    fn line_names_what_was_set() {
        let a = Applied {
            mode: 2,
            windows: true,
            throttling: Step::Done,
            resolution: Step::Done,
            resolution_ms: 1,
            priority: Step::Done,
            priority_before: Some(Priority::Normal),
            priority_after: Some(Priority::AboveNormal),
        };
        assert_eq!(
            a.line(),
            "process qos 2: power throttling off, timer 1 ms, priority normal -> above normal"
        );
        let kept = Applied {
            throttling: Step::Refused,
            resolution: Step::Refused,
            resolution_ms: 0,
            priority: Step::NotAsked,
            priority_before: Some(Priority::High),
            priority_after: Some(Priority::High),
            ..a
        };
        assert_eq!(
            kept.line(),
            "process qos 2: power throttling opt-out refused, timer resolution refused, priority high kept"
        );
        assert_eq!(
            Applied { mode: 0, ..a }.line(),
            "process qos 0: off (old path)"
        );
        assert_eq!(
            Applied {
                windows: false,
                ..a
            }
            .line(),
            "process qos 2: nothing to set (not Windows)"
        );
    }

    #[test]
    fn apply_is_a_no_op_off_windows_and_in_mode_zero() {
        let (a, guard) = apply(0);
        assert_eq!(a.throttling, Step::NotAsked);
        assert_eq!(a.priority, Step::NotAsked);
        assert!(guard.is_none());
        if !cfg!(windows) {
            let (a, guard) = apply(2);
            assert!(!a.windows);
            assert_eq!(
                a,
                Applied {
                    mode: 2,
                    ..Applied::default()
                }
            );
            assert!(guard.is_none());
            assert_eq!(a.line(), "process qos 2: nothing to set (not Windows)");
        }
    }
}
