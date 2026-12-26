//! Camera-facing ribbons rebuilt every frame: gs-map's `GSMapTrail`, gs-weapon's `GSWeaponTracers` and Fatal
//! Contact's thrown-knife streak. Each owns its samples and clock and writes the frame's vertices in the script's
//! order. Clocks, ages and widths are `f64` where the script holds a float and `f32` where it holds a packed one;
//! vector math is `f32` in the engine's order.

use gs_sim_math::{Vec3, clampf, lerp_f32, maxf, minf};

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);

/// One vertex of a ribbon; `uv` only means something to the knife streak.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub color: [f32; 4],
    pub uv: [f32; 2],
    pub at: Vec3,
}

fn vertex(color: [f32; 4], u: f32, at: Vec3) -> Vertex {
    Vertex {
        color,
        uv: [u, 0.5],
        at,
    }
}

fn faded(color: [f32; 4], alpha: f64) -> [f32; 4] {
    [color[0], color[1], color[2], alpha as f32]
}

/// `GSMapTrail`'s exported look.
#[derive(Clone, Copy, Debug)]
pub struct TrailStyle {
    pub lifetime: f64,
    pub start_width: f64,
    pub end_width: f64,
    pub color: [f32; 4],
    pub max_samples: i64,
    pub min_step: f64,
}

impl Default for TrailStyle {
    fn default() -> Self {
        Self {
            lifetime: 0.5,
            start_width: 0.2,
            end_width: 0.0,
            color: [1.0; 4],
            max_samples: 48,
            min_step: 0.03,
        }
    }
}

/// `GSMapTrail`: an `env_spritetrail`'s samples, oldest first, and its triangle strip.
#[derive(Default)]
pub struct Trail {
    pub style: TrailStyle,
    samples: Vec<(Vec3, f64)>,
    clock: f64,
}

impl Trail {
    pub fn count(&self) -> usize {
        self.samples.len()
    }

    /// `GSMapTrail.advance`: samples `at`, drops what is too old or too many, and writes the strip facing `eye`
    /// into `out` (left empty under two samples). Returns the sample count.
    pub fn advance(&mut self, delta: f64, at: Vec3, eye: Vec3, out: &mut Vec<Vertex>) -> usize {
        out.clear();
        let s = self.style;
        self.clock += delta;
        if self
            .samples
            .last()
            .is_none_or(|(p, _)| f64::from(p.distance_to(at)) >= s.min_step)
        {
            self.samples.push((at, self.clock));
        }
        let mut old = 0;
        while old < self.samples.len()
            && (self.clock - self.samples[old].1 > s.lifetime
                || (self.samples.len() - old) as i64 > s.max_samples)
        {
            old += 1;
        }
        self.samples.drain(..old);
        let n = self.samples.len();
        if n < 2 {
            return n;
        }
        for (i, &(p, time)) in self.samples.iter().enumerate() {
            let age = clampf((self.clock - time) / maxf(s.lifetime, 0.001), 0.0, 1.0);
            let prev = self.samples[i.saturating_sub(1)].0;
            let next = self.samples[(i + 1).min(n - 1)].0;
            let side = (next - prev).cross(eye - p);
            let side = if f64::from(side.length()) > 0.0001 {
                side.normalized()
            } else {
                RIGHT
            };
            let half = (s.start_width + (s.end_width - s.start_width) * age) * 0.5;
            let c = faded(s.color, f64::from(s.color[3]) * (1.0 - age));
            out.push(vertex(c, 0.0, p + side.scale(half)));
            out.push(vertex(c, 1.0, p - side.scale(half)));
        }
        n
    }
}

/// `GSWeaponTracers`' look, all but the lifetime rules, which the script applies as a segment is added.
#[derive(Clone, Copy, Debug)]
pub struct TracerStyle {
    pub width: f64,
    pub color: [f32; 4],
    pub speed: f64,
    pub streak: f64,
}

impl Default for TracerStyle {
    fn default() -> Self {
        Self {
            width: 0.05,
            color: [1.0, 0.85, 0.45, 1.0],
            speed: 400.0,
            streak: 1.5,
        }
    }
}

struct Segment {
    from: Vec3,
    to: Vec3,
    age: f32,
    life: f32,
    /// This segment's own width and streak length in metres; 0 takes the style's.
    width: f64,
    streak: f64,
}

/// `GSWeaponTracers`: every flying segment, in the order they were fired, as loose triangles.
#[derive(Default)]
pub struct Tracers {
    pub style: TracerStyle,
    segments: Vec<Segment>,
}

impl Tracers {
    pub fn count(&self) -> usize {
        self.segments.len()
    }

    /// A segment shown for `life` seconds; past `most` (above 0) the oldest goes.
    pub fn add(&mut self, from: Vec3, to: Vec3, life: f64, most: i64) {
        self.add_sized(from, to, life, most, (0.0, 0.0));
    }

    /// [`Tracers::add`] with the segment's own width and streak length, 0 for the style's.
    pub fn add_sized(
        &mut self,
        from: Vec3,
        to: Vec3,
        life: f64,
        most: i64,
        (width, streak): (f64, f64),
    ) {
        self.segments.push(Segment {
            from,
            to,
            age: 0.0,
            life: life as f32,
            width,
            streak,
        });
        if most > 0 && self.segments.len() as i64 > most {
            self.segments.remove(0);
        }
    }

    /// `GSWeaponTracers.span_at`: the drawn part of a segment as fractions of its length.
    fn span(&self, dist: f64, age: f64, streak: f64) -> (f32, f32) {
        let speed = self.style.speed;
        if speed <= 0.0 || dist <= streak {
            return (0.0, 1.0);
        }
        let head = minf(streak + age * speed, dist);
        (((head - streak) / dist) as f32, (head / dist) as f32)
    }

    /// Ages every segment by `delta` and drops the finished ones. Returns how many are left.
    pub fn age(&mut self, delta: f64) -> usize {
        self.segments.retain_mut(|s| {
            s.age = (f64::from(s.age) + delta) as f32;
            s.age < s.life
        });
        self.segments.len()
    }

    /// The segments' triangles facing `eye`, into `out`.
    pub fn draw(&self, eye: Vec3, out: &mut Vec<Vertex>) {
        out.clear();
        let style = self.style;
        for s in &self.segments {
            let or = |own: f64, all: f64| if own > 0.0 { own } else { all };
            let (width, streak) = (or(s.width, style.width), or(s.streak, style.streak));
            let dist = f64::from(s.from.distance_to(s.to));
            let (tail, head) = self.span(dist, f64::from(s.age), streak);
            let along = |w: f32| {
                Vec3::new(
                    lerp_f32(s.from.x, s.to.x, w),
                    lerp_f32(s.from.y, s.to.y, w),
                    lerp_f32(s.from.z, s.to.z, w),
                )
            };
            let (a, b) = (along(tail), along(head));
            let side = (b - a).cross(eye - (a + b).scale(0.5));
            if f64::from(side.length_squared()) < 0.000001 {
                continue;
            }
            let side = side.normalized().scale(width).scale(0.5);
            let (mut head_alpha, mut tail_alpha) = (1.0, 0.0);
            if style.speed <= 0.0 {
                head_alpha = clampf(1.0 - f64::from(s.age) / f64::from(s.life), 0.0, 1.0);
                tail_alpha = head_alpha;
            }
            let head = faded(style.color, head_alpha);
            let tail = faded(style.color, tail_alpha);
            out.extend([
                vertex(tail, 0.0, a - side),
                vertex(tail, 0.0, a + side),
                vertex(head, 0.0, b + side),
                vertex(tail, 0.0, a - side),
                vertex(head, 0.0, b + side),
                vertex(head, 0.0, b - side),
            ]);
        }
    }
}

/// The knife streak's exported look.
#[derive(Clone, Copy, Debug)]
pub struct KnifeStyle {
    pub life: f64,
    pub width: f64,
    pub min_angle: f64,
    pub min_speed: f64,
    pub color: [f32; 4],
    pub near_hide: f64,
    pub near_full: f64,
    pub near_window: f64,
}

impl Default for KnifeStyle {
    fn default() -> Self {
        Self {
            life: 0.35,
            width: 0.2,
            min_angle: 0.015,
            min_speed: 10.0,
            color: [1.0, 0.93, 0.7, 0.95],
            near_hide: 0.9,
            near_full: 3.0,
            near_window: 0.5,
        }
    }
}

/// `fc_knife_trail.gd`: a thrown knife's streak, how far its flight look is on, and how near the camera is.
#[derive(Default)]
pub struct KnifeTrail {
    pub style: KnifeStyle,
    points: Vec<(Vec3, f32)>,
    last: Option<Vec3>,
    age: f64,
    flying: f64,
    near: f64,
}

impl KnifeTrail {
    pub fn count(&self) -> usize {
        self.points.len()
    }

    /// 0 to 1: up while the knife flies, down once it stops.
    pub fn flying(&self) -> f64 {
        self.flying
    }

    /// 1 with the camera on the knife just after it appeared, 0 away from it.
    pub fn near(&self) -> f64 {
        self.near
    }

    fn nearness(&self, distance: f64) -> f64 {
        let s = &self.style;
        if s.near_full <= s.near_hide {
            return if distance <= s.near_hide { 1.0 } else { 0.0 };
        }
        clampf(
            (s.near_full - distance) / (s.near_full - s.near_hide),
            0.0,
            1.0,
        )
    }

    /// One frame with the knife at `at`, seen from `eye` (`None` with no camera): the strip goes into `out`,
    /// left empty under two points.
    pub fn step(&mut self, delta: f64, at: Vec3, eye: Option<Vec3>, out: &mut Vec<Vertex>) {
        out.clear();
        let s = self.style;
        for (_, age) in &mut self.points {
            *age = (f64::from(*age) + delta) as f32;
        }
        let old = self
            .points
            .iter()
            .take_while(|(_, age)| f64::from(*age) >= s.life)
            .count();
        self.points.drain(..old);
        let flying = self
            .last
            .is_some_and(|l| f64::from((at - l).length()) / maxf(delta, 0.0001) >= s.min_speed);
        self.age += delta;
        let gap = match eye {
            Some(e) if self.age < s.near_window => f64::from(e.distance_to(at)),
            _ => f64::INFINITY,
        };
        self.near = self.nearness(gap);
        if flying && self.near < 1.0 {
            self.points.push((at, 0.0));
        }
        self.last = Some(at);
        let (to, by) = (if flying { 1.0 } else { 0.0 }, delta / maxf(s.life, 0.05));
        self.flying = if (to - self.flying).abs() <= by {
            to
        } else if to > self.flying {
            self.flying + by
        } else {
            self.flying - by
        };
        let n = self.points.len();
        if n < 2 {
            return;
        }
        let eye = eye.unwrap_or_else(|| UP.scale(1000.0));
        for (i, &(p, age)) in self.points.iter().enumerate() {
            let along = self.points[(i + 1).min(n - 1)].0 - self.points[i.saturating_sub(1)].0;
            let side = along.cross(eye - p);
            let side = if f64::from(side.length_squared()) > 1e-8 {
                side.normalized()
            } else {
                UP
            };
            let fresh = 1.0 - clampf(f64::from(age) / s.life, 0.0, 1.0);
            let wide = if s.min_angle > 0.0 {
                maxf(s.width, f64::from(eye.distance_to(p)) * s.min_angle)
            } else {
                s.width
            };
            let half = wide * 0.5 * fresh;
            let c = faded(s.color, f64::from(s.color[3]) * fresh * fresh);
            out.push(vertex(c, 0.0, p - side.scale(half)));
            out.push(vertex(c, 1.0, p + side.scale(half)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYE: Vec3 = Vec3::new(0.0, 10.0, 0.0);

    #[test]
    fn a_still_trail_draws_nothing() {
        let (mut t, mut out) = (Trail::default(), Vec::new());
        for _ in 0..5 {
            assert_eq!(t.advance(0.016, UP, EYE, &mut out), 1);
            assert!(out.is_empty());
        }
    }

    #[test]
    fn a_moving_trail_tapers_and_fades() {
        let (mut t, mut out) = (Trail::default(), Vec::new());
        t.advance(0.0, Vec3::new(0.0, 0.0, 0.0), EYE, &mut out);
        assert_eq!(t.advance(0.25, Vec3::new(1.0, 0.0, 0.0), EYE, &mut out), 2);
        assert_eq!(out.len(), 4);
        // Half its life old: half the width and half the alpha; the newest is full.
        assert_eq!(out[0].color[3], 0.5);
        assert_eq!(out[2].color[3], 1.0);
        assert_eq!((out[0].at - out[1].at).length(), 0.1);
        assert_eq!((out[2].at - out[3].at).length(), 0.2);
        // Past its lifetime a sample goes.
        assert_eq!(t.advance(0.3, Vec3::new(2.0, 0.0, 0.0), EYE, &mut out), 2);
    }

    #[test]
    fn a_trail_keeps_at_most_max_samples() {
        let (mut t, mut out) = (Trail::default(), Vec::new());
        t.style.max_samples = 3;
        for i in 0..10 {
            t.advance(0.001, Vec3::new(i as f32, 0.0, 0.0), EYE, &mut out);
        }
        assert_eq!((t.count(), out.len()), (3, 6));
    }

    #[test]
    fn a_tracer_flies_from_tail_to_head_then_goes() {
        let (mut t, mut out) = (Tracers::default(), Vec::new());
        t.add(Vec3::new(0.0, 0.0, 0.0), Vec3::new(40.0, 0.0, 0.0), 0.1, 0);
        assert_eq!(t.age(0.05), 1);
        t.draw(EYE, &mut out);
        assert_eq!(out.len(), 6);
        // The head is the streak plus 0.05 s at 400 m/s along.
        assert!((out[2].at.x - 21.5).abs() < 1e-4);
        assert!((out[0].at.x - 20.0).abs() < 1e-4);
        assert_eq!((out[0].color[3], out[2].color[3]), (0.0, 1.0));
        assert_eq!(t.age(0.05), 0);
        t.draw(EYE, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn a_still_line_fades_whole_and_one_at_the_eye_is_skipped() {
        let (mut t, mut out) = (Tracers::default(), Vec::new());
        t.style.speed = 0.0;
        t.add(Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0), 1.0, 0);
        t.add(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 5.0, 0.0), 1.0, 0);
        t.age(0.5);
        t.draw(EYE, &mut out);
        assert_eq!(out.len(), 6);
        assert!(out.iter().all(|v| v.color[3] == 0.5));
    }

    #[test]
    fn a_sized_tracer_draws_its_own_width_and_length() {
        let (mut t, mut out) = (Tracers::default(), Vec::new());
        let to = Vec3::new(40.0, 0.0, 0.0);
        t.add(UP.scale(0.0), to, 1.0, 0);
        t.add_sized(UP.scale(0.0), to, 1.0, 0, (0.2, 6.0));
        t.draw(EYE, &mut out);
        let size = |v: &[Vertex]| (v[0].at.distance_to(v[1].at), v[2].at.x - v[0].at.x);
        let (plain, big) = (size(&out[..6]), size(&out[6..]));
        assert!((plain.0 - 0.05).abs() < 1e-5 && (plain.1 - 1.5).abs() < 1e-3);
        assert!((big.0 - 0.2).abs() < 1e-5 && (big.1 - 6.0).abs() < 1e-3);
    }

    #[test]
    fn the_oldest_tracer_goes_past_the_most() {
        let mut t = Tracers::default();
        for i in 0..4 {
            t.add(UP, Vec3::new(i as f32, 0.0, 0.0), 1.0, 2);
        }
        assert_eq!(t.count(), 2);
        assert_eq!(t.segments[0].to.x, 2.0);
    }

    #[test]
    fn a_knife_lays_points_only_in_flight_and_empties_after() {
        let (mut t, mut out) = (KnifeTrail::default(), Vec::new());
        let far = Some(Vec3::new(0.0, 100.0, 0.0));
        for i in 0..4 {
            t.step(0.01, Vec3::new(i as f32 * 0.2, 0.0, 0.0), far, &mut out);
        }
        assert_eq!((t.count(), out.len()), (3, 6));
        assert_eq!((out[0].uv, out[1].uv), ([0.0, 0.5], [1.0, 0.5]));
        // 100 m off, the freshest pair is as wide as min_angle asks.
        assert!(((out[4].at - out[5].at).length() - 1.5).abs() < 1e-3);
        assert!(t.flying() > 0.0);
        for _ in 0..40 {
            t.step(0.01, Vec3::new(0.6, 0.0, 0.0), far, &mut out);
        }
        assert_eq!((t.count(), t.flying()), (0, 0.0));
        assert!(out.is_empty());
    }

    #[test]
    fn a_knife_at_the_camera_lays_nothing_until_the_window_passes() {
        let (mut t, mut out) = (KnifeTrail::default(), Vec::new());
        let at = |i: i32| Vec3::new(i as f32 * 0.2, 0.0, 0.0);
        for i in 0..3 {
            t.step(0.01, at(i), Some(at(i)), &mut out);
        }
        assert_eq!((t.near(), t.count()), (1.0, 0));
        t.step(0.5, at(100), Some(at(100)), &mut out);
        assert_eq!((t.near(), t.count()), (0.0, 1));
    }
}
