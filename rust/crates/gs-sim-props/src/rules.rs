//! What a prop is and the limits a game sets. No limit is fixed: 0 is "no limit" wherever a count or a mass is capped.

use gs_sim_math::Vec3;

/// What a prop does when it blows up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Explode {
    pub damage: f64,
    /// Metres.
    pub radius: f64,
    /// The speed it gives a 40 kg prop beside it, in m/s.
    pub force: f64,
}

/// One prop, as the map says it.
#[derive(Clone, Copy, Debug)]
pub struct Def {
    /// Kilograms.
    pub mass: f64,
    /// 0 is unbreakable.
    pub health: f64,
    pub explode: Option<Explode>,
    /// Fixed until damaged or blasted.
    pub frozen: bool,
    /// Half its size along its own axes, in metres.
    pub half: Vec3,
}

impl Default for Def {
    fn default() -> Self {
        Self {
            mass: 20.0,
            health: 0.0,
            explode: None,
            frozen: false,
            half: Vec3::new(0.4, 0.4, 0.4),
        }
    }
}

impl Def {
    pub(crate) fn half_width(&self) -> f64 {
        f64::from(self.half.x + self.half.z) / 2.0
    }

    pub(crate) fn half_height(&self) -> f64 {
        f64::from(self.half.y)
    }

    /// What the wind catches, in square metres.
    pub(crate) fn area(&self) -> f64 {
        4.0 * self.half_width() * self.half_height()
    }
}

/// The limits and the feel. A game sets what it wants through the binding's `configure`.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// Below this height a prop is lost.
    pub kill_y: f64,
    /// Seconds nearly still before a prop is put to sleep; 0 leaves it to the engine.
    pub sleep_after: f64,
    /// Props awake at once before the slowest are put to sleep; 0 is no limit.
    pub awake_max: usize,
    /// Only props slower than this (m/s) are put to sleep for the budget.
    pub budget_speed: f64,
    /// The heaviest prop somebody walks along at their own pace; a heavier one goes in proportion slower.
    pub push_mass: f64,
    /// Nobody walks a prop heavier than this along; 0 is no limit.
    pub push_mass_max: f64,
    pub push_scale: f64,
    /// Impulse (N s) of a shot, a point of damage.
    pub shot_push: f64,
    /// The most speed one shot gives; 0 is no limit.
    pub shot_speed_max: f64,
    /// The most speed one blast gives; 0 is no limit.
    pub blast_speed_max: f64,
    /// The part of a blast's push that goes up.
    pub blast_lift: f64,
    /// Damage of a blast to a prop, as a share of what it says.
    pub blast_damage: f64,
    /// An explosive prop with less than this share of its health left burns.
    pub ignite_share: f64,
    /// Seconds a burning prop takes to blow up.
    pub burn_time: f64,
    /// Seconds between a blast and the explosive prop it sets off.
    pub chain_min: f64,
    pub chain_max: f64,
    /// A change of speed (m/s) that starts to hurt a prop, and the damage a m/s above it; a scale of 0 is off.
    pub impact_min: f64,
    pub impact_damage: f64,
    /// How much of the real drag of the wind a prop feels; 0 is off.
    pub wind_scale: f64,
    /// The push (m/s2) that gets a resting prop going.
    pub wind_wake: f64,
    /// Seconds between two looks at whether a prop stands in the open, and looks a tick; 0 is no limit.
    pub shelter_every: f64,
    pub shelter_checks: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            kill_y: -1000.0,
            sleep_after: 0.5,
            awake_max: 0,
            budget_speed: 1.0,
            push_mass: 40.0,
            push_mass_max: 250.0,
            push_scale: 1.0,
            shot_push: 4.0,
            shot_speed_max: 4.0,
            blast_speed_max: 18.0,
            blast_lift: 0.35,
            blast_damage: 1.0,
            ignite_share: 0.6,
            burn_time: 4.0,
            chain_min: 0.06,
            chain_max: 0.35,
            impact_min: 8.0,
            impact_damage: 6.0,
            wind_scale: 1.0,
            wind_wake: 4.0,
            shelter_every: 1.0,
            shelter_checks: 8,
        }
    }
}
