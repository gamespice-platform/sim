//! The capture-the-flag tick in which nobody takes, returns, drops or scores a flag, which is nearly all of them.
//!
//! [`quiet`] says whether the tick is one; [`step`] then moves a flag the way `GSObjectiveFlag._advance` does. Any other
//! tick is the script's, with nothing written.

use gs_sim_math::{Vec3, clampf};

use crate::{Def, FlagState};

/// What a tick reads of a `GSObjectiveFlag`.
#[derive(Clone, Copy, Debug, Default)]
pub struct FlagNow {
    pub state: FlagState,
    pub at: Vec3,
    /// The carrier's place among the people. `None` for one who is not there.
    pub carrier: Option<usize>,
    pub carrier_team: i64,
    pub last_fraction: f64,
    pub return_left: i64,
    pub pickup_delay_left: i64,
}

/// A player as the flags see them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stander {
    pub at: Vec3,
    pub team: i64,
    pub alive: bool,
}

/// Whether the flags from `from` on advance without the script. A touch is asked only of a whole tick (`from` 0); one that
/// the script might still refuse (a lock, a gate, the dropper's delay) counts as a touch.
pub fn quiet(defs: &[Def], flags: &[FlagNow], from: usize, people: &[Stander]) -> bool {
    let carried = |f: &FlagNow| f.state == FlagState::Carried;
    for (def, flag) in defs.iter().zip(flags).skip(from) {
        match flag.state {
            FlagState::Carried if !flag.carrier.is_some_and(|c| people[c].alive) => return false,
            FlagState::Dropped if flag.return_left <= 1 => return false,
            _ => {}
        }
        if from == 0 && !carried(flag) && touched(def, flag, flags, people) {
            return false;
        }
    }
    !flags
        .iter()
        .enumerate()
        .any(|(i, f)| carried(f) && scores(defs, flags, i, people))
}

fn touched(def: &Def, flag: &FlagNow, flags: &[FlagNow], people: &[Stander]) -> bool {
    let own_counts = flag.state == FlagState::Dropped && def.flag_touch_returns;
    people.iter().enumerate().any(|(i, p)| {
        let far = f64::from(p.at.distance_to(flag.at));
        p.alive
            && p.team > 0
            && (p.team != def.initial_team || own_counts)
            // The script skips who is farther: a position that is no number is not.
            && (far <= def.flag_touch_radius || far.is_nan())
            && !flags
                .iter()
                .any(|f| f.state == FlagState::Carried && f.carrier == Some(i))
    })
}

/// `GSObjectiveManager._check_flag_captures` for the carried flag at `i`.
fn scores(defs: &[Def], flags: &[FlagNow], i: usize, people: &[Stander]) -> bool {
    let (def, team) = (&defs[i], flags[i].carrier_team);
    let Some(carrier) = flags[i].carrier.map(|c| &people[c]) else {
        return true;
    };
    let area = if def.flag_capture_at_own_stand {
        defs.iter()
            .find(|d| d.initial_team == team)
            .and_then(|d| d.area)
    } else {
        def.flag_capture_area.or(def.area)
    };
    area.is_some_and(|a| a.contains(carrier.at))
        && !(def.flag_requires_own_at_home
            && defs
                .iter()
                .zip(flags)
                .enumerate()
                .any(|(j, (d, f))| j != i && d.initial_team == team && f.state != FlagState::Home))
}

/// One flag's tick. True when its progress is to be told.
pub fn step(def: &Def, flag: &mut FlagNow, people: &[Stander]) -> bool {
    match flag.state {
        FlagState::Home => false,
        FlagState::Dropped => {
            flag.pickup_delay_left = (flag.pickup_delay_left - 1).max(0);
            flag.return_left -= 1;
            false
        }
        FlagState::Carried => {
            let Some(c) = flag.carrier else { return false };
            flag.at = people[c].at;
            let now = fraction(def, flag.at);
            if (now - flag.last_fraction).abs() < 0.005 {
                return false;
            }
            flag.last_fraction = now;
            true
        }
    }
}

/// `GSObjectiveFlag.progress` of a carried flag.
fn fraction(def: &Def, at: Vec3) -> f64 {
    let Some(target) = def.flag_capture_area.or(def.area) else {
        return 0.0;
    };
    let home = def.area.map_or_else(Vec3::default, |a| a.centre);
    let total = f64::from(home.distance_to(target.centre));
    if total <= 0.0 {
        return 0.0;
    }
    clampf(
        1.0 - f64::from(at.distance_to(target.centre)) / total,
        0.0,
        1.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Area, Kind, Shape};

    fn sphere(x: f32, radius: f64) -> Option<Area> {
        Some(Area {
            shape: Shape::Sphere,
            centre: Vec3::new(x, 0.0, 0.0),
            radius,
            half_height: 0.0,
            half_extents: Vec3::default(),
        })
    }

    fn defs() -> [Def; 2] {
        [(1, 0.0, 100.0), (2, 100.0, 0.0)].map(|(team, home, goal)| Def {
            kind: Kind::Flag,
            area: sphere(home, 2.0),
            flag_capture_area: sphere(goal, 2.0),
            initial_team: team,
            flag_touch_radius: 1.5,
            flag_touch_returns: true,
            flag_requires_own_at_home: true,
            ..Def::default()
        })
    }

    fn flags() -> [FlagNow; 2] {
        [0.0, 100.0].map(|x| FlagNow {
            at: Vec3::new(x, 0.0, 0.0),
            last_fraction: -1.0,
            ..FlagNow::default()
        })
    }

    fn at(x: f32, team: i64) -> Stander {
        Stander {
            at: Vec3::new(x, 0.0, 0.0),
            team,
            alive: true,
        }
    }

    #[test]
    fn only_a_touch_that_counts_is_the_scripts() {
        let (d, mut f) = (defs(), flags());
        assert!(quiet(&d, &f, 0, &[at(0.0, 1), at(50.0, 2)]));
        assert!(!quiet(&d, &f, 0, &[at(1.0, 2)]));
        assert!(!quiet(&d, &f, 0, &[at(f32::NAN, 2)]));
        assert!(quiet(&d, &f, 0, &[at(1.0, 0)]));
        assert!(quiet(&d, &f, 1, &[at(1.0, 2)]));
        let dead = Stander {
            alive: false,
            ..at(1.0, 2)
        };
        assert!(quiet(&d, &f, 0, &[dead]));
        f[0].state = FlagState::Dropped;
        f[0].return_left = 9;
        assert!(!quiet(&d, &f, 0, &[at(1.0, 1)]));
        assert!(quiet(&d, &f, 0, &[at(3.0, 1)]));
        f[0].return_left = 1;
        assert!(!quiet(&d, &f, 0, &[]));
    }

    #[test]
    fn a_carrier_takes_no_second_flag_and_scores_with_theirs_at_home() {
        let (d, mut f) = (defs(), flags());
        f[0].state = FlagState::Carried;
        f[0].carrier = Some(0);
        f[0].carrier_team = 2;
        assert!(quiet(&d, &f, 0, &[at(50.0, 2)]));
        assert!(!quiet(&d, &f, 0, &[at(99.0, 2)]));
        assert!(!quiet(&d, &f, 2, &[at(99.0, 2)]));
        f[1].state = FlagState::Dropped;
        f[1].return_left = 9;
        f[1].at = Vec3::new(50.0, 0.0, 0.0);
        assert!(quiet(&d, &f, 0, &[at(99.0, 2)]));
        assert!(quiet(&d, &f, 0, &[at(50.0, 2)]));
        f[0].carrier = None;
        assert!(!quiet(&d, &f, 0, &[at(50.0, 2)]));
    }

    #[test]
    fn a_step_follows_the_carrier_and_counts_a_dropped_flag_down() {
        let (d, mut f) = (defs(), flags());
        f[0].state = FlagState::Carried;
        f[0].carrier = Some(0);
        assert!(step(&d[0], &mut f[0], &[at(25.0, 2)]));
        assert_eq!((f[0].at.x, f[0].last_fraction), (25.0, 0.25));
        assert!(!step(&d[0], &mut f[0], &[at(25.4, 2)]));
        assert_eq!(f[0].last_fraction, 0.25);
        f[1].state = FlagState::Dropped;
        f[1].return_left = 5;
        assert!(!step(&d[1], &mut f[1], &[]));
        assert_eq!((f[1].return_left, f[1].pickup_delay_left), (4, 0));
    }
}
