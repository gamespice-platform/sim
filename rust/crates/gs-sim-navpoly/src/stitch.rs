//! The candidates of `GSBotNav.find_stitches`: per pair of islands, the closest pairs of points on their open borders.
//! No engine type: the caller sees across each with its own rays.

use std::collections::HashMap;

use gs_sim_math::Vec3;

/// Pairs of points kept per pair of islands, nearest first.
pub const CANDIDATES: usize = 8;

/// Two islands and their nearest points across, `(on the second island, on the first)`.
#[derive(Clone, Debug, Default)]
pub struct Pair {
    pub islands: (i32, i32),
    pub at: Vec<(Vec3, Vec3)>,
    scores: Vec<f64>,
}

/// The border points, gridded by the widest gap, and what was found among them.
#[derive(Clone, Debug, Default)]
pub struct Rims {
    gap: f64,
    rise: f64,
    top_rise: f64,
    at: Vec<Vec3>,
    of: Vec<i32>,
    grid: HashMap<(i64, i64), Vec<u32>>,
    pairs: Vec<Pair>,
    pair_of: HashMap<(i32, i32), usize>,
}

fn flat(x: f64, z: f64) -> f64 {
    let (x, z) = (x as f32, z as f32);
    f64::from((x * x + z * z).sqrt())
}

impl Rims {
    /// `cell_height` is the bake's: a pair it rounded up to one cell over `max_rise` stays a candidate.
    #[must_use]
    pub fn new(max_gap: f64, max_rise: f64, cell_height: f64) -> Self {
        Self {
            gap: max_gap,
            rise: max_rise,
            top_rise: max_rise + cell_height + 0.01,
            ..Self::default()
        }
    }

    fn cell(&self, p: Vec3) -> (i64, i64) {
        (
            (f64::from(p.x) / self.gap).floor() as i64,
            (f64::from(p.z) / self.gap).floor() as i64,
        )
    }

    /// Files the open edge `a`..`b` of island `island`: its first corner and its middle.
    pub fn add(&mut self, island: i32, a: Vec3, b: Vec3) {
        let half = Vec3::new(
            a.x + (b.x - a.x) * 0.5,
            a.y + (b.y - a.y) * 0.5,
            a.z + (b.z - a.z) * 0.5,
        );
        for p in [a, half] {
            let cell = self.cell(p);
            self.grid
                .entry(cell)
                .or_default()
                .push(self.at.len() as u32);
            self.at.push(p);
            self.of.push(island);
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.at.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    /// Ranks what lies near point `i` on islands numbered before its own.
    pub fn rank(&mut self, i: usize) {
        let (v, a) = (self.at[i], self.of[i]);
        let (cx, cz) = self.cell(v);
        if a < 0 {
            return;
        }
        for dx in -1..=1 {
            for dz in -1..=1 {
                let Some(near) = self.grid.get(&(cx + dx, cz + dz)) else {
                    continue;
                };
                for &j in near {
                    let (w, b) = (self.at[j as usize], self.of[j as usize]);
                    if b <= a {
                        continue;
                    }
                    let across = flat(
                        f64::from(v.x) - f64::from(w.x),
                        f64::from(v.z) - f64::from(w.z),
                    );
                    let dy = (f64::from(v.y) - f64::from(w.y)).abs();
                    if across > self.gap * (1.0 - 0.5 * (dy / self.rise).min(1.0))
                        || dy > 24.0
                        || (dy > self.top_rise && across > 0.5)
                    {
                        continue;
                    }
                    let score = across + dy;
                    let slot = *self.pair_of.entry((a, b)).or_insert_with(|| {
                        self.pairs.push(Pair {
                            islands: (a, b),
                            ..Pair::default()
                        });
                        self.pairs.len() - 1
                    });
                    let pair = &mut self.pairs[slot];
                    let k = pair.scores.partition_point(|&s| s <= score);
                    if k < CANDIDATES {
                        pair.scores.insert(k, score);
                        pair.at.insert(k, (w, v));
                        pair.scores.truncate(CANDIDATES);
                        pair.at.truncate(CANDIDATES);
                    }
                }
            }
        }
    }

    /// The pairs, in the order each was first met.
    #[must_use]
    pub fn finish(self) -> Vec<Pair> {
        self.pairs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_first_and_only_across_islands() {
        let mut rims = Rims::new(3.0, 0.95, 0.25);
        rims.add(0, Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 4.0));
        rims.add(1, Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 4.0));
        rims.add(2, Vec3::new(9.0, 0.0, 0.0), Vec3::new(9.0, 0.0, 4.0));
        for i in 0..rims.len() {
            rims.rank(i);
        }
        let pairs = rims.finish();
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].islands, (0, 1));
        assert_eq!(pairs[0].at[0].1.x, 0.0);
        assert_eq!(pairs[0].at[0].0.x, 1.0);
        assert!(pairs[0].scores.windows(2).all(|w| w[0] <= w[1]));
    }
}
