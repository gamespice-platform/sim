//! What a bot walking a path asks every tick, to the bit of the script (mg-wipeout's `_next_point`,
//! `_into_teleport` and the box test of its `_kill_ahead`). The lists are written when they change.

use gs_sim_math::Vec3;

use crate::{add, sub};

/// A path point is behind a bot nearer than this flat and [`HEIGHT`] in height.
const REACHED: f64 = 0.6;
const HEIGHT: f64 = 1.0;
/// A teleport is walked into when it leads somewhere (`HOP`), starts near the feet and ends at the target.
const HOP: f64 = 3.0;
const START: f64 = 2.0;
const END: f64 = 1.0;
/// A leg is on the path when a point of it is this near its end, flat and in height.
const LEG_END: f64 = 0.6;
const LEG_HEIGHT: f64 = 1.0;
/// A hurt box starting further than this over the feet is walked under.
const HEADROOM: f64 = 2.0;

/// `Vector2(a.x - b.x, a.z - b.z).length()`.
#[inline]
fn flat(a: Vec3, b: Vec3) -> f64 {
    let d = sub(a, b);
    f64::from((d.x * d.x + d.z * d.z).sqrt())
}

/// One bot's path, the teleports it can take and the boxes that hurt it.
#[derive(Clone, Debug, Default)]
pub struct Walk {
    path: Vec<Vec3>,
    teleports: Vec<(Vec3, Vec3)>,
    /// Low and high corners.
    boxes: Vec<(Vec3, Vec3)>,
}

impl Walk {
    pub fn set_path(&mut self, path: Vec<Vec3>) {
        self.path = path;
    }

    /// False, changing nothing, for lists of two lengths.
    pub fn set_teleports(&mut self, from: &[Vec3], to: &[Vec3]) -> bool {
        if from.len() != to.len() {
            return false;
        }
        self.teleports = from.iter().copied().zip(to.iter().copied()).collect();
        true
    }

    /// Boxes by corner and size. False, changing nothing, for lists of two lengths.
    pub fn set_boxes(&mut self, at: &[Vec3], size: &[Vec3]) -> bool {
        if at.len() != size.len() {
            return false;
        }
        self.boxes = at
            .iter()
            .zip(size)
            .map(|(a, s)| (*a, add(*a, *s)))
            .collect();
        true
    }

    /// The first point of the path not yet reached.
    pub fn next_point(&self, feet: Vec3) -> Option<Vec3> {
        self.path.iter().copied().find(|p| {
            flat(*p, feet) > REACHED || (f64::from(p.y) - f64::from(feet.y)).abs() > HEIGHT
        })
    }

    /// Whether the path passes within `LEG_END` of `to` along the ground and `LEG_HEIGHT` in height: a leg ending there is used.
    pub fn path_uses(&self, to: Vec3) -> bool {
        self.path.iter().any(|p| {
            flat(*p, to) < LEG_END && (f64::from(p.y) - f64::from(to.y)).abs() < LEG_HEIGHT
        })
    }

    /// The first teleport that starts beside `feet` and ends at `target`. One whose start is not finite never is.
    pub fn teleport_at(&self, target: Vec3, feet: Vec3) -> Option<usize> {
        self.teleports.iter().position(|(from, to)| {
            f64::from(from.distance_to(target)) > HOP
                && flat(*from, feet) < START
                && f64::from(to.distance_to(target)) < END
        })
    }

    /// The boxes over or under `probe` that do not start over the head of a body at `feet`, in order.
    pub fn hurt_at(&self, feet: Vec3, probe: Vec3) -> Vec<i32> {
        let head = f64::from(feet.y) + HEADROOM;
        (0i32..)
            .zip(&self.boxes)
            .filter(|(_, (low, high))| {
                !(probe.x < low.x
                    || probe.x > high.x
                    || probe.z < low.z
                    || probe.z > high.z
                    || f64::from(low.y) > head)
            })
            .map(|(i, _)| i)
            .collect()
    }
}
