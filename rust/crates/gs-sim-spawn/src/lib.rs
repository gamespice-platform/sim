//! gs-spawn's scatter strategy (`GSSpawnScoring.pick_scatter`) as numbers, and how many players
//! stand on each site. The same answers as the script to the bit: distances squared in f32 (Godot's
//! `Vector3.distance_squared_to`), the square root and every factor in f64 (GDScript's `float`).

pub mod watch;

/// The scatter rules a weight reads (`GSSpawnRules.scatter_*`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Scatter {
    pub min_gap: f64,
    pub radius: f64,
    pub enemy_radius: f64,
}

fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, y, z) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    x * x + y * y + z * z
}

/// `GSSpawnScoring._nearest_packed`: the distance to the nearest point, INF for none.
pub fn nearest(at: [f32; 3], points: &[[f32; 3]]) -> f64 {
    let mut best = f64::INFINITY;
    for p in points {
        let d = f64::from(dist_sq(at, *p));
        if d < best {
            best = d;
        }
    }
    best.sqrt()
}

/// `GSSpawnScoring.nearest_distance` per site: Godot's `Vector3.distance_to`, so the root is an f32's.
pub fn nearest_to(sites: &[[f32; 3]], points: &[[f32; 3]]) -> Vec<f64> {
    let near = |at: &[f32; 3]| {
        let mut best = f32::INFINITY;
        for p in points {
            let d = dist_sq(*at, *p);
            if d < best {
                best = d;
            }
        }
        f64::from(best.sqrt())
    };
    sites.iter().map(near).collect()
}

/// `GSSpawnScoring._clear_of_friends`: the weighted sites no friend stands within `gap` of, the gap
/// halved while that leaves none. Empty when the whole pool stands (no gap, no friends, or a friend
/// on every site).
pub fn clear_of(
    sites: &[[f32; 3]],
    weights: &[f64],
    friends: &[[f32; 3]],
    mut gap: f64,
) -> Vec<usize> {
    if friends.is_empty() || gap <= 0.1 {
        return Vec::new();
    }
    let near: Vec<(usize, f64)> = sites
        .iter()
        .zip(weights)
        .enumerate()
        .filter(|(_, (_, w))| **w > 0.0)
        .map(|(i, (at, _))| (i, nearest(*at, friends)))
        .collect();
    while gap > 0.1 {
        let clear: Vec<usize> = near
            .iter()
            .filter(|(_, d)| *d >= gap)
            .map(|(i, _)| *i)
            .collect();
        if !clear.is_empty() {
            return clear;
        }
        gap *= 0.5;
    }
    Vec::new()
}

/// `GSSpawnScoring._damping`: 0 inside the minimum gap of an enemy or a recent pick, else the
/// product of the recent-pick and enemy falloffs.
pub fn damping(rules: &Scatter, recent: &[[f32; 3]], at: [f32; 3], enemies: &[[f32; 3]]) -> f64 {
    let mut f = 1.0;
    let mut e_near = -1.0;
    let mut r_near = -1.0;
    if rules.min_gap > 0.0 {
        e_near = nearest(at, enemies);
        if e_near < rules.min_gap {
            return 0.0;
        }
        r_near = nearest(at, recent);
        if r_near < rules.min_gap {
            return 0.0;
        }
    }
    if rules.radius > 0.0 {
        if r_near < 0.0 {
            r_near = nearest(at, recent);
        }
        if r_near < rules.radius {
            f *= 0.02 + 0.98 * (r_near / rules.radius);
        }
    }
    if rules.enemy_radius > 0.0 {
        if e_near < 0.0 {
            e_near = nearest(at, enemies);
        }
        if e_near < rules.enemy_radius {
            let t = e_near / rules.enemy_radius;
            f *= 0.01 + 0.99 * t * t;
        }
    }
    f
}

/// Every site's draw weight, then their sum as one extra value at the end. When every damped
/// weight is zero the sites' own weights are drawn from instead, as the script does.
pub fn scatter_weights(
    rules: &Scatter,
    sites: &[[f32; 3]],
    weights: &[f64],
    recent: &[[f32; 3]],
    enemies: &[[f32; 3]],
) -> Vec<f64> {
    let n = sites.len().min(weights.len());
    let mut out = Vec::with_capacity(n + 1);
    let mut total = 0.0;
    for (at, own) in sites[..n].iter().zip(&weights[..n]) {
        let mut w = own.max(0.0);
        if w > 0.0 {
            w *= damping(rules, recent, *at, enemies);
        }
        out.push(w);
        total += w;
    }
    if total <= 0.0 {
        for (w, own) in out.iter_mut().zip(&weights[..n]) {
            *w = own.max(0.0);
            total += *w;
        }
    }
    out.push(total);
    out
}

/// The cumulative draw for [`scatter_weights`]' output (its trailing sum ignored): the first site
/// with weight whose running sum reaches [param roll], else the last.
pub fn draw(weights: &[f64], roll: f64) -> usize {
    let n = weights.len().saturating_sub(1);
    let mut roll = roll;
    for (i, w) in weights[..n].iter().enumerate() {
        roll -= *w;
        if roll <= 0.0 && *w > 0.0 {
            return i;
        }
    }
    n.saturating_sub(1)
}

/// How a used site rests (`GSSpawnRules.scatter_rest_*`), and now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rest {
    pub sec: f64,
    pub floor: f64,
    pub tick: i64,
    pub tick_rate: i64,
}

/// `GSSpawnScoring._rest_factor`: what is left of the weight of a site last used at [param used].
pub fn rest_factor(rest: &Rest, used: i64) -> f64 {
    if rest.sec <= 0.0 || rest.tick_rate <= 0 {
        return 1.0;
    }
    let idle = (rest.tick - used) as f64 / rest.tick_rate as f64;
    if idle >= rest.sec {
        return 1.0;
    }
    rest.floor + (1.0 - rest.floor) * idle.max(0.0) / rest.sec
}

/// The weights `GSSpawnScoring.pick_scatter` draws from, then their sum, then the gap it was loosened
/// to (-1 when it was not): a gap that vetoes every site is halved until something is left.
pub fn scatter_field(
    rules: &Scatter,
    rest: &Rest,
    sites: &[[f32; 3]],
    weights: &[f64],
    used: &[i64],
    recent: &[[f32; 3]],
    enemies: &[[f32; 3]],
) -> Vec<f64> {
    let n = sites.len().min(weights.len()).min(used.len());
    let mut rules = *rules;
    let mut relaxed = -1.0;
    let mut out = Vec::with_capacity(n + 2);
    loop {
        out.clear();
        let mut total = 0.0;
        for i in 0..n {
            let mut w = weights[i].max(0.0);
            if w > 0.0 {
                w *= damping(&rules, recent, sites[i], enemies);
                w *= rest_factor(rest, used[i]);
            }
            out.push(w);
            total += w;
        }
        if total > 0.0 || rules.min_gap <= 0.0 {
            out.push(total);
            out.push(relaxed);
            return out;
        }
        rules.min_gap = if rules.min_gap > 0.05 {
            rules.min_gap * 0.5
        } else {
            0.0
        };
        relaxed = rules.min_gap;
    }
}

/// `pick_scatter`'s draw over [param weights] (no trailing sum): the first site with weight that
/// [param roll] is spent on, else the last with weight, or -1 for none.
pub fn draw_site(weights: &[f64], roll: f64) -> i64 {
    let mut roll = roll;
    let mut idx = -1;
    for (i, w) in weights.iter().enumerate() {
        if *w <= 0.0 {
            continue;
        }
        idx = i as i64;
        roll -= *w;
        if roll <= 0.0 {
            break;
        }
    }
    idx
}

/// What [`draw_clear`] came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub site: Option<usize>,
    pub draws: i64,
    /// No clear site was drawn; `site` is one of those in sight.
    pub all_seen: bool,
}

/// The loop of `GSSpawnScoring.pick_scatter`: draw by weight, strike a seen site and draw again, up to `budget` draws (0 or less
/// = no limit); then one of the seen by weight and squared distance to the nearest enemy. `roll` is asked in the script's order.
pub fn draw_clear(
    weights: &mut [f64],
    mut total: f64,
    budget: i64,
    mut roll: impl FnMut() -> f64,
    mut seen: impl FnMut(usize) -> bool,
    near: impl Fn(usize) -> f64,
) -> Drawn {
    let mut out = Drawn::default();
    let mut seen_w = vec![0.0; weights.len()];
    while total > 1e-12 && (budget <= 0 || out.draws < budget) {
        let Ok(i) = usize::try_from(draw_site(weights, roll() * total)) else {
            break;
        };
        out.draws += 1;
        if !seen(i) {
            out.site = Some(i);
            return out;
        }
        let d = near(i);
        seen_w[i] = weights[i] * (d * d + 0.01);
        total -= weights[i];
        weights[i] = 0.0;
    }
    let mut seen_total = 0.0;
    for w in &seen_w {
        seen_total += *w;
    }
    out.all_seen = seen_total > 0.0;
    if out.all_seen {
        out.site = usize::try_from(draw_site(&seen_w, roll() * seen_total)).ok();
    }
    out
}

/// How many of [param players] stand within [param radius] of each site (`distance_to <= radius`,
/// the square root in f32 as Godot's `Vector3.distance_to` takes it).
pub fn occupancy(sites: &[[f32; 3]], players: &[[f32; 3]], radius: f64) -> Vec<i32> {
    sites
        .iter()
        .map(|s| {
            players
                .iter()
                .filter(|p| f64::from(dist_sq(*s, **p).sqrt()) <= radius)
                .count() as i32
        })
        .collect()
}

/// `GSSpawnWalkableFloor.sample`'s farthest-point picks: every spot's squared distance to the nearest
/// site so far, in f32 as the script's packed array holds it.
#[derive(Clone, Debug, Default)]
pub struct Spread {
    spots: Vec<[f32; 3]>,
    near: Vec<f32>,
    refused: Vec<bool>,
}

impl Spread {
    pub fn new(spots: Vec<[f32; 3]>, existing: &[[f32; 3]]) -> Self {
        let mut out = Self {
            near: vec![f32::INFINITY; spots.len()],
            refused: vec![false; spots.len()],
            spots,
        };
        for at in existing {
            out.close_in(*at);
        }
        out
    }

    fn close_in(&mut self, at: [f32; 3]) {
        for (near, spot) in self.near.iter_mut().zip(&self.spots) {
            let d = dist_sq(*spot, at);
            *near = if *near < d { *near } else { d };
        }
    }

    /// The first spot furthest from every site, or `None` when none is further than `gap_sq`.
    pub fn farthest(&self, gap_sq: f64) -> Option<usize> {
        let mut best = None;
        let mut best_d = -1.0;
        for (i, (&near, &refused)) in self.near.iter().zip(&self.refused).enumerate() {
            if near > best_d && !refused {
                best_d = near;
                best = Some(i);
            }
        }
        best.filter(|_| f64::from(best_d) > gap_sq)
    }

    /// A site now stands on spot `i`.
    pub fn take(&mut self, i: usize) {
        if let Some(&at) = self.spots.get(i) {
            self.close_in(at);
        }
    }

    /// Spot `i` cannot hold a site.
    pub fn refuse(&mut self, i: usize) {
        if let Some(refused) = self.refused.get_mut(i) {
            *refused = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_clear_strikes_the_seen_and_falls_back_to_the_farthest_seen() {
        let clear = draw_clear(&mut [1.0, 1.0, 1.0], 3.0, 0, || 0.0, |i| i < 2, |_| 1.0);
        assert_eq!(
            (clear.site, clear.draws, clear.all_seen),
            (Some(2), 3, false)
        );
        let all = draw_clear(
            &mut [1.0, 1.0],
            2.0,
            0,
            || 0.5,
            |_| true,
            |i| [0.0, 10.0][i],
        );
        assert_eq!((all.site, all.draws, all.all_seen), (Some(1), 2, true));
        let short = draw_clear(&mut [1.0, 1.0], 2.0, 1, || 0.0, |_| true, |_| 1.0);
        assert_eq!(
            (short.site, short.draws, short.all_seen),
            (Some(0), 1, true)
        );
        let none = draw_clear(&mut [0.0], 0.0, 0, || 0.0, |_| true, |_| 1.0);
        assert_eq!(none, Drawn::default());
    }

    #[test]
    fn nearest_is_inf_for_no_points() {
        assert_eq!(nearest([0.0; 3], &[]), f64::INFINITY);
        assert_eq!(nearest([0.0; 3], &[[3.0, 4.0, 0.0], [0.0, 0.0, 6.0]]), 5.0);
    }

    #[test]
    fn nearest_to_answers_per_site() {
        let near = nearest_to(&[[0.0; 3], [3.0, 0.0, 0.0]], &[[3.0, 4.0, 0.0]]);
        assert_eq!(near, vec![5.0, 4.0]);
        assert_eq!(nearest_to(&[[0.0; 3]], &[]), vec![f64::INFINITY]);
    }

    #[test]
    fn clear_of_halves_the_gap_until_a_site_stands_clear() {
        let sites = [[0.0; 3], [1.5, 0.0, 0.0], [9.0, 0.0, 0.0]];
        let friends = [[0.0; 3]];
        assert_eq!(clear_of(&sites, &[1.0; 3], &friends, 2.0), vec![2]);
        assert_eq!(clear_of(&sites, &[1.0, 1.0, 0.0], &friends, 2.0), vec![1]);
        assert!(clear_of(&sites[..1], &[1.0], &friends, 2.0).is_empty());
        assert!(clear_of(&sites, &[1.0; 3], &[], 2.0).is_empty());
        assert!(clear_of(&sites, &[1.0; 3], &friends, 0.0).is_empty());
    }

    #[test]
    fn damping_zero_inside_the_gap_and_falls_off_outside() {
        let r = Scatter {
            min_gap: 2.0,
            radius: 10.0,
            enemy_radius: 20.0,
        };
        assert_eq!(damping(&r, &[], [0.0; 3], &[[1.0, 0.0, 0.0]]), 0.0);
        assert_eq!(damping(&r, &[[0.0, 1.0, 0.0]], [0.0; 3], &[]), 0.0);
        let far = damping(&r, &[], [0.0; 3], &[]);
        assert_eq!(far, 1.0);
        let near = damping(&r, &[[5.0, 0.0, 0.0]], [0.0; 3], &[[10.0, 0.0, 0.0]]);
        let want = (0.02 + 0.98 * 0.5) * (0.01 + 0.99 * 0.25);
        assert!((near - want).abs() < 1e-12);
    }

    #[test]
    fn weights_fall_back_to_the_sites_own_when_all_are_damped_out() {
        let r = Scatter {
            min_gap: 100.0,
            ..Scatter::default()
        };
        let w = scatter_weights(
            &r,
            &[[0.0; 3], [1.0, 0.0, 0.0]],
            &[2.0, -1.0],
            &[],
            &[[0.0; 3]],
        );
        assert_eq!(w, vec![2.0, 0.0, 2.0]);
    }

    #[test]
    fn draw_skips_zero_weights_and_ends_on_the_last() {
        let w = [0.0, 1.0, 0.0, 2.0, 3.0];
        assert_eq!(draw(&w, 0.0), 1);
        assert_eq!(draw(&w, 1.0), 1);
        assert_eq!(draw(&w, 1.5), 3);
        assert_eq!(draw(&w, 99.0), 3);
        assert_eq!(draw(&[5.0], 1.0), 0);
    }

    #[test]
    fn occupancy_counts_within_the_radius_inclusive() {
        let c = occupancy(
            &[[0.0; 3], [10.0, 0.0, 0.0]],
            &[[1.5, 0.0, 0.0], [0.0, 1.6, 0.0], [10.0, 0.0, 1.0]],
            1.5,
        );
        assert_eq!(c, vec![1, 1]);
    }

    #[test]
    fn a_used_site_rests_and_ramps_back() {
        let r = Rest {
            sec: 8.0,
            floor: 0.05,
            tick: 640,
            tick_rate: 64,
        };
        assert_eq!(rest_factor(&r, 640), 0.05);
        assert_eq!(rest_factor(&r, 700), 0.05);
        assert_eq!(rest_factor(&r, 384), 0.05 + 0.95 * 4.0 / 8.0);
        assert_eq!(rest_factor(&r, 128), 1.0);
        assert_eq!(rest_factor(&Rest { tick_rate: 0, ..r }, 640), 1.0);
    }

    #[test]
    fn a_gap_that_vetoes_all_is_halved_and_named() {
        let r = Scatter {
            min_gap: 4.0,
            ..Scatter::default()
        };
        let at = [[0.0; 3], [1.0, 0.0, 0.0]];
        let f = scatter_field(
            &r,
            &Rest::default(),
            &at,
            &[1.0, 1.0],
            &[0, 0],
            &[],
            &[[-1.0, 0.0, 0.0]],
        );
        assert_eq!(f, vec![0.0, 1.0, 1.0, 2.0]);
        let g = scatter_field(&r, &Rest::default(), &at, &[1.0, -1.0], &[0, 0], &[], &[]);
        assert_eq!(g, vec![1.0, 0.0, 1.0, -1.0]);
        let none = scatter_field(&r, &Rest::default(), &at, &[0.0, 0.0], &[0, 0], &[], &[]);
        assert_eq!(none, vec![0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn draw_site_spends_the_roll_on_weighted_sites_only() {
        let w = [0.0, 1.0, 0.0, 2.0, 0.0];
        assert_eq!(draw_site(&w, 0.0), 1);
        assert_eq!(draw_site(&w, 1.5), 3);
        assert_eq!(draw_site(&w, 99.0), 3);
        assert_eq!(draw_site(&[0.0], 0.0), -1);
        assert_eq!(draw_site(&[], 0.0), -1);
    }

    #[test]
    fn spread_takes_the_furthest_spot_first_and_stops_at_the_gap() {
        let spots: Vec<[f32; 3]> = (0..10).map(|x| [x as f32, 0.0, 0.0]).collect();
        let mut s = Spread::new(spots.clone(), &[[0.0; 3]]);
        assert_eq!(s.farthest(4.0), Some(9));
        s.refuse(9);
        assert_eq!(s.farthest(4.0), Some(8));
        s.take(8);
        assert_eq!(s.farthest(4.0), Some(4));
        s.take(4);
        assert_eq!(s.farthest(4.0), None);
        assert_eq!(s.farthest(3.9), Some(2));
        assert_eq!(Spread::new(spots, &[]).farthest(4.0), Some(0));
        assert_eq!(Spread::new(Vec::new(), &[]).farthest(0.0), None);
    }
}
