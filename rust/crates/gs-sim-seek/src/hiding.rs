//! The stand-ins' shared looks over the map and each other: game-prop-hunt's `_watch_for_hunters`,
//! `_kin_count` over every prop, and the pool `_pick_spot` hands to gs-bot, in the script's order.

use gs_sim_math::Vec3;

/// The first of `heads` nearer than `sight` to `eye` with a clear line, or -1.
pub fn first_seen(
    eye: Vec3,
    heads: &[Vec3],
    sight: f64,
    mut clear: impl FnMut(Vec3, Vec3) -> bool,
) -> i64 {
    heads
        .iter()
        .position(|head| f64::from(eye.distance_to(*head)) < sight && clear(eye, *head))
        .map_or(-1, |i| i as i64)
}

/// For each of `at`, how many (itself too) share its kind within `radius`.
pub fn kin(at: &[Vec3], kinds: &[i32], radius: f64) -> Vec<i32> {
    at.iter()
        .zip(kinds)
        .map(|(here, kind)| {
            at.iter()
                .zip(kinds)
                .filter(|(there, other)| {
                    *other == kind && f64::from(there.distance_to(*here)) < radius
                })
                .count() as i32
        })
        .collect()
}

/// One surveyed hiding place.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub at: Vec3,
    pub prop: i32,
    pub kind: i32,
    pub kin: i32,
    pub exposure: f64,
    /// How tucked in an annotated place is; `None` for a surveyed one.
    pub enclosure: Option<f64>,
}

impl Spot {
    /// `fit`: 0 for a piece alone, 1 among `full` of its kind.
    pub fn fit(&self, full: i64) -> f64 {
        ((i64::from(self.kin) - 1) as f64 / (full - 1) as f64).clamp(0.0, 1.0)
    }

    /// What gs-bot weighs as exposure: seen, out of place, and out in the open.
    pub fn scored(&self, full: i64) -> f64 {
        match self.enclosure {
            Some(enclosure) => {
                self.exposure * 0.3 + (1.0 - self.fit(full)) * 0.3 + (1.0 - enclosure) * 0.4
            }
            None => self.exposure * 0.5 + (1.0 - self.fit(full)) * 0.5,
        }
    }
}

/// What a stand-in asks of the places.
pub struct Want<'a> {
    pub at: Vec3,
    /// Only places from 2 m to this far; infinite for any.
    pub near: f64,
    /// Only this kind of piece; negative for any.
    pub kind: i32,
    /// Pieces it has given up on.
    pub bad: &'a [i32],
    /// At first only annotated places among their kind.
    pub snug: bool,
}

/// The places `want` allows, in order: the snug ones when there are six, else all.
pub fn pool(spots: &[Spot], want: &Want, out: &mut Vec<i32>) {
    let mut snug = want.snug;
    loop {
        out.clear();
        for (i, spot) in spots.iter().enumerate() {
            if snug && (spot.kin < 3 || spot.enclosure.unwrap_or(0.0) < 0.25) {
                continue;
            }
            if want.bad.contains(&spot.prop) {
                continue;
            }
            if want.near < f64::INFINITY {
                let d = f64::from(spot.at.distance_to(want.at));
                if d > want.near || d < 2.0 {
                    continue;
                }
            }
            if want.kind >= 0 && spot.kind != want.kind {
                continue;
            }
            out.push(i as i32);
        }
        if out.len() >= 6 || !snug {
            return;
        }
        snug = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x(x: f32) -> Vec3 {
        Vec3::new(x, 0.0, 0.0)
    }

    #[test]
    fn the_first_clear_head_in_range_is_seen() {
        let heads = [x(50.0), x(3.0), x(4.0)];
        assert_eq!(first_seen(x(0.0), &heads, 20.0, |_, _| true), 1);
        assert_eq!(first_seen(x(0.0), &heads, 20.0, |_, to| to.x > 3.5), 2);
        assert_eq!(first_seen(x(0.0), &heads, 2.0, |_, _| true), -1);
    }

    #[test]
    fn kin_counts_itself_and_its_kind_in_reach() {
        let at = [x(0.0), x(1.0), x(1.5), x(9.0)];
        assert_eq!(kin(&at, &[0, 0, 1, 0], 3.5), vec![2, 2, 1, 1]);
    }

    fn place(at: f32, prop: i32, kin: i32) -> Spot {
        Spot {
            at: x(at),
            prop,
            kind: prop % 2,
            kin,
            exposure: 0.5,
            enclosure: Some(0.5),
        }
    }

    #[test]
    fn a_pool_is_snug_only_when_six_are() {
        let mut spots: Vec<Spot> = (0..6).map(|i| place(i as f32, i, 3)).collect();
        spots.push(place(6.0, 6, 1));
        let want = |snug, bad| Want {
            at: x(0.0),
            near: f64::INFINITY,
            kind: -1,
            bad,
            snug,
        };
        let mut out = Vec::new();
        pool(&spots, &want(true, &[]), &mut out);
        assert_eq!(out, vec![0, 1, 2, 3, 4, 5]);
        pool(&spots, &want(true, &[0]), &mut out);
        assert_eq!(out, vec![1, 2, 3, 4, 5, 6], "five snug: all but the bad");
        let near = Want {
            near: 5.0,
            kind: 1,
            ..want(false, &[])
        };
        pool(&spots, &near, &mut out);
        assert_eq!(out, vec![3, 5], "from 2 m to 5 m, of the kind");
    }

    #[test]
    fn a_place_is_scored_by_company_and_cover() {
        let spot = place(0.0, 0, 3);
        assert!((spot.fit(5) - 0.5).abs() < 1e-12);
        assert!((spot.scored(5) - (0.15 + 0.15 + 0.2)).abs() < 1e-12);
        let bare = Spot {
            enclosure: None,
            ..spot
        };
        assert!((bare.scored(5) - 0.5).abs() < 1e-12);
    }
}
