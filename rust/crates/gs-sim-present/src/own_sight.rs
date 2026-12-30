//! The sight a gun's model was made with, read off its mesh from behind: an aperture looked through at its middle, or a
//! front post over a lower notch.

use crate::sight_mesh::{Sweep, sweep};
use gs_sim_math::Vec3;

/// Where the gun's front part starts, as a fraction of its length: the first thing hit from behind past it is a front post.
const FRONT_FROM: f64 = 0.55;
/// How far past the sight's top a height must see (fraction of length) to be an aperture, not a sloped face.
const SEES_PAST: f64 = 0.15;
/// How far under the rear sight's top an aperture is looked for, and how deep the whole sweep goes (fractions of length).
const APERTURE_DEPTH: f64 = 0.15;
const SWEEP_DEPTH: f64 = 0.35;
const STEPS: usize = 700;

/// A sight in the forward, side and up frame of the sweep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnSight {
    pub aperture: bool,
    pub post: bool,
    pub y: f64,
    pub s: f64,
    pub front_t: f64,
    pub back_t: f64,
}

/// The sight of the triangles `corners` looked along `forward`; `None` when they show no notch, aperture or post.
pub fn own_sight(corners: &[Vec3], forward: Vec3, side: Vec3) -> Option<OwnSight> {
    conclude(&sweep(corners, forward, side, STEPS, SWEEP_DEPTH)?)
}

fn conclude(swept: &Sweep) -> Option<OwnSight> {
    let hits = &swept.hits;
    let length = swept.t_max - swept.t_min;
    let dy = SWEEP_DEPTH * length / hits.len() as f64;
    let height = |at: f64| swept.y_max - dy * (at + 0.5);
    let top = hits.iter().position(|h| h.is_finite())?;
    let t0 = f64::from(hits[top]);
    let in_front = t0 > swept.t_min + FRONT_FROM * length;
    let band = band_of(
        hits,
        top,
        t0 + SEES_PAST * length,
        APERTURE_DEPTH * length / dy,
    );
    let Some((first, last)) = band else {
        // First hit in the front with nothing seen past it below: a post, over a lower notch or rear sight.
        return in_front.then(|| OwnSight {
            aperture: false,
            post: true,
            y: height(top as f64),
            s: swept.centre,
            front_t: t0,
            back_t: swept.t_min,
        });
    };
    // A ring or frame: heights under its top that see well past it, closed below, looked through at the middle.
    let mid = (first + last) as f64 * 0.5;
    let mut found = OwnSight {
        aperture: true,
        post: false,
        y: height(mid),
        s: swept.centre,
        front_t: if in_front { t0 } else { swept.t_max },
        back_t: swept.t_min,
    };
    if let Some(j) = (first..=last).find(|j| hits[*j].is_finite()) {
        // A post filling the ring from its top hides its own tip: no sight picture, so the written aim stands.
        if j == first {
            return None;
        }
        if (j as f64 - mid).abs() <= (last - first) as f64 * 0.25 {
            found.post = true;
            found.y = height(j as f64);
            found.front_t = f64::from(hits[j]);
        }
    }
    Some(found)
}

/// The first run of heights under `top` whose hit lies past `past`, closed below within `depth` steps.
fn band_of(hits: &[f32], top: usize, past: f64, depth: f64) -> Option<(usize, usize)> {
    let mut first = None;
    for (i, hit) in hits.iter().enumerate().skip(top + 1) {
        if (i - top) as f64 > depth {
            break;
        }
        let beyond = f64::from(*hit) > past;
        match first {
            None if beyond => first = Some(i),
            Some(from) if !beyond => return (i - 1 - from >= 2).then_some((from, i - 1)),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const INF: f32 = f32::INFINITY;

    /// A gun one metre long whose heights hit at `runs`' `(how many, distance)`, open below.
    fn swept(runs: &[(usize, f32)]) -> Sweep {
        let mut hits: Vec<f32> = runs
            .iter()
            .flat_map(|(n, t)| std::iter::repeat_n(*t, *n))
            .collect();
        hits.resize(STEPS, INF);
        Sweep {
            t_min: 0.0,
            t_max: 1.0,
            centre: 0.0,
            y_max: 0.0,
            hits,
        }
    }

    #[test]
    fn a_front_post_over_a_lower_notch() {
        let found = conclude(&swept(&[(4, INF), (30, 0.9), (400, 0.1)])).unwrap();
        assert!(!found.aperture && found.post);
        assert_eq!(found.front_t, f64::from(0.9f32));
        assert_eq!(found.y, -(SWEEP_DEPTH / STEPS as f64) * 4.5);
    }

    #[test]
    fn a_ring_with_its_post_in_the_middle() {
        let found = conclude(&swept(&[(10, 0.1), (20, INF), (21, 0.9), (200, 0.1)])).unwrap();
        assert!(found.aperture && found.post);
        assert_eq!(found.front_t, f64::from(0.9f32));
    }

    #[test]
    fn an_empty_ring_is_looked_through_at_its_middle() {
        let found = conclude(&swept(&[(10, 0.1), (21, INF), (200, 0.1)])).unwrap();
        assert!(found.aperture && !found.post);
        assert_eq!(found.front_t, 1.0);
        assert_eq!(found.y, -(SWEEP_DEPTH / STEPS as f64) * 20.5);
    }

    #[test]
    fn a_plain_top_or_a_filled_ring_shows_none() {
        assert_eq!(conclude(&swept(&[(300, 0.1)])), None);
        assert_eq!(conclude(&swept(&[(10, 0.1), (20, 0.9), (200, 0.1)])), None);
        assert_eq!(conclude(&swept(&[])), None);
    }
}
