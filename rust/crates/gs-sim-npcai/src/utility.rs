//! `GSNpcAiUtility`'s arithmetic: response curves, the per-NPC wobble and the score of an action.

/// `GSNpcAiCurve.Kind`.
const LINEAR: i64 = 0;
const QUADRATIC: i64 = 1;
const LOGISTIC: i64 = 2;
const INVERSE: i64 = 3;
const STEP: i64 = 4;

/// The engine's `CMP_EPSILON`, as `is_zero_approx` uses it.
const EPSILON: f64 = 0.00001;

/// A response curve: a raw input to a 0..1 score.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub kind: i64,
    pub lo: f64,
    pub hi: f64,
    pub slope: f64,
    pub exponent: f64,
    pub shift: f64,
}

/// The engine's `CLAMP`.
fn clamp(value: f64, low: f64, high: f64) -> f64 {
    if value < low {
        low
    } else if value > high {
        high
    } else {
        value
    }
}

impl Curve {
    /// The score of `x`; `extra` is a personality's nudge of the curve's position.
    #[must_use]
    pub fn eval(&self, x: f64, extra: f64) -> f64 {
        let span = self.hi - self.lo;
        let t = if span.abs() < EPSILON {
            0.0
        } else {
            clamp((x - self.lo) / span, 0.0, 1.0)
        };
        let s = self.shift + extra;
        let line = clamp(self.slope * (t - s), 0.0, 1.0);
        match self.kind {
            LINEAR => line,
            QUADRATIC => line.powf(self.exponent),
            INVERSE => 1.0 - line,
            STEP => {
                if t >= 0.5 + s {
                    1.0
                } else {
                    0.0
                }
            }
            LOGISTIC => {
                let mid = 0.5 + s;
                let at = |power: f64| 1.0 / (1.0 + power.exp());
                let f0 = at(self.slope * mid);
                let f1 = at(-self.slope * (1.0 - mid));
                let f = at(-self.slope * (t - mid));
                let run = f1 - f0;
                let run = if run > 0.00001 { run } else { 0.00001 };
                clamp((f - f0) / run, 0.0, 1.0)
            }
            _ => 0.0,
        }
    }
}

/// `GSNpcAiPersonality.wobble`: the fixed multiplier in 1 +/- `jitter`, from the NPC's seed and the action's hash.
#[must_use]
pub fn wobble(jitter: f64, seed: i64, action: i64) -> f64 {
    const MASK: i64 = 0x7fff_ffff;
    if jitter <= 0.0 {
        return 1.0;
    }
    let mut x = (seed.wrapping_mul(0x9E37_79B1) ^ action.wrapping_mul(0x85EB_CA6B)) & MASK;
    x = (x ^ (x >> 15)).wrapping_mul(0x2c1b_3c6d) & MASK;
    x = (x ^ (x >> 12)) & MASK;
    1.0 + ((x % 20001) as f64 / 10000.0 - 1.0) * jitter
}

/// The product of an action's considerations, each pulled toward 1 as its weight falls.
#[derive(Clone, Copy, Debug)]
pub struct Product {
    product: f64,
    terms: u32,
}

impl Default for Product {
    fn default() -> Self {
        Self {
            product: 1.0,
            terms: 0,
        }
    }
}

impl Product {
    pub fn add(&mut self, value: f64, weight: f64) {
        self.product *= 1.0 + (value - 1.0) * weight;
        self.terms += 1;
    }

    /// The product with the compensation for how many terms there are; 1 without any.
    #[must_use]
    pub fn total(&self) -> f64 {
        if self.terms == 0 {
            return 1.0;
        }
        let back = 1.0 - 1.0 / f64::from(self.terms);
        self.product + (1.0 - self.product) * back * self.product
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(kind: i64, slope: f64) -> Curve {
        Curve {
            kind,
            lo: 0.0,
            hi: 10.0,
            slope,
            exponent: 2.0,
            shift: 0.0,
        }
    }

    #[test]
    fn curves_map_the_range() {
        assert_eq!(curve(LINEAR, 1.0).eval(5.0, 0.0), 0.5);
        assert_eq!(curve(QUADRATIC, 1.0).eval(5.0, 0.0), 0.25);
        assert_eq!(curve(INVERSE, 1.0).eval(10.0, 0.0), 0.0);
        assert_eq!(curve(STEP, 1.0).eval(4.9, 0.0), 0.0);
        assert_eq!(curve(STEP, 1.0).eval(5.0, 0.0), 1.0);
        assert!((curve(LOGISTIC, 10.0).eval(5.0, 0.0) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn an_empty_range_scores_zero() {
        let mut flat = curve(LINEAR, 1.0);
        flat.hi = 0.0;
        assert_eq!(flat.eval(5.0, 0.0), 0.0);
    }

    #[test]
    fn the_wobble_stays_inside_the_jitter() {
        assert_eq!(wobble(0.0, 7, 9), 1.0);
        for seed in -50..50 {
            assert!((wobble(0.1, seed, 0xDEAD_BEEF) - 1.0).abs() <= 0.1 + 1e-9);
        }
    }

    #[test]
    fn two_terms_are_compensated() {
        let mut p = Product::default();
        assert_eq!(p.total(), 1.0);
        p.add(0.5, 1.0);
        p.add(0.5, 1.0);
        assert_eq!(p.total(), 0.25 + 0.75 * 0.5 * 0.25);
    }
}
