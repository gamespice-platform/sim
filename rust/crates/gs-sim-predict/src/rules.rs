//! `GSNetVar.matches` for the types a predicted property usually has.

use std::f64::consts::{PI, TAU};

/// A value as the rule reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seen<'a> {
    Bool(bool),
    Int(i64),
    Float(f64),
    Vec3([f32; 3]),
    Floats(&'a [f32]),
}

impl Seen<'_> {
    fn number(self) -> Option<f64> {
        match self {
            Seen::Float(v) => Some(v),
            Seen::Int(v) => Some(v as f64),
            _ => None,
        }
    }
}

/// How one declaration compares. `slack` is the script's `maxf(epsilon, quantum() * 1.5)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rule {
    Bool,
    /// Within `int(epsilon)`.
    Int(i64),
    /// A whole float: within epsilon, or a relative 1e-5.
    Float(f64),
    /// A quantised float: the prediction clamped to the range first.
    Ranged {
        slack: f64,
        lo: f64,
        hi: f64,
    },
    Vec3 {
        slack: f64,
        lo: f64,
        hi: f64,
    },
    /// Degrees, wrapped.
    Angle(f64),
    /// Exactly this many floats; any other prediction arrives as an empty array.
    Floats(usize),
    /// `GSNetVar.matches` itself decides.
    Script,
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

fn clamp32(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

fn max(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

/// The engine's `angle_difference`.
fn angle_difference(from: f64, to: f64) -> f64 {
    let difference = (to - from) % TAU;
    (2.0 * difference) % TAU - difference
}

fn deg_to_rad(v: f64) -> f64 {
    v * (PI / 180.0)
}

impl Rule {
    /// Whether `predicted` is what `received` says. None: ask the script (its rule, or a value of another type).
    pub fn matches(&self, predicted: Seen, received: Seen) -> Option<bool> {
        match *self {
            Rule::Script => None,
            Rule::Bool => match (predicted, received) {
                (Seen::Bool(a), Seen::Bool(b)) => Some(a == b),
                _ => None,
            },
            Rule::Int(within) => match (predicted, received) {
                (Seen::Int(a), Seen::Int(b)) => Some(a.wrapping_sub(b).wrapping_abs() <= within),
                _ => None,
            },
            Rule::Float(epsilon) => {
                let (a, b) = (predicted.number()?, received.number()?);
                Some((a - b).abs() <= max(epsilon, 1e-5 * max(1.0, b.abs())))
            }
            Rule::Ranged { slack, lo, hi } => {
                let (a, b) = (predicted.number()?, received.number()?);
                Some((clamp(a, lo, hi) - b).abs() <= slack)
            }
            Rule::Vec3 { slack, lo, hi } => match (predicted, received) {
                (Seen::Vec3(a), Seen::Vec3(b)) => {
                    let (lo, hi) = (lo as f32, hi as f32);
                    let d = |i: usize| f64::from((clamp32(a[i], lo, hi) - b[i]).abs());
                    Some(max(d(0), max(d(1), d(2))) <= slack)
                }
                _ => None,
            },
            Rule::Angle(slack) => {
                let (a, b) = (predicted.number()?, received.number()?);
                Some(angle_difference(deg_to_rad(a), deg_to_rad(b)).abs() <= deg_to_rad(slack))
            }
            Rule::Floats(length) => match (predicted, received) {
                (Seen::Floats(a), Seen::Floats(b)) => Some(if a.len() == length {
                    a == b
                } else {
                    b.is_empty()
                }),
                _ => None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_values() {
        assert_eq!(
            Rule::Bool.matches(Seen::Bool(true), Seen::Bool(false)),
            Some(false)
        );
        assert_eq!(Rule::Int(1).matches(Seen::Int(5), Seen::Int(6)), Some(true));
        assert_eq!(
            Rule::Int(0).matches(Seen::Int(5), Seen::Int(6)),
            Some(false)
        );
        assert_eq!(Rule::Int(0).matches(Seen::Float(5.0), Seen::Int(5)), None);
        assert_eq!(Rule::Script.matches(Seen::Int(5), Seen::Int(5)), None);
    }

    #[test]
    fn a_whole_float_has_relative_room() {
        let rule = Rule::Float(0.0);
        assert_eq!(
            rule.matches(Seen::Float(100_000.5), Seen::Float(100_000.0)),
            Some(true)
        );
        assert_eq!(
            rule.matches(Seen::Float(0.5), Seen::Float(0.0)),
            Some(false)
        );
        assert_eq!(rule.matches(Seen::Int(2), Seen::Float(2.0)), Some(true));
    }

    #[test]
    fn a_range_clamps_only_the_prediction() {
        let rule = Rule::Ranged {
            slack: 0.01,
            lo: 0.0,
            hi: 1.0,
        };
        assert_eq!(rule.matches(Seen::Float(7.0), Seen::Float(1.0)), Some(true));
        assert_eq!(
            rule.matches(Seen::Float(1.0), Seen::Float(7.0)),
            Some(false)
        );
    }

    #[test]
    fn a_vector_compares_its_worst_axis() {
        let rule = Rule::Vec3 {
            slack: 0.1,
            lo: -10.0,
            hi: 10.0,
        };
        let at = |x, y, z| Seen::Vec3([x, y, z]);
        assert_eq!(
            rule.matches(at(1.05, 2.0, 99.0), at(1.0, 2.0, 10.0)),
            Some(true)
        );
        assert_eq!(
            rule.matches(at(1.0, 2.2, 3.0), at(1.0, 2.0, 3.0)),
            Some(false)
        );
        assert_eq!(rule.matches(at(f32::NAN, 0.0, 0.0), at(0.0, 0.0, 0.0)), {
            // The script's maxf drops a NaN in its first argument.
            Some(true)
        });
    }

    #[test]
    fn an_angle_wraps() {
        let rule = Rule::Angle(1.0);
        assert_eq!(
            rule.matches(Seen::Float(359.8), Seen::Float(0.1)),
            Some(true)
        );
        assert_eq!(
            rule.matches(Seen::Float(2.0), Seen::Float(0.0)),
            Some(false)
        );
    }

    #[test]
    fn floats_of_another_length_arrive_empty() {
        let rule = Rule::Floats(2);
        let two = [1.0f32, 2.0];
        assert_eq!(
            rule.matches(Seen::Floats(&two), Seen::Floats(&two)),
            Some(true)
        );
        assert_eq!(
            rule.matches(Seen::Floats(&two), Seen::Floats(&[1.0, 3.0])),
            Some(false)
        );
        assert_eq!(
            rule.matches(Seen::Floats(&[1.0]), Seen::Floats(&[])),
            Some(true)
        );
        assert_eq!(
            rule.matches(Seen::Floats(&[1.0]), Seen::Floats(&[1.0])),
            Some(false)
        );
    }
}
