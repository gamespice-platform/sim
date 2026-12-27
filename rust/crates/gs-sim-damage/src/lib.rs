//! What a hit costs, from the amount a weapon authored to the health a victim lost.
//!
//! [`Resolver::resolve`] is `GSDamageResolver.resolve`, [`Vitals::apply`] is `GSHealth.apply` and [`splash_at`] and
//! [`blast_at`] are the two falloffs of an explosion. Every step runs in the script's order and in f64, so the numbers
//! are the script's numbers.
//!
//! A game's own rule on top of these (`adjust` on the script resolver) has no place here: it is a script callable, so
//! a caller that has one must resolve in script or offer the damage to it between [`Resolver::before_adjust`] and
//! [`Resolver::after_adjust`].

mod damage;
mod groups;
mod resolve;
pub mod sever;
mod vitals;

pub use damage::{Damage, Refused};
pub use groups::{Group, GroupScales, Side, coarse, side_of};
pub use resolve::{DamageType, Immunity, Resolver, Rules, Sides};
pub use vitals::Vitals;

/// `is_equal_approx` over two floats, as the engine has it.
#[must_use]
pub fn is_equal_approx(a: f64, b: f64) -> bool {
    const EPSILON: f64 = 0.00001;
    #[allow(clippy::float_cmp)]
    if a == b {
        return true;
    }
    let tolerance = (EPSILON * a.abs()).max(EPSILON);
    (a - b).abs() < tolerance
}

/// What a weapon's splash does `distance` away from its centre (`GSShot.splash_at`).
#[must_use]
pub fn splash_at(damage: f64, radius: f64, distance: f64) -> f64 {
    if radius <= 0.0 || damage <= 0.0 || distance >= radius {
        return 0.0;
    }
    damage * (1.0 - distance / radius)
}

/// What a blast does `distance` away from its centre (`GSCombatManager.explode`).
#[must_use]
pub fn blast_at(amount: f64, radius: f64, distance: f64) -> f64 {
    amount * (1.0 - (distance / radius.max(0.001)).clamp(0.0, 1.0))
}
