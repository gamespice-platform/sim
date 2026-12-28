//! What a server asks of a course every tick, to the bit of the script it replaces (mg-wipeout's `in_kill`,
//! `teleport_at`, `checkpoint_at`, `in_finish` and its bots' `_leg_at`): which turned box of a group holds each
//! runner ([`ZoneSet`]), and which leg starts under a bot and lies on its path ([`LegSet`]);
//! where its moving pieces and tiles are on a tick ([`Deck`]), how the parts that hang from them move
//! ([`Motion`]), and a bot's next path point ([`Walk`]).
//! A vector's arithmetic is `f32` in the engine's order; a component the script reads widens to `f64`.

use gs_sim_math::Vec3;

mod deck;
mod motion;
mod route;
#[cfg(test)]
mod tests;
mod walk;

pub use deck::{Cell, Change, Deck, Kind, Pace, Tiles};
pub use motion::{Motion, Pose, Slats};
pub use route::{Point, Route, Way};
pub use walk::Walk;

/// Groups a set takes: a caller's typo must not allocate without bound.
pub const MAX_GROUPS: usize = 64;

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x - b.x, a.y - b.y, a.z - b.z)
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x + b.x, a.y + b.y, a.z + b.z)
}

/// The index of `group`, when a set can hold it.
fn slot(group: i64) -> Option<usize> {
    usize::try_from(group).ok().filter(|g| *g < MAX_GROUPS)
}

/// A box turned round `at`: a point is inside when `inverse * (point - at)` lies within `low..=high`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    /// The rows of the inverse of the box's basis, as the engine computed it.
    pub inverse: [Vec3; 3],
    pub at: Vec3,
    pub low: [f64; 3],
    pub high: [f64; 3],
}

impl Zone {
    /// Whether `point` is inside, faces included; a coordinate that is no number never is.
    pub fn holds(&self, point: Vec3) -> bool {
        let d = sub(point, self.at);
        (0..3).all(|a| {
            let c = f64::from(self.inverse[a].dot(d));
            c >= self.low[a] && c <= self.high[a]
        })
    }
}

#[derive(Clone, Debug, Default)]
struct Group {
    lift: Vec3,
    zones: Vec<Zone>,
}

/// A course's zones by group, each group in the order it was written.
#[derive(Clone, Debug, Default)]
pub struct ZoneSet {
    groups: Vec<Group>,
}

impl ZoneSet {
    pub fn clear(&mut self) {
        self.groups.clear();
    }

    fn group_mut(&mut self, group: i64) -> Option<&mut Group> {
        let g = slot(group)?;
        if self.groups.len() <= g {
            self.groups.resize_with(g + 1, Group::default);
        }
        self.groups.get_mut(g)
    }

    /// Adds `zone` to `group`; false for a group out of range.
    pub fn add(&mut self, group: i64, zone: Zone) -> bool {
        self.group_mut(group).map(|g| g.zones.push(zone)).is_some()
    }

    /// What is added to a point before `group` is asked (a runner's middle over its feet).
    pub fn set_lift(&mut self, group: i64, lift: Vec3) -> bool {
        self.group_mut(group).map(|g| g.lift = lift).is_some()
    }

    pub fn count(&self, group: i64) -> usize {
        slot(group)
            .and_then(|g| self.groups.get(g))
            .map_or(0, |g| g.zones.len())
    }

    /// The first zone of `group` holding `point`, or -1.
    pub fn first(&self, group: i64, point: Vec3) -> i32 {
        let Some(g) = slot(group).and_then(|g| self.groups.get(g)) else {
            return -1;
        };
        let probe = add(point, g.lift);
        g.zones
            .iter()
            .position(|z| z.holds(probe))
            .map_or(-1, |i| i as i32)
    }

    /// [`Self::first`] for every point and group: `groups.len()` answers a point, points in order.
    pub fn first_in(&self, points: &[Vec3], groups: &[i32]) -> Vec<i32> {
        let mut out = Vec::with_capacity(points.len() * groups.len());
        for p in points {
            out.extend(groups.iter().map(|g| self.first(i64::from(*g), *p)));
        }
        out
    }
}

/// How near a path point must be to a leg's end, flat and in height, for the path to take the leg.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// Flat distance from the body to a leg's start, exclusive.
    pub start: f64,
    /// Flat distance from a path point to a leg's end, exclusive.
    pub end: f64,
    /// Height difference allowed at both, exclusive.
    pub height: f64,
}

/// A bot's special legs (hops, ladders) by group: where each starts and ends.
#[derive(Clone, Debug, Default)]
pub struct LegSet {
    groups: Vec<Vec<(Vec3, Vec3)>>,
}

impl LegSet {
    pub fn clear(&mut self) {
        self.groups.clear();
    }

    /// Replaces the legs of `group`; false, with nothing changed, for lists of two lengths or a group out of range.
    pub fn set(&mut self, group: i64, from: &[Vec3], to: &[Vec3]) -> bool {
        let Some(g) = slot(group).filter(|_| from.len() == to.len()) else {
            return false;
        };
        if self.groups.len() <= g {
            self.groups.resize_with(g + 1, Vec::new);
        }
        self.groups[g] = from.iter().copied().zip(to.iter().copied()).collect();
        true
    }

    pub fn count(&self, group: i64) -> usize {
        slot(group)
            .and_then(|g| self.groups.get(g))
            .map_or(0, Vec::len)
    }

    /// The first leg of `group`, from index `since` on, that starts within reach of `feet` and ends at a point of
    /// `path`, or -1.
    pub fn leg_at(&self, group: i64, feet: Vec3, path: &[Vec3], reach: Reach, since: i64) -> i32 {
        let Some(legs) = slot(group).and_then(|g| self.groups.get(g)) else {
            return -1;
        };
        let skip = usize::try_from(since).unwrap_or(0);
        legs.iter()
            .enumerate()
            .skip(skip)
            .find(|(_, (from, to))| near_start(*from, feet, reach) && takes(path, *to, reach))
            .map_or(-1, |(i, _)| i as i32)
    }
}

/// The script's `dx * dx + dz * dz < reach * reach and absf(dy) < height`, in its `f64`.
fn near_start(from: Vec3, feet: Vec3, reach: Reach) -> bool {
    let dx = f64::from(from.x) - f64::from(feet.x);
    let dz = f64::from(from.z) - f64::from(feet.z);
    dx * dx + dz * dz < reach.start * reach.start
        && (f64::from(from.y) - f64::from(feet.y)).abs() < reach.height
}

/// Whether a point of `path` is at `to`: the script's `Vector2(..).length()`, so the flat distance is `f32`.
fn takes(path: &[Vec3], to: Vec3, reach: Reach) -> bool {
    path.iter().any(|p| {
        let x = (f64::from(p.x) - f64::from(to.x)) as f32;
        let z = (f64::from(p.z) - f64::from(to.z)) as f32;
        f64::from((x * x + z * z).sqrt()) < reach.end
            && (f64::from(p.y) - f64::from(to.y)).abs() < reach.height
    })
}
