//! Feet that stand still while a body walks: gs-player-char's `GSFootPlant`, in its order and precision (vectors `f32`,
//! script floats `f64`). One per body; the caller bends each leg to the target it gives.

use gs_sim_math::{Vec3, clampf, fposmod, lerp_f32, maxf};

use crate::smoothstep;

/// `GSFootPlant`: over a gait phase each foot is held to a world point for its stance and swings to where it lands next.
#[derive(Clone, Debug)]
pub struct FootPlant {
    /// Share of a cycle each foot stands on the ground.
    pub duty: f64,
    /// Highest a swinging foot rises over the line from lift-off to landing, metres.
    pub lift: f64,
    /// Share of a swing at each end with no travel.
    pub settle: f64,
    /// The phase at which each foot lands.
    pub touchdown: Vec<f64>,
    /// A foot further than this from where it should be is planted again.
    pub reach: f64,
    planted: Vec<bool>,
    /// Where each foot stands or stood; `None` is the script's `Vector3.INF`.
    at: Vec<Option<Vec3>>,
}

impl Default for FootPlant {
    fn default() -> Self {
        Self {
            duty: 0.6,
            lift: 0.16,
            settle: 0.15,
            touchdown: vec![0.0, 0.5],
            reach: 0.6,
            planted: Vec::new(),
            at: Vec::new(),
        }
    }
}

impl FootPlant {
    /// Forgets every plant.
    pub fn reset(&mut self) {
        self.planted.clear();
        self.at.clear();
    }

    /// Whether foot `i` was on the ground at the last [`Self::step`].
    pub fn is_planted(&self, i: usize) -> bool {
        self.planted.get(i).copied().unwrap_or(false)
    }

    /// World targets for each foot at gait `phase`, over `home` in place: in, each foot's neutral ground point under the
    /// body; out, where the foot goes. `cycle` is the seconds one gait cycle takes.
    pub fn step(&mut self, phase: f64, home: &mut [Vec3], velocity: Vec3, cycle: f64) {
        let stride = Vec3::new(velocity.x, 0.0, velocity.z).scale(maxf(cycle, 0.0));
        if self.planted.len() != home.len() {
            // The script's resize keeps no plant: it refills every foot.
            self.reset();
            self.planted.resize(home.len(), false);
            self.at.resize(home.len(), None);
        }
        for (i, foot) in home.iter_mut().enumerate() {
            let lands = self.touchdown.get(i).copied().unwrap_or(0.0);
            let p = fposmod(phase - lands, 1.0);
            let stance_at = *foot + stride.scale(self.duty * 0.5 - p);
            let stood = self.at[i]
                .filter(|at| f64::from(at.distance_to(stance_at)) <= self.reach)
                .unwrap_or(stance_at);
            if p < self.duty {
                // A foot that swung is planted afresh.
                let at = if self.planted[i] { stood } else { stance_at };
                self.at[i] = Some(at);
                self.planted[i] = true;
                *foot = at;
                continue;
            }
            self.at[i] = Some(stood);
            self.planted[i] = false;
            let s = (p - self.duty) / maxf(1.0 - self.duty, 0.001);
            let land = *foot + stride.scale(1.0 - p + self.duty * 0.5);
            let travel = (s - self.settle) / maxf(1.0 - 2.0 * self.settle, 0.001);
            let along = smoothstep(0.0, 1.0, clampf(travel, 0.0, 1.0)) as f32;
            let y = lerp_f32(stood.y, land.y, along);
            let rise = self.lift * (std::f64::consts::PI * s).sin();
            *foot = Vec3::new(
                lerp_f32(stood.x, land.x, along),
                (f64::from(y) + rise) as f32,
                lerp_f32(stood.z, land.z, along),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOMES: [Vec3; 2] = [Vec3::new(-0.1, 0.0, 0.0), Vec3::new(0.1, 0.0, 0.0)];

    #[test]
    fn a_planted_foot_stands_still_while_the_body_moves() {
        let mut plant = FootPlant::default();
        let speed = Vec3::new(0.0, 0.0, 1.0);
        let mut first = HOMES;
        plant.step(0.1, &mut first, speed, 1.0);
        assert!(plant.is_planted(0));
        let mut next = HOMES.map(|h| h + speed.scale(0.1));
        plant.step(0.2, &mut next, speed, 1.0);
        assert_eq!(first[0], next[0]);
    }

    #[test]
    fn a_swinging_foot_is_off_the_floor_and_lands_ahead() {
        let mut plant = FootPlant::default();
        let mut feet = HOMES;
        plant.step(0.8, &mut feet, Vec3::new(0.0, 0.0, 1.0), 1.0);
        assert!(!plant.is_planted(0));
        assert!(feet[0].y > 0.1);
        assert!(plant.is_planted(1));
    }

    #[test]
    fn a_body_moved_away_plants_its_feet_under_it() {
        let mut plant = FootPlant::default();
        let mut feet = HOMES;
        plant.step(0.1, &mut feet, Vec3::default(), 1.0);
        let far = Vec3::new(5.0, 0.0, 0.0);
        let mut moved = HOMES.map(|h| h + far);
        plant.step(0.1, &mut moved, Vec3::default(), 1.0);
        assert_eq!(moved[0], HOMES[0] + far);
        plant.reset();
        assert!(!plant.is_planted(0));
    }
}
