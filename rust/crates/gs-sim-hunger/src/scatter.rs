//! GameSpice 2D's GS2DScatter: where thing number `index` of a seeded field lies, and its variant,
//! from a hash alone. Whole-number maths, so every build puts them in the same place.

use crate::{Bounds, V2};

const MASK: i64 = i64::MAX;
const VARIANT_SALT: i64 = 0x5EED;

pub(crate) fn hash(a: i64, b: i64) -> i64 {
    let mut x =
        (a.wrapping_add(0x1E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0x3F58_476D_1CE4_E5B9)) & MASK;
    x = (x ^ (x >> 30)) & MASK;
    x = x.wrapping_mul(0x3F58_476D_1CE4_E5B9) & MASK;
    x = (x ^ (x >> 27)) & MASK;
    x = x.wrapping_mul(0x14D0_49BB_1331_11EB) & MASK;
    (x ^ (x >> 31)) & MASK
}

pub(crate) fn unit(hashed: i64) -> f64 {
    (hashed >> 39) as f64 / 16_777_216.0
}

/// A seeded field over a rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scatter {
    pub seed: i64,
    corner: V2,
    wide: f64,
    high: f64,
}

impl Scatter {
    pub fn new(seed: i64, at: V2, size: V2, margin: f64) -> Self {
        let inner = |side: f32| {
            let left = f64::from(side) - margin * 2.0;
            f64::from((if left > 1.0 { left } else { 1.0 }) as f32)
        };
        Self {
            seed,
            corner: at.plus(V2::new(margin as f32, margin as f32)),
            wide: inner(size.x),
            high: inner(size.y),
        }
    }

    pub fn position(&self, index: i64) -> V2 {
        let across = hash(self.seed, index);
        let down = hash(across, index.wrapping_add(1));
        V2::new(
            (f64::from(self.corner.x) + unit(across) * self.wide) as f32,
            (f64::from(self.corner.y) + unit(down) * self.high) as f32,
        )
    }

    /// 0 up to 1.
    pub fn variant(&self, index: i64) -> f64 {
        unit(hash(self.seed.wrapping_add(VARIANT_SALT), index))
    }
}

/// The first step of `cutoffs` that `variant` is under, else the last.
pub fn tier(variant: f64, cutoffs: &[f64]) -> usize {
    cutoffs
        .iter()
        .position(|&cutoff| variant < cutoff)
        .unwrap_or(cutoffs.len().saturating_sub(1))
}

/// Which entities a peer is sent, by index: in its view, its own, or always sent.
pub fn in_view(at: &[V2], owners: &[i32], always: &[u8], view: Bounds, peer: i32) -> Vec<i32> {
    at.iter()
        .zip(owners)
        .zip(always)
        .enumerate()
        .filter(|(_, ((at, owner), always))| {
            **always != 0
                || **owner == peer
                || (at.x >= view.min.x
                    && at.y >= view.min.y
                    && at.x < view.max.x
                    && at.y < view.max.y)
        })
        .map(|(index, _)| index as i32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_lands_inside_the_margin() {
        let field = Scatter::new(77, V2::new(-500.0, -500.0), V2::new(1000.0, 1000.0), 30.0);
        for index in 0..2000 {
            let at = field.position(index);
            assert!(at.x >= -470.0 && at.x <= 470.0 && at.y >= -470.0 && at.y <= 470.0);
            assert!((0.0..1.0).contains(&field.variant(index)));
        }
        assert_ne!(field.position(1), field.position(2));
    }

    #[test]
    fn tiers_follow_the_cutoffs() {
        let cutoffs = [0.58, 0.84, 0.96, 1.0];
        assert_eq!(tier(0.0, &cutoffs), 0);
        assert_eq!(tier(0.58, &cutoffs), 1);
        assert_eq!(tier(0.99, &cutoffs), 3);
        assert_eq!(tier(1.0, &cutoffs), 3);
    }

    #[test]
    fn a_view_keeps_its_own_and_the_always_sent() {
        let far = V2::new(900.0, 0.0);
        let view = Bounds::new(V2::ZERO, V2::new(10.0, 10.0));
        let at = [V2::ZERO, far, far, far, V2::new(10.0, 0.0)];
        let kept = in_view(&at, &[0, 7, 0, 0, 0], &[0, 0, 1, 0, 0], view, 7);
        assert_eq!(kept, vec![0, 1, 2]);
    }
}
