//! Hide and Seek's places: gs-bot's `GSBotSearch` (what a seeker has crossed off and looks at
//! next) and `GSBotHiding.choose` / `flee_spot` (where a hider goes), to the bit and in the
//! script's order.
//!
//! Precision follows the script: engine vectors are `f32` ([`Vec3`]), script floats `f64`. The
//! draws are the bot's own `GSRandomStream` ([`Stream`]), taken where the script takes them.

use crate::body::sees;
use crate::sorting::sort_as_engine;
use gs_sim_brain::num::{Stream, lerpf};
use gs_sim_math::{Vec3, clampf, maxf, minf};

/// `Vector3(0, h, 0)`.
#[inline]
fn up(h: f64) -> Vec3 {
    Vec3::new(0.0, h as f32, 0.0)
}

/// `a.distance_to(b)` as a script float.
#[inline]
pub fn far(a: Vec3, b: Vec3) -> f64 {
    f64::from(a.distance_to(b))
}

/// One place somebody can hide, or a seeker can look at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub at: Vec3,
    /// 0 out of sight, 1 in plain view.
    pub exposure: f64,
}

/// `GSBotSearch.recheck`: a place looked at within this (seconds) is not looked at again.
pub const RECHECK: f64 = 75.0;
/// `GSBotSearch.look_reach`.
pub const LOOK_REACH: f64 = 9.0;
/// `GSBotSearch.observe`'s default `head`.
pub const HEAD: f64 = 0.6;

/// One place of a search.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub at: Vec3,
    pub weight: f64,
    pub seen_at: f64,
    pub heard_at: f64,
}

/// `GSBotSearch`: what one seeker has looked at.
#[derive(Clone, Debug)]
pub struct Search {
    pub places: Vec<Place>,
    /// Seconds before a place looked at is worth another look.
    pub recheck: f64,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            places: Vec::new(),
            recheck: RECHECK,
        }
    }
}

impl Search {
    /// `setup(survey, knowledge)`.
    pub fn new(survey: impl Iterator<Item = Spot>, knowledge: f64) -> Self {
        let k = clampf(knowledge, 0.0, 1.0);
        Self {
            places: survey
                .map(|s| Place {
                    at: s.at,
                    weight: lerpf(1.0, 0.15 + (1.0 - s.exposure) * 1.7, k),
                    seen_at: f64::NEG_INFINITY,
                    heard_at: f64::NEG_INFINITY,
                })
                .collect(),
            recheck: RECHECK,
        }
    }

    /// `observe(eye, forward, fov, sight, los, now)`: crosses off what is in view.
    pub fn observe(
        &mut self,
        eye: Vec3,
        forward: Vec3,
        fov: f64,
        sight: f64,
        now: f64,
        los: &mut dyn FnMut(Vec3, Vec3) -> bool,
    ) {
        let reach = minf(LOOK_REACH, sight);
        let again = self.recheck * 0.25;
        for p in &mut self.places {
            if now - p.seen_at < again {
                continue;
            }
            if f64::from((p.at.x - eye.x).abs()) > reach
                || f64::from((p.at.z - eye.z).abs()) > reach
            {
                continue;
            }
            if sees(eye, forward, fov, reach, p.at + up(HEAD), los) {
                p.seen_at = now;
                p.heard_at = f64::NEG_INFINITY;
            }
        }
    }

    /// `heard(at, now, radius)`: a sound there makes what is near it worth another look.
    pub fn heard(&mut self, at: Vec3, now: f64, radius: f64) {
        for p in &mut self.places {
            if far(p.at, at) < radius {
                p.seen_at = f64::NEG_INFINITY;
                p.heard_at = now;
            }
        }
    }

    /// `next(from, now, claimed, stream, distance)`: the index of the place to look at next.
    pub fn next(
        &mut self,
        from: Vec3,
        now: f64,
        claimed: &[Vec3],
        stream: &mut Stream,
        distance: &mut dyn FnMut(Vec3, Vec3) -> f64,
    ) -> Option<usize> {
        loop {
            let mut best = None;
            let mut best_score = f64::NEG_INFINITY;
            for (i, p) in self.places.iter().enumerate() {
                if now - p.seen_at < self.recheck {
                    continue;
                }
                let d = far(p.at, from);
                let mut score = p.weight / (1.0 + d / 12.0);
                if now - p.heard_at < 20.0 {
                    score += 3.0 / (1.0 + d / 20.0);
                }
                for other in claimed {
                    let c = far(p.at, *other);
                    if c < 10.0 {
                        score *= 0.25 + c / 13.3;
                    }
                }
                score *= stream.next_range_f(0.85, 1.15);
                if score > best_score {
                    best_score = score;
                    best = Some(i);
                }
            }
            let i = best?;
            if distance(from, self.places[i].at).is_infinite() {
                // Unreachable from here: never picked again this round.
                self.places[i].seen_at = f64::INFINITY;
                continue;
            }
            return Some(i);
        }
    }
}

/// `GSBotHiding.SPREAD`: hiders keep this far (metres) apart.
pub const SPREAD: f64 = 12.0;

/// `GSBotHiding.choose`: an index into `spots`.
pub fn choose(
    spots: &[Spot],
    threats: &[Vec3],
    taken: &[Vec3],
    stream: &mut Stream,
    skill: f64,
    reachable: &mut dyn FnMut(Vec3) -> bool,
) -> Option<usize> {
    let crowd = maxf(threats.len() as f64, 1.0);
    let scores: Vec<f64> = spots
        .iter()
        .map(|s| {
            let mut score = (1.0 - s.exposure) * 3.0;
            for t in threats {
                score += minf(far(s.at, *t), 35.0) / 35.0 * 2.0 / crowd;
            }
            for o in taken {
                let d = far(s.at, *o);
                if d < SPREAD {
                    score -= (SPREAD - d) / SPREAD * 4.0;
                }
            }
            score
        })
        .collect();
    let mut order: Vec<usize> = (0..spots.len()).collect();
    sort_as_engine(&mut order, &mut |a, b| scores[a] > scores[b]);
    let depth =
        (lerpf(order.len() as f64 / 3.0, 2.0, clampf(skill, 0.0, 1.0)).round() as i64).max(1);
    let mut tries = 0;
    while tries < 24 && !order.is_empty() {
        tries += 1;
        let k = stream.next_range_i(0, depth.min(order.len() as i64) - 1) as usize;
        let i = order[k];
        if reachable(spots[i].at) {
            return Some(i);
        }
        order.remove(k);
    }
    None
}

/// How far a hider runs, and how near the threat it may end.
#[derive(Clone, Copy, Debug)]
pub struct Flee {
    pub within: f64,
    pub clear: f64,
}

impl Default for Flee {
    fn default() -> Self {
        Self {
            within: 25.0,
            clear: 9.0,
        }
    }
}

/// `GSBotHiding.flee_spot` (`head` its default 0.8): an index into `spots`.
#[allow(clippy::too_many_arguments)]
pub fn flee_spot(
    spots: &[Spot],
    me: Vec3,
    threat: Vec3,
    threat_eye: Vec3,
    taken: &[Vec3],
    rules: Flee,
    los: &mut dyn FnMut(Vec3, Vec3) -> bool,
) -> Option<usize> {
    let mut best = None;
    let mut best_score = f64::NEG_INFINITY;
    let away = Vec3::new(me.x - threat.x, 0.0, me.z - threat.z).normalized();
    for (i, s) in spots.iter().enumerate() {
        let from_me = far(s.at, me);
        if from_me > rules.within || from_me < 2.0 || far(s.at, threat) < rules.clear {
            continue;
        }
        let dir = Vec3::new(s.at.x - me.x, 0.0, s.at.z - me.z).normalized();
        let ahead = f64::from(dir.dot(away));
        // Never past the seeker to get there.
        if ahead < -0.2 || taken.iter().any(|o| far(s.at, *o) < 3.0) {
            continue;
        }
        let score = (1.0 - s.exposure) * 2.0 + ahead - from_me / rules.within;
        if score <= best_score || los(threat_eye, s.at + up(0.8)) {
            continue;
        }
        best_score = score;
        best = Some(i);
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(x: f32, exposure: f64) -> Spot {
        Spot {
            at: Vec3::new(x, 0.0, 0.0),
            exposure,
        }
    }

    #[test]
    fn a_place_out_of_reach_is_never_picked_again() {
        let mut s = Search::new([spot(2.0, 0.0), spot(40.0, 0.0)].into_iter(), 1.0);
        let mut stream = Stream::new(7, 0);
        let got = s.next(
            Vec3::new(0.0, 0.0, 0.0),
            0.0,
            &[],
            &mut stream,
            &mut |_, to| {
                if to.x < 10.0 { f64::INFINITY } else { 1.0 }
            },
        );
        assert_eq!(got, Some(1));
        assert_eq!(s.places[0].seen_at, f64::INFINITY);
    }

    #[test]
    fn a_hider_never_flees_past_the_seeker() {
        let spots = [spot(-12.0, 0.0), spot(12.0, 0.0)];
        let got = flee_spot(
            &spots,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(-3.0, 0.0, 0.0),
            Vec3::new(-3.0, 1.6, 0.0),
            &[],
            Flee::default(),
            &mut |_, _| false,
        );
        assert_eq!(got, Some(1));
    }
}
