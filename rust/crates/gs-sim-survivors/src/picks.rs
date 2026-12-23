//! What a stand-in may walk to or must step out of, and what a sentry aims at.

use crate::flat;
use gs_sim_math::Vec3;

/// Room left round a person at the keyboard, metres.
pub const PERSONAL_SPACE: f64 = 3.0;
/// A pickup this near the one last given up on is given up on too.
const IGNORE_REACH: f64 = 6.5;

/// Where `post` ends up once moved out of every human's space, as `_clear_of_humans`.
fn clear_of_humans(mut post: Vec3, humans: &[Vec3], seat: f64) -> Vec3 {
    for at in humans {
        let off = Vec3::new(post.x - at.x, 0.0, post.z - at.z);
        let gap = f64::from(off.length());
        if gap >= PERSONAL_SPACE {
            continue;
        }
        let dir = if gap > 0.1 {
            off.normalized()
        } else {
            let turn = seat * 2.39996;
            Vec3::new(turn.cos() as f32, 0.0, turn.sin() as f32)
        };
        post = Vec3::new(at.x, post.y, at.z) + dir.scale(PERSONAL_SPACE);
    }
    post
}

/// A stand-in's search for something to pick up.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub feet: Vec3,
    pub reach: f64,
    /// The entry it already goes for, kept past `reach`.
    pub kept: i64,
    pub ignore: i64,
    pub ignore_at: Vec3,
    pub seat: f64,
    pub points: i64,
}

/// The pickups lying in the map, in the caller's order, and the humans' feet.
#[derive(Default)]
pub struct Picks {
    ids: Vec<i64>,
    at: Vec<Vec3>,
    price: Vec<i64>,
    humans: Vec<Vec3>,
}

impl Picks {
    pub fn load(&mut self, ids: &[i64], at: Vec<Vec3>, price: &[i64], humans: Vec<Vec3>) {
        let n = ids.len().min(at.len()).min(price.len());
        self.ids = ids[..n].to_vec();
        self.at = at;
        self.at.truncate(n);
        self.price = price[..n].to_vec();
        self.humans = humans;
    }

    /// The ids `_best_pick` has to ask its own rules about, in order: near enough, not given up on, not at a person's
    /// feet and affordable. The caller still drops one farther than the best it has found.
    pub fn candidates(&self, ask: &Ask) -> Vec<i64> {
        let mut out = Vec::new();
        for ((id, at), price) in self.ids.iter().zip(&self.at).zip(&self.price) {
            let gap = f64::from(at.distance_to(ask.feet));
            if *id == ask.ignore || f64::from(at.distance_to(ask.ignore_at)) < IGNORE_REACH {
                continue;
            }
            if (gap > ask.reach && *id != ask.kept) || *price > ask.points {
                continue;
            }
            let moved = clear_of_humans(*at, &self.humans, ask.seat) - *at;
            if moved.length_squared() > 0.0 {
                continue;
            }
            out.push(*id);
        }
        out
    }
}

/// Puddles that hurt, in the caller's order.
#[derive(Default)]
pub struct Areas {
    rows: Vec<(Vec3, f64)>,
}

impl Areas {
    pub fn load(&mut self, at: impl Iterator<Item = Vec3>, radius: &[f64]) {
        self.rows.clear();
        self.rows.extend(at.zip(radius.iter().copied()));
    }

    /// The first area whose radius and half a metre more reaches `feet`, looked at from above; -1 for none.
    pub fn first(&self, feet: Vec3) -> i64 {
        self.rows
            .iter()
            .position(|(at, radius)| f64::from(flat(feet.x - at.x, feet.z - at.z)) < radius + 0.5)
            .map_or(-1, |i| i as i64)
    }
}

/// The points at least `least` and at most `most` from `from`, nearest first, a tie in the caller's order: what
/// `GSSentry._pick` would settle on is the first of them that can be seen.
pub fn nearest_first(points: &[Vec3], from: Vec3, least: f64, most: f64) -> Vec<i32> {
    let mut rows: Vec<(f32, i32)> = points
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            let d = f64::from(p.distance_to(from));
            d <= most && d >= least
        })
        .map(|(i, p)| ((from - *p).length_squared(), i as i32))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, i)| i).collect()
}
