//! A parity audit of [`MirrorWorld`]'s primitive queries against another space's answers.
//!
//! The engine's space stays the one that answers; every `cast_motion`, `get_rest_info` and
//! `intersect_shape` it gives is asked of the mirror too, with the same capsule and mask, and the
//! two answers compared. A replay through it says which primitive parts first and where, without
//! the motor's state drifting apart as it does when the mirror answers.

use std::sync::Arc;

use crate::mirror_world::MirrorWorld;
use crate::{Contact, Space, Vec3};

/// How many disagreements keep their details.
const KEEP: usize = 16;

/// Calls and disagreements per primitive, and the first few disagreements.
#[derive(Clone, Debug, Default)]
pub struct AuditStats {
    pub casts: u64,
    pub cast_diff: u64,
    pub rests: u64,
    /// One answered and the other not.
    pub rest_presence: u64,
    /// Both answered, the normals apart by more than 1e-4.
    pub rest_normal: u64,
    /// Both answered with the same normal, the depth along it (`n . (point - at)`) apart by more
    /// than 1e-5.
    pub rest_depth: u64,
    pub overlaps: u64,
    pub overlap_diff: u64,
    pub first: Vec<String>,
}

/// The mirror beside a space: the capsule and mask as the body last set them.
#[derive(Debug)]
pub struct Audit {
    world: Arc<MirrorWorld>,
    radius: f32,
    height: f32,
    mask: i64,
    pub stats: AuditStats,
}

fn near(a: Vec3, b: Vec3, eps: f32) -> bool {
    (a - b).length() <= eps
}

impl Audit {
    pub fn new(world: Arc<MirrorWorld>) -> Audit {
        Audit {
            world,
            radius: 0.0,
            height: 0.0,
            mask: -1,
            stats: AuditStats::default(),
        }
    }

    pub fn set_radius(&mut self, radius: f32) {
        self.radius = radius;
    }

    pub fn set_height(&mut self, height: f32) {
        self.height = height;
    }

    pub fn set_mask(&mut self, mask: i64) {
        self.mask = mask;
    }

    fn probe(&self) -> impl Space + '_ {
        let mut p = self.world.probe();
        p.set_radius(self.radius);
        p.set_height(self.height);
        p.set_mask(self.mask);
        p
    }

    fn keep(&mut self, line: String) {
        if self.stats.first.len() < KEEP {
            self.stats.first.push(line);
        }
    }

    /// `engine` is the space's `cast_motion` answer from `from` along `motion`.
    pub fn cast(&mut self, from: Vec3, motion: Vec3, engine: Option<(f32, f32)>) {
        self.stats.casts += 1;
        let mirror = self.probe().cast(from, motion);
        let same = match (engine, mirror) {
            (Some(a), Some(b)) => (a.0 - b.0).abs() <= 1e-6 && (a.1 - b.1).abs() <= 1e-6,
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same {
            self.stats.cast_diff += 1;
            let line = format!(
                "cast from {from:?} motion {motion:?} r {} h {} mask {}: engine {engine:?} mirror {mirror:?}",
                self.radius, self.height, self.mask
            );
            self.keep(line);
        }
    }

    /// `engine` is the space's `get_rest_info` answer at `at`.
    pub fn rest(&mut self, at: Vec3, engine: Option<Contact>) {
        self.stats.rests += 1;
        let mirror = self.probe().rest(at);
        let kind = match (engine, mirror) {
            (None, None) => return,
            (Some(a), Some(b)) if !near(a.normal, b.normal, 1e-4) => "normal",
            (Some(a), Some(b))
                if (a.normal.dot(a.point - at) - b.normal.dot(b.point - at)).abs() > 1e-5 =>
            {
                "depth"
            }
            (Some(_), Some(_)) => return,
            _ => "presence",
        };
        match kind {
            "normal" => self.stats.rest_normal += 1,
            "depth" => self.stats.rest_depth += 1,
            _ => self.stats.rest_presence += 1,
        }
        let line = format!(
            "rest {kind} at {at:?} r {} h {} mask {}: engine {engine:?} mirror {mirror:?}",
            self.radius, self.height, self.mask
        );
        self.keep(line);
    }

    /// `engine` is the space's `intersect_shape` answer at `at`.
    pub fn overlap(&mut self, at: Vec3, engine: bool) {
        self.stats.overlaps += 1;
        let mirror = self.probe().overlap(at);
        if mirror != engine {
            self.stats.overlap_diff += 1;
            let line = format!(
                "overlap at {at:?} r {} h {} mask {}: engine {engine} mirror {mirror}",
                self.radius, self.height, self.mask
            );
            self.keep(line);
        }
    }
}
