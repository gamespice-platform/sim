//! gs-trail's worn ribbons (`GSTrailEmitter`, `GSTrailEmitter2D`, `GSTrailRibbon.strip`): one wearer's points, their
//! times and the clock, and the strip they make. Clocks, widths and fades are `f64` where the script holds a float;
//! ages and vectors are `f32`, in the engine's order.

use crate::ribbon::Vertex;
use gs_sim_math::{Vec3, clampf, maxf};

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);

/// What decides which points are kept. Distances are in world units.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rules {
    /// Seconds a point lives.
    pub lifetime: f64,
    /// Least distance between two points.
    pub min_step: f64,
    /// A jump longer than this starts the ribbon again; 0 never does.
    pub teleport: f64,
    /// Most points kept; 0 is unlimited.
    pub max_points: i64,
}

/// How the strip looks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    pub width: f64,
    /// Seconds the fade runs over.
    pub fade: f64,
    pub lift: f64,
    pub color: [f32; 4],
}

/// One wearer's ribbon, oldest point first.
#[derive(Default)]
pub struct Worn {
    points: Vec<Vec3>,
    times: Vec<f64>,
    clock: f64,
    dirty: bool,
}

impl Worn {
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    pub fn times(&self) -> &[f64] {
        &self.times
    }

    pub fn clock(&self) -> f64 {
        self.clock
    }

    pub fn clear(&mut self) {
        self.points.clear();
        self.times.clear();
        self.dirty = true;
    }

    /// Whether the points changed since the last call.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Advances the clock and drops what is older than `lifetime`.
    pub fn age(&mut self, delta: f64, lifetime: f64) {
        self.clock += delta;
        let old = self
            .times
            .iter()
            .take_while(|&&t| self.clock - t > lifetime)
            .count();
        if old > 0 {
            self.points.drain(..old);
            self.times.drain(..old);
            self.dirty = true;
        }
    }

    /// Records `at` when it is far enough from the newest point. `step_after_jump` is the 2D emitter's order: the step
    /// is measured before a jump clears the ribbon, so a jump under `min_step` records nothing.
    pub fn record(&mut self, at: Vec3, rules: &Rules, step_after_jump: bool) {
        let mut moved = self.newest(at);
        if rules.teleport > 0.0 && !self.points.is_empty() && moved > rules.teleport {
            self.clear();
            if !step_after_jump {
                moved = f64::INFINITY;
            }
        }
        if moved >= rules.min_step {
            self.points.push(at);
            self.times.push(self.clock);
            if rules.max_points > 0 && self.points.len() as i64 > rules.max_points {
                self.points.remove(0);
                self.times.remove(0);
            }
            self.dirty = true;
        }
    }

    /// Distance from the newest point to `at`, infinite with no points.
    pub fn newest(&self, at: Vec3) -> f64 {
        self.points
            .last()
            .map_or(f64::INFINITY, |p| f64::from(p.distance_to(at)))
    }

    /// `GSTrailRibbon.strip` over the points, two vertices each, facing `eye` when there is one. Empty under two points.
    pub fn strip(&self, look: &Look, eye: Option<Vec3>, out: &mut Vec<Vertex>) {
        out.clear();
        let n = self.points.len();
        if n < 2 {
            return;
        }
        let lift = UP.scale(look.lift);
        for (i, (&point, &time)) in self.points.iter().zip(&self.times).enumerate() {
            let p = point + lift;
            let dir = (self.points[(i + 1).min(n - 1)] + lift)
                - (self.points[i.saturating_sub(1)] + lift);
            let mut side = dir.cross(eye.map_or(UP, |e| e - p));
            if f64::from(side.length_squared()) < 0.000_001 {
                side = dir.cross(RIGHT);
            }
            let side = side.normalized().scale(look.width * 0.5);
            let age = (self.clock - time) as f32;
            let life = clampf(1.0 - f64::from(age) / maxf(look.fade, 0.001), 0.0, 1.0) as f32;
            let u = (1.0 - i as f64 / (n - 1) as f64) as f32;
            let [r, g, b, a] = look.color;
            let color = [r, g, b, (f64::from(a) * f64::from(life)) as f32];
            for (v, at) in [(0.0, p - side), (1.0, p + side)] {
                out.push(Vertex {
                    color,
                    uv: [u, v],
                    at,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        lifetime: 1.0,
        min_step: 0.5,
        teleport: 12.0,
        max_points: 3,
    };

    fn at(x: f32) -> Vec3 {
        Vec3::new(x, 0.0, 0.0)
    }

    #[test]
    fn points_follow_the_rules() {
        let mut w = Worn::default();
        for x in [0.0, 0.2, 1.0, 2.0, 3.0] {
            w.record(at(x), &RULES, false);
        }
        assert_eq!(w.points(), &[at(1.0), at(2.0), at(3.0)]);
        w.record(at(100.0), &RULES, false);
        assert_eq!(w.points(), &[at(100.0)]);
        w.age(1.5, 1.0);
        assert!(w.points().is_empty());
    }

    #[test]
    fn the_head_is_the_newest_point_and_ages_fade() {
        let (mut w, mut out) = (Worn::default(), Vec::new());
        w.record(at(0.0), &RULES, false);
        w.age(0.5, 1.0);
        w.record(at(1.0), &RULES, false);
        let look = Look {
            width: 0.4,
            fade: 1.0,
            lift: 1.0,
            color: [1.0; 4],
        };
        w.strip(&look, None, &mut out);
        assert_eq!(out.len(), 4);
        assert_eq!((out[0].uv[0], out[2].uv[0]), (1.0, 0.0));
        assert_eq!((out[0].color[3], out[2].color[3]), (0.5, 1.0));
        assert!((out[0].at.z - out[1].at.z).abs() > 0.39);
        assert_eq!(out[0].at.y, 1.0);
    }
}
