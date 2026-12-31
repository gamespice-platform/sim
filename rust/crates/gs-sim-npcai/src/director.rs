//! `GSNpcDirector`'s geometry: how far along the level's route a point is (`GSNpcDirectorFlow`), and
//! which spawn points one spawn may use, best first. Sight, sites and pacing stay in script.
//!
//! Vector maths is the engine's `f32`, everything the script held in a `float` is `f64`.

use gs_sim_math::{Vec3, clampf, maxf, minf};

/// The level's critical path, as `GSNpcDirectorFlow.set_route` measures it.
pub struct Route<'a> {
    points: &'a [Vec3],
    distance: Vec<f32>,
}

/// What one spawn asks of a point, as `choose_spawn_point` gathers it.
#[derive(Clone, Copy, Debug)]
pub struct Want {
    pub min_distance: f64,
    pub max_distance: f64,
    /// How far along the route the party is, and whether a point behind that is allowed.
    pub party: f64,
    pub allow_behind: bool,
    /// The flow a spawn would like best.
    pub ahead_of: f64,
}

fn distance_squared(a: Vec3, b: Vec3) -> f64 {
    f64::from((b - a).length_squared())
}

impl<'a> Route<'a> {
    #[must_use]
    pub fn new(points: &'a [Vec3]) -> Self {
        let mut total = 0.0_f64;
        let mut distance = Vec::with_capacity(points.len());
        distance.extend(points.first().map(|_| 0.0_f32));
        for pair in points.windows(2) {
            total += f64::from(pair[0].distance_to(pair[1]));
            distance.push(total as f32);
        }
        Self { points, distance }
    }

    #[must_use]
    pub fn exists(&self) -> bool {
        self.points.len() >= 2
    }

    /// `flow_of`: metres along the route of the nearest place on it, 0 without one.
    #[must_use]
    pub fn flow_of(&self, p: Vec3) -> f64 {
        let mut best = 0.0;
        let mut best_sq = f64::INFINITY;
        for (pair, &start) in self.points.windows(2).zip(&self.distance) {
            let a = pair[0];
            let segment = pair[1] - a;
            let length_sq = f64::from(segment.length_squared());
            if length_sq < 0.0001 {
                continue;
            }
            let t = clampf(f64::from((p - a).dot(segment)) / length_sq, 0.0, 1.0);
            let d_sq = distance_squared(p, a + segment.scale(t));
            if d_sq < best_sq {
                best_sq = d_sq;
                best = f64::from(start) + length_sq.sqrt() * t;
            }
        }
        best
    }

    /// `furthest_of`: the largest flow among `points`, never below 0.
    pub fn furthest(&self, points: impl IntoIterator<Item = Vec3>) -> f64 {
        points
            .into_iter()
            .fold(0.0, |far, p| maxf(far, self.flow_of(p)))
    }
}

/// Score, in metres of preference, that one unit of a site's weight above 1 is worth.
pub const SITE_WEIGHT_METRES: f64 = 10.0;

/// Whether the players may see where an enemy appears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sight {
    #[default]
    Any,
    Hidden,
    Visible,
}

/// What a level says about one spawn point.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub allowed: bool,
    /// Above 0 these replace the band in [`Want`].
    pub min_distance: f64,
    pub max_distance: f64,
    pub sight: Sight,
    pub weight: f64,
}

impl Default for Site {
    fn default() -> Self {
        Self {
            allowed: true,
            min_distance: 0.0,
            max_distance: 0.0,
            sight: Sight::Any,
            weight: 1.0,
        }
    }
}

/// The legal points, best first, the first among equals ahead. `sites` is parallel to `points`, or empty.
/// Sight is not asked here: it costs rays, so the caller asks it down this list until one passes.
#[must_use]
pub fn rank(
    route: &Route,
    points: &[Vec3],
    players: &[Vec3],
    want: &Want,
    sites: &[Site],
) -> Vec<usize> {
    let mut scored: Vec<(f64, usize)> = Vec::new();
    for (i, &point) in points.iter().enumerate() {
        let site = sites.get(i).copied().unwrap_or_default();
        if !site.allowed {
            continue;
        }
        let band = |own: f64, rule: f64| if own > 0.0 { own } else { rule };
        let least = band(site.min_distance, want.min_distance);
        let most = band(site.max_distance, want.max_distance);
        let near = players.iter().fold(f64::INFINITY, |near, &p| {
            minf(near, distance_squared(point, p))
        });
        let near = near.sqrt();
        if near < least || near > most {
            continue;
        }
        let score = if route.exists() {
            let flow = route.flow_of(point);
            if flow < want.party && !want.allow_behind {
                continue;
            }
            -(flow - want.ahead_of).abs()
        } else {
            -(near - (least + most) * 0.5).abs()
        };
        let score = score + (site.weight - 1.0) * SITE_WEIGHT_METRES;
        if score > f64::NEG_INFINITY {
            scored.push((score, i));
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, i)| i).collect()
}

/// `set_spawn_points_from_nav`'s thinning: each point no nearer than the spacing to one already kept.
#[must_use]
pub fn thin(points: &[Vec3], spacing_sq: f64) -> Vec<Vec3> {
    let mut kept: Vec<Vec3> = Vec::new();
    for &point in points {
        if !kept
            .iter()
            .any(|&k| distance_squared(k, point) < spacing_sq)
        {
            kept.push(point);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, z: f32) -> Vec3 {
        Vec3::new(x, 0.0, z)
    }

    fn want(party: f64, allow_behind: bool) -> Want {
        Want {
            min_distance: 5.0,
            max_distance: 60.0,
            party,
            allow_behind,
            ahead_of: party + 40.0,
        }
    }

    #[test]
    fn flow_follows_the_corner_and_skips_a_doubled_point() {
        let points = [at(0.0, 0.0), at(10.0, 0.0), at(10.0, 0.0), at(10.0, 10.0)];
        let route = Route::new(&points);
        assert_eq!(route.flow_of(at(4.0, 1.0)), 4.0);
        assert_eq!(route.flow_of(at(11.0, 5.0)), 15.0);
        assert_eq!(route.flow_of(at(-3.0, 0.0)), 0.0);
        assert_eq!(route.furthest([at(4.0, 0.0), at(10.0, 30.0)]), 20.0);
        assert_eq!(Route::new(&points[..1]).flow_of(at(4.0, 1.0)), 0.0);
        assert_eq!(Route::new(&[]).furthest([]), 0.0);
    }

    #[test]
    fn ranks_the_points_ahead_and_drops_those_behind_or_out_of_the_band() {
        let line = [at(0.0, 0.0), at(200.0, 0.0)];
        let route = Route::new(&line);
        let players = [at(50.0, 0.0)];
        let points = [
            at(30.0, 0.0),
            at(52.0, 0.0),
            at(80.0, 0.0),
            at(90.0, 0.0),
            at(100.0, 0.0),
            at(180.0, 0.0),
        ];
        assert_eq!(
            rank(&route, &points, &players, &want(50.0, false), &[]),
            [3, 2, 4]
        );
        assert_eq!(
            rank(&route, &points, &players, &want(50.0, true), &[]),
            [3, 2, 4, 0]
        );
        // Without a route the middle of the band wins; without players nothing is near enough.
        let none = Route::new(&[]);
        assert_eq!(
            rank(&none, &points, &players, &want(0.0, false), &[]),
            [2, 3, 0, 4]
        );
        assert!(rank(&none, &points, &[], &want(0.0, false), &[]).is_empty());
    }

    #[test]
    fn thins_against_what_was_kept_not_what_was_dropped() {
        let points = [at(0.0, 0.0), at(6.0, 0.0), at(9.0, 0.0), at(17.0, 0.0)];
        let kept: Vec<f32> = thin(&points, 64.0).iter().map(|p| p.x).collect();
        assert_eq!(kept, [0.0, 9.0, 17.0]);
    }

    #[test]
    fn a_site_can_forbid_and_outweigh() {
        let none = Route::new(&[]);
        let points = [Vec3::new(10.0, 0.0, 0.0), Vec3::new(11.0, 0.0, 0.0)];
        let players = [Vec3::new(0.0, 0.0, 0.0)];
        let plain = Site::default();
        let heavy = Site {
            weight: 3.0,
            ..plain
        };
        let shut = Site {
            allowed: false,
            ..plain
        };
        let want = want(0.0, false);
        let ranked = |sites: &[Site]| rank(&none, &points, &players, &want, sites);
        assert_eq!(ranked(&[plain, heavy])[0], 1);
        assert_eq!(ranked(&[heavy, plain])[0], 0);
        assert_eq!(ranked(&[plain, shut]), vec![0]);
    }
}
