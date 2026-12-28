//! `GSNpcAiRandomSelector`'s seeded chance: an integer hash to a fraction, and a weighted pick.

const MASK: i64 = 0x7FFF_FFFF_FFFF_FFFF;

/// `deterministic_unit`: a fraction in 0..1 that two integers always give.
#[must_use]
pub fn unit(a: i64, b: i64) -> f64 {
    let mut x = (a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA6B)) & MASK;
    x = (x ^ (x >> 33)) & MASK;
    x = x.wrapping_mul(0xC2B2_AE3D) & MASK;
    x = (x ^ (x >> 29)) & MASK;
    x = x.wrapping_mul(0x27D4_EB2F) & MASK;
    x = (x ^ (x >> 31)) & MASK;
    ((x >> 10) & 0x1F_FFFF_FFFF_FFFF) as f64 / 9_007_199_254_740_992.0
}

/// The index `roll` (0..1) lands on among `weights`, those in `excluded` left out; none when nothing weighs anything.
#[must_use]
pub fn pick(weights: &[f64], excluded: &[i64], roll: f64) -> Option<usize> {
    let open = |i: &usize| !excluded.contains(&(*i as i64));
    let total: f64 = (0..weights.len()).filter(open).map(|i| weights[i]).sum();
    if total <= 0.0 {
        return None;
    }
    let target = roll * total;
    let mut walked = 0.0;
    for i in (0..weights.len()).filter(open) {
        walked += weights[i];
        if target < walked {
            return Some(i);
        }
    }
    (0..weights.len())
        .rev()
        .filter(open)
        .find(|&i| weights[i] > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_is_a_steady_fraction() {
        for a in -100..100 {
            let u = unit(a, 77);
            assert!((0.0..1.0).contains(&u));
            assert_eq!(u, unit(a, 77));
        }
        assert_ne!(unit(1, 2), unit(2, 2));
    }

    #[test]
    fn a_pick_follows_the_weights() {
        let w = [1.0, 0.0, 3.0];
        assert_eq!(pick(&w, &[], 0.1), Some(0));
        assert_eq!(pick(&w, &[], 0.5), Some(2));
        assert_eq!(pick(&w, &[2], 0.99), Some(0));
        assert_eq!(pick(&w, &[0, 2], 0.5), None);
        assert_eq!(pick(&[], &[], 0.5), None);
    }
}
