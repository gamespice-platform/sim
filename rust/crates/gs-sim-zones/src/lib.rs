//! Exact zone and brush-volume questions a tick asks for every player: which event a point is in
//! ([`CourseZones`]), which boxes a hull touches or a pair of feet stands on ([`HullVolumes`]) and
//! what they do to a rider ([`Rider`]), how a bot's ride goes ([`Ride`]), how far along a course's
//! line a point is ([`GuideLine`]).
//! Unlike `gs-sim-volumes`, a conservative prefilter, these are the rule itself, so they hold the
//! script's arithmetic to the bit: engine vectors are f32, script numbers and vector components
//! read by a script are f64.

mod guide;
mod rider;
mod rides;
#[cfg(test)]
mod tests;

pub use guide::GuideLine;
pub use rider::*;
pub use rides::{Ride, RideRules};

/// Nothing: the point is on the course.
pub const EVENT_NONE: u8 = 0;
/// In a goal zone.
pub const EVENT_GOAL: u8 = 1;
/// In a pit zone, or falling faster than the course allows.
pub const EVENT_PIT: u8 = 2;
/// Under the course's floor.
pub const EVENT_BELOW: u8 = 3;

/// A timer zone with an inside: a half-open box (low faces in, high faces out) or a closed sphere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zone {
    Box { from: [f32; 3], to: [f32; 3] },
    Sphere { centre: [f32; 3], radius: f64 },
}

impl Zone {
    pub fn contains(&self, p: [f32; 3]) -> bool {
        match self {
            Zone::Box { from, to } => (0..3).all(|a| p[a] >= from[a] && p[a] < to[a]),
            Zone::Sphere { centre, radius } => {
                let d = [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]];
                f64::from(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) <= radius * radius
            }
        }
    }
}

/// A course's goal and pit zones.
#[derive(Clone, Debug, Default)]
pub struct CourseZones {
    pub goals: Vec<Zone>,
    pub pits: Vec<Zone>,
    /// Downward speed past which a fall is a pit.
    pub stuck_fall: f64,
}

impl CourseZones {
    /// The event of a body at `p` moving at `velocity_y`: under `floor_y`, then falling too fast,
    /// then goals, then pits.
    pub fn event_of(&self, p: [f32; 3], velocity_y: f32, floor_y: f64) -> u8 {
        if f64::from(p[1]) < floor_y {
            EVENT_BELOW
        } else if f64::from(velocity_y) < -self.stuck_fall {
            EVENT_PIT
        } else if self.goals.iter().any(|z| z.contains(p)) {
            EVENT_GOAL
        } else if self.pits.iter().any(|z| z.contains(p)) {
            EVENT_PIT
        } else {
            EVENT_NONE
        }
    }
}

/// An engine AABB as it is, its size not made positive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hull {
    pub position: [f32; 3],
    pub size: [f32; 3],
}

impl Hull {
    fn end(&self, a: usize) -> f32 {
        self.position[a] + self.size[a]
    }

    /// `AABB.intersects`: faces that only meet do not touch.
    pub fn intersects(&self, other: &Hull) -> bool {
        !(0..3).any(|a| self.position[a] >= other.end(a) || self.end(a) <= other.position[a])
    }

    /// Whether `feet` are within `tolerance` of the top face and within `reach` of its sides.
    pub fn stood_on(&self, feet: [f32; 3], reach: f64, tolerance: f64) -> bool {
        let f = feet.map(f64::from);
        if (f[1] - f64::from(self.end(1))).abs() > tolerance {
            return false;
        }
        [0, 2].into_iter().all(|a| {
            f[a] > f64::from(self.position[a]) - reach && f[a] < f64::from(self.end(a)) + reach
        })
    }
}

/// One volume: touched by the hull, or stood on by the feet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    pub bounds: Hull,
    pub stand: bool,
    pub effect: Effect,
}

/// How many kinds of volume a map can hold: one bit each in [`HullVolumes::touches`].
pub const KINDS: usize = 32;

/// A map's volumes by kind; a kind and an index are the caller's own.
#[derive(Clone, Debug, Default)]
pub struct HullVolumes {
    kinds: Vec<Vec<Volume>>,
    pub tolerance: f64,
}

impl HullVolumes {
    pub fn clear(&mut self) {
        self.kinds.clear();
    }

    /// Adds a volume at the end of `kind`; false when there is no such kind.
    pub fn add(&mut self, kind: usize, volume: Volume) -> bool {
        if kind >= KINDS {
            return false;
        }
        if self.kinds.len() <= kind {
            self.kinds.resize_with(kind + 1, Vec::new);
        }
        self.kinds[kind].push(volume);
        true
    }

    pub fn len(&self) -> usize {
        self.kinds.iter().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The volumes of `kind`, in the order they were added.
    pub fn of(&self, kind: usize) -> &[Volume] {
        self.kinds.get(kind).map_or(&[], Vec::as_slice)
    }

    fn on(&self, v: &Volume, hull: &Hull, feet: [f32; 3], reach: f64) -> bool {
        if v.stand {
            v.bounds.stood_on(feet, reach, self.tolerance)
        } else {
            v.bounds.intersects(hull)
        }
    }

    /// One bit per kind with a volume this body touches or stands on.
    pub fn touches(&self, hull: &Hull, feet: [f32; 3], reach: f64) -> u32 {
        let mut bits = 0;
        for (kind, volumes) in self.kinds.iter().enumerate() {
            if volumes.iter().any(|v| self.on(v, hull, feet, reach)) {
                bits |= 1 << kind;
            }
        }
        bits
    }

    /// The first volume of `kind` this body touches or stands on.
    pub fn first_on(&self, kind: usize, hull: &Hull, feet: [f32; 3], reach: f64) -> Option<usize> {
        self.kinds
            .get(kind)?
            .iter()
            .position(|v| self.on(v, hull, feet, reach))
    }

    /// Every volume of `kind` the hull intersects, in order; those stood on are left out.
    pub fn hits(&self, kind: usize, hull: &Hull) -> Vec<i32> {
        let Some(volumes) = self.kinds.get(kind) else {
            return Vec::new();
        };
        volumes
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.stand && v.bounds.intersects(hull))
            .map(|(i, _)| i as i32)
            .collect()
    }
}
