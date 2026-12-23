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

#[cfg(test)]
mod tests {
    use super::*;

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
