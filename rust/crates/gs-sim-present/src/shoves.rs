//! gs-props' `GSPropBody.push_from` for a loose toy the solver carries: the impulse one person walking into it gives.
//! Reach and speeds are `f64` as in the script; vectors are `f32`.

use gs_sim_math::{Vec3, maxf};

/// One person's capsule this tick.
#[derive(Clone, Copy, Debug)]
pub struct Person {
    pub feet: Vec3,
    pub velocity: Vec3,
    pub radius: f64,
    pub height: f64,
}

impl Person {
    fn along_floor(&self) -> Vec3 {
        Vec3::new(self.velocity.x, 0.0, self.velocity.z)
    }

    /// Whether `at` is nearer than the 4 m a toy box looks round a person, past the toy's own `radius`.
    pub fn near(&self, at: Vec3, radius: f64) -> bool {
        let reach = 4.0 + radius;
        f64::from((at - self.feet).length_squared()) < reach * reach
    }

    /// The way out of the person for a toy of `radius` whose middle is at `centre`, and how fast it should be moving
    /// that way (`scale` is the box's push); `None` when they do not touch.
    pub fn meet(&self, centre: Vec3, radius: f64, scale: f64) -> Option<(Vec3, f64)> {
        let reach = radius + self.radius;
        let (y, feet) = (f64::from(centre.y), f64::from(self.feet.y));
        if y < feet - radius || y > feet + self.height + radius {
            return None;
        }
        let d = Vec3::new(centre.x - self.feet.x, 0.0, centre.z - self.feet.z);
        let dist = f64::from(d.length());
        if dist > reach + 0.05 {
            return None;
        }
        let n = if dist > 0.01 {
            d.div_scalar(dist)
        } else {
            self.along_floor().normalized()
        };
        if n.length_squared() < 0.5 {
            return None;
        }
        let approach = f64::from(self.along_floor().dot(n));
        let mut want = maxf(approach * 1.3, 0.0) * scale;
        if dist < reach - 0.08 {
            want = maxf(want, 0.8);
        }
        Some((n, want))
    }
}

/// The impulse that brings a body of `mass` moving at `have` up to `want` along `n`; `light` lifts a ball off the
/// floor. `None` when it already moves that fast.
pub fn impulse(n: Vec3, want: f64, have: Vec3, mass: f64, light: bool) -> Option<Vec3> {
    let short = want - f64::from(have.dot(n));
    if short < 0.05 {
        return None;
    }
    let lift = if light { short * 0.3 } else { 0.0 };
    Some((n.scale(short) + Vec3::new(0.0, lift as f32, 0.0)).scale(mass))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walker() -> Person {
        Person {
            feet: Vec3::default(),
            velocity: Vec3::new(2.0, 0.0, 0.0),
            radius: 0.4,
            height: 1.8,
        }
    }

    #[test]
    fn a_ball_ahead_is_pushed_and_lifted() {
        let (n, want) = walker()
            .meet(Vec3::new(0.62, 0.25, 0.0), 0.25, 1.0)
            .expect("a touch");
        assert_eq!(n, Vec3::new(1.0, 0.0, 0.0));
        assert!((want - 2.6).abs() < 1e-9);
        let push = impulse(n, want, Vec3::default(), 0.5, true).expect("a push");
        assert!((push.x - 1.3).abs() < 1e-6 && (push.y - 0.39).abs() < 1e-6);
        assert_eq!(impulse(n, want, Vec3::new(2.6, 0.0, 0.0), 0.5, true), None);
    }

    #[test]
    fn a_ball_out_of_reach_or_overhead_is_left() {
        let me = walker();
        assert_eq!(me.meet(Vec3::new(0.71, 0.25, 0.0), 0.25, 1.0), None);
        assert_eq!(me.meet(Vec3::new(0.3, 2.2, 0.0), 0.25, 1.0), None);
        assert!(me.near(Vec3::new(4.2, 0.0, 0.0), 0.25));
        assert!(!me.near(Vec3::new(4.25, 0.0, 0.0), 0.25));
    }

    #[test]
    fn a_ball_inside_someone_still_works_its_way_out() {
        let mut me = walker();
        me.velocity = Vec3::default();
        let (_, want) = me.meet(Vec3::new(0.3, 0.25, 0.0), 0.25, 1.0).expect("out");
        assert_eq!(want, 0.8);
        assert_eq!(me.meet(Vec3::new(0.0, 0.25, 0.0), 0.25, 1.0), None);
    }
}
