//! `GSNpcAiAvoidance`'s own velocity-obstacle pass (the `separation` backend): a hashed grid rebuilt
//! once a tick, the nearest `max_neighbours` of at most `max_scan` candidates, a ray-circle time to
//! collision per neighbour, a sidestep scaled by how soon, and a forward floor.
//!
//! Same order and precision as the script: the agent table and the neighbour distances are `f32`
//! (the script's packed arrays), every sum is `f64` (a script float), and the answer goes back as an
//! engine `f32` vector. The cell hash wraps like the script's 64-bit ints.

/// Hash table size of the grid (`GSNpcAiAvoidance._TABLE`); a power of two.
pub const TABLE: usize = 4096;

/// Most neighbours one agent can keep (`_kd`/`_ki` are 32 long in the script).
pub const MAX_KEEP: usize = 32;

/// `GSNpcAiAvoidanceConfig`'s numbers the pass reads.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub horizon: f64,
    pub max_neighbours: i64,
    pub neighbour_range: f64,
    pub max_scan: i64,
    pub min_forward: f64,
    pub cell_size: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            horizon: 1.5,
            max_neighbours: 6,
            neighbour_range: 4.0,
            max_scan: 16,
            min_forward: 0.35,
            cell_size: 4.0,
        }
    }
}

/// Counters the script keeps as `n_scanned`, `n_avoided` and `n_pushed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub scanned: i64,
    pub avoided: i64,
    pub pushed: i64,
}

/// The tick's agent table and its grid.
#[derive(Clone, Debug)]
pub struct Avoid {
    pub settings: Settings,
    pub stats: Stats,
    px: Vec<f32>,
    pz: Vec<f32>,
    vx: Vec<f32>,
    vz: Vec<f32>,
    rr: Vec<f32>,
    heads: Vec<i32>,
    next: Vec<i32>,
    kd: [f32; MAX_KEEP],
    ki: [i32; MAX_KEEP],
    kn: usize,
}

impl Default for Avoid {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            stats: Stats::default(),
            px: Vec::new(),
            pz: Vec::new(),
            vx: Vec::new(),
            vz: Vec::new(),
            rr: Vec::new(),
            heads: vec![-1; TABLE],
            next: Vec::new(),
            kd: [0.0; MAX_KEEP],
            ki: [0; MAX_KEEP],
            kn: 0,
        }
    }
}

#[inline]
fn cell(cx: i64, cz: i64) -> usize {
    ((cx.wrapping_mul(73_856_093) ^ cz.wrapping_mul(19_349_663)) & (TABLE as i64 - 1)) as usize
}

/// `floori` of a script float.
#[inline]
fn floori(v: f64) -> i64 {
    v.floor() as i64
}

impl Avoid {
    /// Takes the tick's table (the first `count` of each slice) and rebuilds the grid, as
    /// `advance` then `_rebuild_grid` leave it.
    pub fn load(
        &mut self,
        px: &[f32],
        pz: &[f32],
        vx: &[f32],
        vz: &[f32],
        rr: &[f32],
        count: usize,
    ) {
        let n = count
            .min(px.len())
            .min(pz.len())
            .min(vx.len())
            .min(vz.len())
            .min(rr.len());
        for (dst, src) in [
            (&mut self.px, px),
            (&mut self.pz, pz),
            (&mut self.vx, vx),
            (&mut self.vz, vz),
            (&mut self.rr, rr),
        ] {
            dst.clear();
            dst.extend_from_slice(&src[..n]);
        }
        self.heads.fill(-1);
        self.next.clear();
        self.next.resize(n, -1);
        let inv = 1.0 / self.settings.cell_size;
        for i in 0..n {
            let c = cell(
                floori(f64::from(self.px[i]) * inv),
                floori(f64::from(self.pz[i]) * inv),
            );
            self.next[i] = self.heads[c];
            self.heads[c] = i as i32;
        }
    }

    /// How many agents the grid holds.
    pub fn len(&self) -> usize {
        self.px.len()
    }

    pub fn is_empty(&self) -> bool {
        self.px.is_empty()
    }

    /// `_steer_own`: the velocity agent `index` standing at (`pos_x`, `pos_z`) with `radius` should use
    /// instead of `want`. `index` may be past the table (an agent added since the last load).
    pub fn steer(
        &mut self,
        index: i64,
        pos_x: f32,
        pos_z: f32,
        radius: f64,
        want: [f32; 3],
    ) -> [f32; 3] {
        let (wx, wz) = (f64::from(want[0]), f64::from(want[2]));
        let s = (wx * wx + wz * wz).sqrt();
        if s < 0.01 {
            return want;
        }
        let dx = wx / s;
        let dz = wz / s;
        let (ax, az) = (f64::from(pos_x), f64::from(pos_z));
        self.collect(index, ax, az);
        let mut px = 0.0f64;
        let mut pz = 0.0f64;
        let cap = self.settings.horizon;
        let mut touching = false;
        for n in 0..self.kn {
            let j = self.ki[n] as usize;
            let rx = f64::from(self.px[j]) - ax;
            let rz = f64::from(self.pz[j]) - az;
            let big_r = radius + f64::from(self.rr[j]);
            let d2 = rx * rx + rz * rz;
            if d2 < big_r * big_r {
                let d = d2.sqrt();
                let nx = if d > 0.01 { -rx / d } else { dz };
                let nz = if d > 0.01 { -rz / d } else { -dx };
                let k = (big_r - d) / big_r * 3.0;
                px += nx * k;
                pz += nz * k;
                self.stats.pushed += 1;
                touching = true;
                continue;
            }
            let ux = wx - f64::from(self.vx[j]);
            let uz = wz - f64::from(self.vz[j]);
            let uu = ux * ux + uz * uz;
            if uu < 0.000001 {
                continue;
            }
            let b = rx * ux + rz * uz;
            if b <= 0.0 {
                continue;
            }
            let disc = b * b - uu * (d2 - big_r * big_r);
            if disc < 0.0 {
                continue;
            }
            let t = (b - disc.sqrt()) / uu;
            if t > cap {
                continue;
            }
            let urgency = 1.0 - t / cap;
            let d_len = d2.sqrt();
            let cross = rx * uz - rz * ux;
            let (lx, lz) = if cross.abs() > 0.05 * d_len * uu.sqrt() {
                let sign = if cross > 0.0 { 1.0 } else { -1.0 };
                (-rz / d_len * sign, rx / d_len * sign)
            } else {
                (dz, -dx)
            };
            px += lx * urgency;
            pz += lz * urgency;
            self.stats.avoided += 1;
        }
        let plen = (px * px + pz * pz).sqrt();
        if plen < 0.0001 {
            return want;
        }
        if plen > 2.0 {
            px *= 2.0 / plen;
            pz *= 2.0 / plen;
        }
        let vx = wx + px * s;
        let vz = wz + pz * s;
        let mut lat_x = vx - (vx * dx + vz * dz) * dx;
        let mut lat_z = vz - (vx * dx + vz * dz) * dz;
        let mut lat = (lat_x * lat_x + lat_z * lat_z).sqrt();
        let mf = if touching {
            0.0
        } else {
            self.settings.min_forward
        };
        let lat_max = s * (1.0 - mf * mf).sqrt();
        if lat > lat_max {
            lat_x *= lat_max / lat;
            lat_z *= lat_max / lat;
            lat = lat_max;
        }
        let fwd = (s * s - lat * lat).max(0.0).sqrt();
        [
            (fwd * dx + lat_x) as f32,
            want[1],
            (fwd * dz + lat_z) as f32,
        ]
    }

    /// `_collect`: the nearest-first neighbour list of agent `index` from the grid.
    fn collect(&mut self, index: i64, ax: f64, az: f64) {
        self.kn = 0;
        let k = self.settings.max_neighbours.min(MAX_KEEP as i64);
        let inv = 1.0 / self.settings.cell_size;
        let cx = floori(ax * inv);
        let cz = floori(az * inv);
        let span = (self.settings.neighbour_range * inv).ceil() as i64;
        let range2 = self.settings.neighbour_range * self.settings.neighbour_range;
        let mut scanned = 0i64;
        for gx in (cx - span)..=(cx + span) {
            for gz in (cz - span)..=(cz + span) {
                let mut j = self.heads[cell(gx, gz)];
                while j >= 0 {
                    if i64::from(j) != index {
                        scanned += 1;
                        let ju = j as usize;
                        let ex = f64::from(self.px[ju]) - ax;
                        let ez = f64::from(self.pz[ju]) - az;
                        let d2 = ex * ex + ez * ez;
                        if d2 <= range2 {
                            self.insert(j, d2, k);
                        }
                        if scanned >= self.settings.max_scan {
                            self.stats.scanned += scanned;
                            return;
                        }
                    }
                    j = self.next[j as usize];
                }
            }
        }
        self.stats.scanned += scanned;
    }

    /// `_insert`: keeps the `k` nearest, the distances rounded to `f32` as the script's packed array does.
    fn insert(&mut self, j: i32, d2: f64, k: i64) {
        // k of 0 keeps nothing (the script's list stays empty).
        if k <= 0 {
            return;
        }
        let k = k as usize;
        let mut at = self.kn;
        if self.kn == k {
            if d2 >= f64::from(self.kd[k - 1]) {
                return;
            }
            at = k - 1;
        } else {
            self.kn += 1;
        }
        while at > 0 && f64::from(self.kd[at - 1]) > d2 {
            self.kd[at] = self.kd[at - 1];
            self.ki[at] = self.ki[at - 1];
            at -= 1;
        }
        self.kd[at] = d2 as f32;
        self.ki[at] = j;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(points: &[(f32, f32, f32, f32)]) -> Avoid {
        let mut a = Avoid::default();
        let px: Vec<f32> = points.iter().map(|p| p.0).collect();
        let pz: Vec<f32> = points.iter().map(|p| p.1).collect();
        let vx: Vec<f32> = points.iter().map(|p| p.2).collect();
        let vz: Vec<f32> = points.iter().map(|p| p.3).collect();
        let rr = vec![0.45f32; points.len()];
        a.load(&px, &pz, &vx, &vz, &rr, points.len());
        a
    }

    #[test]
    fn alone_keeps_its_velocity() {
        let mut a = table(&[(0.0, 0.0, 0.0, 0.0)]);
        assert_eq!(a.steer(0, 0.0, 0.0, 0.45, [3.0, 0.5, 0.0]), [3.0, 0.5, 0.0]);
        assert_eq!(a.stats, Stats::default());
    }

    #[test]
    fn still_agent_is_not_steered() {
        let mut a = table(&[(0.0, 0.0, 0.0, 0.0), (1.0, 0.0, 0.0, 0.0)]);
        assert_eq!(
            a.steer(0, 0.0, 0.0, 0.45, [0.001, 0.0, 0.0]),
            [0.001, 0.0, 0.0]
        );
        assert_eq!(a.stats.scanned, 0);
    }

    #[test]
    fn head_on_pair_sidesteps_and_keeps_going_forward() {
        let mut a = table(&[(-2.0, 0.0, 3.0, 0.0), (2.0, 0.0, -3.0, 0.0)]);
        let out = a.steer(0, -2.0, 0.0, 0.45, [3.0, 0.0, 0.0]);
        assert!(out[2].abs() > 0.1, "{out:?}");
        assert!(out[0] > 3.0 * 0.35 - 1e-4, "{out:?}");
        let speed = (out[0] * out[0] + out[2] * out[2]).sqrt();
        assert!((speed - 3.0).abs() < 1e-3, "{out:?}");
        assert_eq!(a.stats.avoided, 1);
        assert_eq!(a.stats.scanned, 1);
    }

    #[test]
    fn overlapping_bodies_are_pushed_apart() {
        let mut a = table(&[(0.0, 0.0, 0.0, 0.0), (0.3, 0.0, 0.0, 0.0)]);
        let out = a.steer(0, 0.0, 0.0, 0.45, [0.0, 0.0, 2.0]);
        assert!(out[0] < 0.0, "{out:?}");
        assert_eq!(a.stats.pushed, 1);
    }

    #[test]
    fn keeps_only_the_nearest_and_stops_at_max_scan() {
        let pts: Vec<(f32, f32, f32, f32)> =
            (0..40).map(|i| (0.1 * i as f32, 0.5, 0.0, 0.0)).collect();
        let mut a = table(&pts);
        a.settings.max_neighbours = 3;
        a.settings.max_scan = 10;
        a.steer(0, 0.0, 0.5, 0.45, [1.0, 0.0, 0.0]);
        assert_eq!(a.kn, 3);
        assert_eq!(a.stats.scanned, 10);
        for w in a.kd[..3].windows(2) {
            assert!(w[0] <= w[1]);
        }
    }

    #[test]
    fn negative_cells_hash_like_the_script() {
        // (-1 * 73856093) ^ (0 * 19349663) & 4095, as GDScript's 64-bit ints give it.
        assert_eq!(cell(-1, 0), ((-73_856_093i64) & 4095) as usize);
        assert!(cell(i64::MAX / 2, -5) < TABLE);
    }
}
