//! Somebody a prop stands in the way of: a zombie held up by one tears at it, as at the game's own barricades.

use crate::field::{Field, Person};
use gs_sim_math::Vec3;

/// A prop lower than this is stepped over, in metres.
const LOW: f32 = 0.5;
/// How far past arm's length a prop still counts as touched.
const SLACK: f64 = 0.15;
/// The share of its pace somebody held up still makes, and how squarely they have to walk at the prop.
const HELD: f64 = 0.3;
const SQUARE: f64 = 0.6;
/// Seconds of standing against it before the first blow, and between two.
const PATIENCE: f64 = 0.2;
const SWING: f64 = 0.6;
/// Seconds at one prop after which they give up on it: one wedged in a doorway may never break.
const GIVE_UP: f64 = 120.0;
/// How many times as fast they forget that, away from every prop: a hop beside it does not start it over.
const FORGET: f64 = 4.0;

/// A prop in somebody's way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub id: usize,
    /// The point of it they stand at.
    pub at: Vec3,
    /// Level, from them to it.
    pub toward: Vec3,
}

/// The props still there, by where they stand along x, for one tick.
#[derive(Default)]
pub struct Ways {
    order: Vec<(f32, usize)>,
    widest: f32,
}

impl Ways {
    /// Takes the props as [`Field::seen`] or the last step left them.
    pub fn read(&mut self, field: &Field) {
        self.order.clear();
        self.widest = 0.0;
        for id in 0..field.len() {
            if field.is_gone(id) {
                continue;
            }
            let half = field.def(id).map_or(Vec3::default(), |d| d.half);
            self.widest = self.widest.max(half.length());
            self.order.push((field.motion(id).at.x, id));
        }
        self.order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The nearest prop within `radius` of somebody standing at `feet`, whatever its height.
    pub fn touching(&self, field: &Field, feet: Vec3, radius: f64, height: f64) -> Option<Bar> {
        self.nearest(field, feet, radius, height, |_, _, _| true)
    }

    /// The prop that holds up `person`, who wants to go at their `velocity` and really makes `real`. One that nobody can
    /// break or push is a wall, not a bar.
    pub fn barred(&self, field: &Field, person: &Person, real: Vec3) -> Option<Bar> {
        let wish = Vec3::new(person.velocity.x, 0.0, person.velocity.z);
        let pace = f64::from(wish.length());
        if pace < 0.3 {
            return None;
        }
        let ahead = wish.div_scalar(pace);
        if f64::from(real.dot(ahead)) > pace * HELD {
            return None;
        }
        let most = field.rules.push_mass_max;
        self.nearest(
            field,
            person.feet,
            person.radius,
            person.height,
            |id, top, toward| {
                let stays = field
                    .def(id)
                    .is_none_or(|d| d.health <= 0.0 && most > 0.0 && d.mass > most);
                !stays && top - person.feet.y >= LOW && f64::from(toward.dot(ahead)) >= SQUARE
            },
        )
    }

    fn nearest(
        &self,
        field: &Field,
        feet: Vec3,
        radius: f64,
        height: f64,
        wanted: impl Fn(usize, f32, Vec3) -> bool,
    ) -> Option<Bar> {
        let reach = radius + SLACK;
        let far = self.widest + reach as f32;
        let head = feet.y + height as f32;
        let first = self.order.partition_point(|p| p.0 < feet.x - far);
        let mut best: Option<(f64, Bar)> = None;
        for &(x, id) in &self.order[first..] {
            if x > feet.x + far {
                break;
            }
            let (now, half) = (field.motion(id), field.def(id)?.half);
            if (now.at.z - feet.z).abs() > far {
                continue;
            }
            let top = now.at.y + now.rise(half);
            if feet.y > top - 0.05 || head < now.at.y - now.rise(half) {
                continue;
            }
            let from = Vec3::new(feet.x, now.at.y.clamp(feet.y, head.max(feet.y)), feet.z);
            let at = now.nearest(half, from);
            let mut toward = Vec3::new(at.x - from.x, 0.0, at.z - from.z);
            let gap = f64::from(toward.length());
            if gap > reach || best.is_some_and(|(near, _)| near <= gap) {
                continue;
            }
            if gap < 0.01 {
                toward = Vec3::new(now.at.x - from.x, 0.0, now.at.z - from.z);
            }
            let toward = toward.normalized();
            if wanted(id, top, toward) {
                best = Some((gap, Bar { id, at, toward }));
            }
        }
        best.map(|(_, bar)| bar)
    }
}

/// How long somebody has stood at a prop. While they tear at it they do not walk, so what they want to do is only asked
/// again after each blow.
#[derive(Clone, Copy, Debug, Default)]
pub struct Siege {
    stood: f64,
    swing: f64,
    held: f64,
    on: Option<Bar>,
}

impl Siege {
    /// What they tear at now.
    pub fn on(&self) -> Option<Bar> {
        self.on
    }

    /// Whether it remembers a prop it stood at, near one or not.
    pub fn remembers(&self) -> bool {
        self.held > 0.0
    }

    /// One tick: `barred` is what holds them up, `near` whether they still touch what they tore at. True when a new
    /// blow falls.
    pub fn tick(&mut self, delta: f64, barred: Option<Bar>, near: bool) -> bool {
        if self.on.is_some() {
            self.held += delta;
            self.swing -= delta;
            if near && self.swing > 0.0 {
                return false;
            }
            self.on = None;
            // Straight into the next blow when it is still in the way.
            self.stood = if near { PATIENCE } else { 0.0 };
        }
        if !near {
            self.held = (self.held - delta * FORGET).max(0.0);
        }
        let Some(bar) = barred.filter(|_| self.held < GIVE_UP) else {
            self.stood = (self.stood - delta).max(0.0);
            return false;
        };
        self.stood += delta;
        if self.stood < PATIENCE {
            return false;
        }
        self.on = Some(bar);
        self.swing = SWING;
        true
    }
}

#[cfg(test)]
#[path = "way_tests.rs"]
mod tests;
