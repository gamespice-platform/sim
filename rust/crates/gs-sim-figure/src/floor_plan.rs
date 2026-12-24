//! What a person's feet do on the floor this step: `GSHumanoidFigure._floor_plan` and `_drop_flight` over plain values.
//! All of it is `f64`, as the script's floats are.

use crate::secondary::move_toward;
use gs_sim_math::clampf;

/// Metres a second, and the most, a running body is lowered through its clip's flight, at 1.8 m
/// (`RUN_FLIGHT_DROP_MPS`, `RUN_FLIGHT_DROP_MAX_M`).
const DROP_MPS: f64 = 3.0;
const DROP_MAX: f64 = 0.04;

/// The feet's hold in a plan's low two bits, and the feet on the floor in the third.
pub const HOLD: u8 = 1;
pub const STEP_OFF: u8 = 2;
pub const LET_GO: u8 = 3;
pub const GROUNDED: u8 = 4;

/// One figure's step.
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    pub delta: f64,
    /// Seen, and standing on a floor.
    pub grounded: bool,
    /// Its state and clip are a stride's.
    pub stride: bool,
    pub in_tree: bool,
    pub on_floor_before: bool,
    /// The feet are following through a landing.
    pub landing: bool,
    pub height: f64,
    /// `foot_hold_reach`, `foot_land_plant`, `foot_step_off`, `run_flight_floor_m`.
    pub reach: f64,
    pub land_plant: f64,
    pub step_off: f64,
    pub flight_floor: f64,
}

impl Stand {
    /// Whether the body comes down out of the air on this step, so its feet are planted where they are.
    pub fn lands(&self) -> bool {
        self.delta > 0.0
            && self.grounded
            && !self.on_floor_before
            && self.land_plant > 0.0
            && self.reach > 0.0
            && !self.stride
            && self.in_tree
    }

    /// The plan's bits, and whether the landing goes on. `landing` has [`Stand::lands`] in it already, and `holding`
    /// is the legs' own answer after it.
    pub fn plan(&self, holding: bool) -> (u8, bool) {
        let feet = if self.grounded { GROUNDED } else { 0 };
        if self.delta <= 0.0 {
            return (feet, self.landing);
        }
        let held = self.grounded && self.reach > 0.0 && self.in_tree;
        if held && self.stride {
            return (feet | HOLD, false);
        }
        if held && self.off_rate() > 0.0 && holding {
            return (feet | STEP_OFF, self.landing);
        }
        (feet | LET_GO, false)
    }

    /// How long a foot takes to step off, by what let it go.
    pub fn off_rate(&self) -> f64 {
        if self.landing {
            self.land_plant
        } else {
            self.step_off
        }
    }

    /// How far the body is drawn lowered after this step, from `drop`, with its lower ankle `gap` over the floor.
    pub fn drop(&self, gap: f64, drop: f64) -> f64 {
        if self.delta <= 0.0 {
            return drop;
        }
        let size = self.height / 1.8;
        let wanted = if self.grounded && gap.is_finite() {
            clampf(gap - self.flight_floor * size, 0.0, DROP_MAX * size)
        } else {
            0.0
        };
        move_toward(drop, wanted, DROP_MPS * size * self.delta)
    }
}

/// How many values a figure's planned lower takes, and how many of them change from step to step ([`Limits::row`]).
pub const PLAN_ROW: usize = 30;
pub const TOLD_ROW: usize = 7;

/// What a figure's planned lower takes that only a setting changes, told once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
    pub height: f64,
    pub flight_floor: f64,
    pub reach: f64,
    pub settle: f64,
    pub step_lift: f64,
    pub land_plant: f64,
    pub step_off: f64,
    pub hold_height: f64,
    pub release: f64,
    pub follows_feet: bool,
}

impl Limits {
    /// How many values [`Limits::from_values`] reads.
    pub const VALUES: usize = 10;

    pub fn from_values(v: &[f64; Self::VALUES]) -> Self {
        Self {
            height: v[0],
            flight_floor: v[1],
            reach: v[2],
            settle: v[3],
            step_lift: v[4],
            land_plant: v[5],
            step_off: v[6],
            hold_height: v[7],
            release: v[8],
            follows_feet: v[9] > 0.0,
        }
    }

    /// The planned lower's thirty values for a body off the walls, out of the seven a step tells: bits, delta, the
    /// lift, the lift before it, the drop, and the turn rates of legs and arms. The bits are the plan's own six (1 to
    /// 32), then 64 seen and 128 the legs drawn as posed.
    pub fn row(&self, told: &[f64; TOLD_ROW]) -> [f64; PLAN_ROW] {
        let bits = told[0] as u32;
        let on = |bit: u32| bits & bit != 0;
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        let mut row = [0.0; PLAN_ROW];
        row[1] = told[5];
        row[2] = told[1];
        row[5] = self.hold_height;
        row[8] = self.release;
        row[9] = told[2];
        row[10] = told[6];
        row[11] = flag(on(128));
        row[12] = flag(on(64) && self.follows_feet);
        // No wall: a plane and a way up that are whole, for a weight of 0.
        row[14] = 1.0;
        row[18] = 1.0;
        row[20] = f64::from(bits & 63);
        row[21] = told[3];
        row[22] = self.height;
        row[23] = self.flight_floor;
        row[24] = told[4];
        row[25] = self.reach;
        row[26] = self.settle;
        row[27] = self.step_lift;
        row[28] = self.land_plant;
        row[29] = self.step_off;
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_told_row_is_the_planned_row() {
        let limits = Limits::from_values(&[1.8, 0.08, 0.15, 0.5, 0.16, 0.3, 0.31, 0.05, 0.1, 1.0]);
        let row = limits.row(&[97.0, 0.016, 0.2, 0.1, 0.03, 12.0, 22.0]);
        assert_eq!(row[..5], [0.0, 12.0, 0.016, 0.0, 0.0]);
        assert_eq!(row[5..13], [0.05, 0.0, 0.0, 0.1, 0.2, 22.0, 0.0, 1.0]);
        assert_eq!(
            row[20..],
            [33.0, 0.1, 1.8, 0.08, 0.03, 0.15, 0.5, 0.16, 0.3, 0.31]
        );
        // The legs drawn as posed; unseen feet follow nothing.
        let row = limits.row(&[128.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0]);
        assert_eq!((row[10], row[11], row[12]), (-1.0, 1.0, 0.0));
    }

    fn stand() -> Stand {
        Stand {
            delta: 1.0 / 60.0,
            grounded: true,
            stride: false,
            in_tree: true,
            on_floor_before: true,
            landing: false,
            height: 1.8,
            reach: 0.15,
            land_plant: 0.3,
            step_off: 0.3,
            flight_floor: 0.08,
        }
    }

    #[test]
    fn a_stride_holds_the_feet_and_ends_a_landing() {
        let s = Stand {
            stride: true,
            landing: true,
            ..stand()
        };
        assert_eq!(s.plan(true), (GROUNDED | HOLD, false));
    }

    #[test]
    fn a_landing_steps_off_only_while_the_feet_hold() {
        let mut s = Stand {
            on_floor_before: false,
            step_off: 0.0,
            ..stand()
        };
        assert!(s.lands());
        assert_eq!(s.plan(true), (GROUNDED | LET_GO, false));
        s.landing = true;
        assert_eq!(s.plan(true), (GROUNDED | STEP_OFF, true));
        assert_eq!(s.plan(false), (GROUNDED | LET_GO, false));
        s.stride = true;
        assert!(!s.lands());
    }

    #[test]
    fn no_time_decides_nothing_but_the_floor() {
        let s = Stand {
            delta: 0.0,
            on_floor_before: false,
            landing: true,
            ..stand()
        };
        assert!(!s.lands());
        assert_eq!(s.plan(true), (GROUNDED, true));
        assert_eq!(s.drop(1.0, 0.02), 0.02);
    }

    #[test]
    fn a_flight_lowers_the_body_by_its_cap_and_back() {
        let s = stand();
        let mut drop = 0.0;
        for _ in 0..10 {
            drop = s.drop(0.5, drop);
        }
        assert_eq!(drop, DROP_MAX);
        assert_eq!(s.drop(f64::INFINITY, 0.01), 0.0);
        let air = Stand {
            grounded: false,
            ..s
        };
        assert_eq!(air.plan(true), (LET_GO, false));
        assert_eq!(air.drop(0.5, 0.01), 0.0);
    }
}
