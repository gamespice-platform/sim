//! gs-props' driven toys (`GSPropBodySwings`): a swing, a punch bag, a see-saw, a wobbly platform and a
//! roundabout are an angle or two integrated a tick and a pose made from them.

use gs_sim_math::{Vec3, Xform, clampf, fposmod, maxf};

/// The sprung pivot of a wobbly platform: how hard it rights itself, per radian, and its damping.
const WOBBLE_SPRING: f64 = 4500.0;
const WOBBLE_DAMP: f64 = 9.0;
/// The furthest a pendulum swings: it hangs on a rope, not a bar.
const PENDULUM_MOST: f64 = 1.3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Swing,
    Bag,
    Seesaw,
    Wobble,
    Spinner,
}

impl Kind {
    /// The script's name for it.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "swing" => Self::Swing,
            "bag" => Self::Bag,
            "seesaw" => Self::Seesaw,
            "wobble" => Self::Wobble,
            "spinner" => Self::Spinner,
            _ => return None,
        })
    }

    fn pendulum(self) -> bool {
        matches!(self, Self::Swing | Self::Bag)
    }

    /// The axes it turns about, unless its script names others.
    #[cfg(test)]
    fn axes(self) -> Vec3 {
        match self {
            Self::Swing => Vec3::new(1.0, 0.0, 0.0),
            Self::Seesaw => Vec3::new(0.0, 0.0, 1.0),
            Self::Spinner => Vec3::new(0.0, 1.0, 0.0),
            Self::Bag | Self::Wobble => Vec3::new(1.0, 0.0, 1.0),
        }
    }
}

/// One driven toy: what it is, and how it hangs now.
#[derive(Clone, Debug)]
pub struct Swing {
    pub kind: Kind,
    pub size: Vec3,
    /// The pivot in the toy's frame, and the moving part from it at rest.
    pub pivot: Vec3,
    pub hang: Vec3,
    /// 1 for each axis it turns about.
    pub axes: Vec3,
    pub damp: f64,
    pub mass: f64,
    /// The most an angle goes; 0 is none.
    pub limit: f64,
    pub gravity: f64,
    pub angle: Vec3,
    pub spin: Vec3,
    /// What people's weight gave it since the last step.
    pub torque: Vec3,
}

impl Swing {
    fn pull(&self, torque: Vec3) -> Vec3 {
        let (w, d) = (f64::from(self.size.x), f64::from(self.size.z));
        match self.kind {
            Kind::Swing | Kind::Bag => {
                let length = maxf(f64::from(self.hang.length()), 0.2);
                let of = |angle: f32| (-self.gravity / length * f64::from(angle).sin()) as f32;
                Vec3::new(of(self.angle.x), 0.0, of(self.angle.z))
            }
            Kind::Seesaw => torque.div_scalar(maxf(self.mass * w * w / 12.0, 0.1)),
            Kind::Wobble => (torque - self.angle.scale(WOBBLE_SPRING))
                .div_scalar(maxf(self.mass * (w * w + d * d) / 12.0, 0.1)),
            Kind::Spinner => Vec3::default(),
        }
    }

    /// One tick. True when it moved and its pose has to be shown.
    pub fn step(&mut self, delta: f64) -> bool {
        let torque = std::mem::take(&mut self.torque);
        let accel = self.pull(torque);
        let resting = f64::from(accel.length_squared()) < 0.0001
            && f64::from(self.spin.length_squared()) < 0.0004;
        let springs = self.kind.pendulum() || self.kind == Kind::Wobble;
        if resting && (!springs || f64::from(self.angle.length_squared()) < 0.00002) {
            self.spin = Vec3::default();
            return false;
        }
        let damp = if self.kind == Kind::Wobble {
            WOBBLE_DAMP
        } else {
            self.damp
        };
        let spin = self.spin + (accel - self.spin.scale(damp)).scale(delta);
        let axes = self.axes;
        self.spin = Vec3::new(spin.x * axes.x, spin.y * axes.y, spin.z * axes.z);
        self.angle = self.angle + self.spin.scale(delta);
        if self.kind.pendulum() {
            let held = |a: f32| clampf(f64::from(a), -PENDULUM_MOST, PENDULUM_MOST) as f32;
            self.angle.x = held(self.angle.x);
            self.angle.z = held(self.angle.z);
        }
        if self.limit > 0.0 {
            stop(&mut self.angle.x, &mut self.spin.x, self.limit);
            stop(&mut self.angle.z, &mut self.spin.z, self.limit);
        }
        if self.kind == Kind::Spinner {
            self.angle.y = fposmod(f64::from(self.angle.y), std::f64::consts::TAU) as f32;
        }
        true
    }

    /// The moving part in the toy's frame.
    pub fn pose(&self) -> Xform {
        let mut turn = Xform::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), self.angle.y)
            .mul(&Xform::from_axis_angle(
                Vec3::new(1.0, 0.0, 0.0),
                self.angle.x,
            ))
            .mul(&Xform::from_axis_angle(
                Vec3::new(0.0, 0.0, 1.0),
                self.angle.z,
            ));
        turn.origin = self.pivot + turn.basis_xform(self.hang);
        turn
    }
}

/// An end hits the ground: most of the spin goes, a little comes back.
fn stop(angle: &mut f32, spin: &mut f32, limit: f64) {
    if f64::from(*angle).abs() > limit {
        *angle = limit.copysign(f64::from(*angle)) as f32;
        *spin = (f64::from(-*spin) * 0.2) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toy(kind: Kind) -> Swing {
        Swing {
            kind,
            size: Vec3::new(3.0, 0.2, 3.0),
            pivot: Vec3::new(0.0, 2.0, 0.0),
            hang: Vec3::new(0.0, -1.5, 0.0),
            axes: kind.axes(),
            damp: 0.4,
            mass: 30.0,
            limit: 0.0,
            gravity: 20.0,
            angle: Vec3::default(),
            spin: Vec3::default(),
            torque: Vec3::default(),
        }
    }

    #[test]
    fn a_swing_comes_back_and_stays_under_its_bar() {
        let mut t = toy(Kind::Swing);
        t.spin.x = 30.0;
        let mut lowest = 0.0_f32;
        for _ in 0..400 {
            t.step(1.0 / 60.0);
            assert!(t.angle.x.abs() <= 1.3 && t.angle.y == 0.0 && t.angle.z == 0.0);
            lowest = lowest.min(t.angle.x);
        }
        assert!(lowest < -0.1);
    }

    #[test]
    fn a_seesaw_stops_at_its_limit_and_uses_its_torque_once() {
        let mut t = toy(Kind::Seesaw);
        t.limit = 0.3;
        t.torque = Vec3::new(0.0, 0.0, 5000.0);
        let mut most = 0.0_f32;
        for _ in 0..60 {
            t.step(1.0 / 60.0);
            assert_eq!(t.torque, Vec3::default());
            assert!(t.angle.z.abs() <= 0.3);
            most = most.max(t.angle.z);
        }
        // It hit the ground, and the bounce tipped it back.
        assert_eq!(most, 0.3);
        assert!(t.angle.z < 0.0);
    }

    #[test]
    fn a_still_toy_shows_nothing_and_a_roundabout_wraps() {
        assert!(!toy(Kind::Wobble).step(0.016));
        let mut t = toy(Kind::Spinner);
        t.damp = 0.0;
        t.spin.y = 8.0;
        for _ in 0..200 {
            assert!(t.step(0.016));
            assert!((0.0..std::f32::consts::TAU + 0.001).contains(&t.angle.y));
        }
    }

    #[test]
    fn a_hanging_toy_is_posed_under_its_pivot() {
        assert_eq!(toy(Kind::Bag).pose().origin, Vec3::new(0.0, 0.5, 0.0));
    }
}
