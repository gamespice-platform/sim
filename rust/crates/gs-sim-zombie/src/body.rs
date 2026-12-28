//! One move of a zombie's body whatever it is doing: `zz_zombie_body.gd`'s `tick` and `advance` with the held, hovering,
//! flying and climbing cases before the grounded one in [`crate::ground`].

use gs_sim_math::{Vec3, maxf, wrapf};
use std::f64::consts::PI;

use crate::ground::{Ask, FALL_FASTEST, GRAVITY, Ground, NoStep, advance, sweep};

const PUSH_DECAY: f64 = 6.0;
/// Squared shove under which a strided body still waits its turn.
const SHOVED: f64 = 0.0004;
/// Ticks after which a leap that never landed walks again.
const LEAP_LONGEST: i64 = 64 * 3;
/// The share of its pace a climber drifts at.
const CLIMB_DRIFT: f64 = 0.5;

/// What a body is told before a move.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub velocity: Vec3,
    pub wish: Vec3,
    /// `speed_scale`.
    pub pace: f64,
    pub push: Vec3,
    /// A mirror, or anchored: it stays where it is.
    pub held: bool,
    /// `hover_velocity` while it hovers.
    pub hover: Option<Vec3>,
    pub flying: bool,
    pub ticks_since_leap: i64,
    pub climb_top: f64,
    pub climb_speed: f64,
    pub cheap: bool,
}

/// What a move left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub velocity: Vec3,
    pub push: Vec3,
    /// It stands on a floor where it is now.
    pub stood: bool,
    pub flying: bool,
    /// A leap ended on a floor by this move.
    pub landed: bool,
    /// It reached the top of its ladder.
    pub topped: bool,
}

/// The yaw a body at `from` has after it turned toward `to` the short way, by `most` radians at the most.
pub fn turn_to(from: f64, to: f64, most: f64) -> f64 {
    from + wrapf(to - from, -PI, PI).clamp(-most, most)
}

/// Whether a body that has `waited` ticks of its `stride` waits for the rest.
pub fn waits(waited: i64, stride: i64, flying: bool, hovering: bool, push: Vec3) -> bool {
    waited < stride && !flying && !hovering && f64::from(push.length_squared()) < SHOVED
}

/// `push.move_toward(ZERO, PUSH_DECAY * delta * maxf(push.length(), 1.0))`.
pub fn shove_left(push: Vec3, delta: f64) -> Vec3 {
    let step = (PUSH_DECAY * delta * maxf(f64::from(push.length()), 1.0)) as f32;
    let back = Vec3::default() - push;
    let len = back.length();
    if len <= step || len < 0.00001 {
        return Vec3::default();
    }
    push + Vec3::new(
        back.x / len * step,
        back.y / len * step,
        back.z / len * step,
    )
}

/// Moves a body whose turn it is by `ticks` ticks' worth, `delta` seconds in all.
pub fn step(
    ground: &mut impl Ground,
    body: &Body,
    delta: f64,
    ticks: i64,
    no_step: &mut NoStep,
) -> Moved {
    let mut left = Moved {
        velocity: Vec3::default(),
        push: body.push,
        stood: false,
        flying: body.flying,
        landed: false,
        topped: false,
    };
    if body.held {
        return left;
    }
    if let Some(hover) = body.hover {
        left.velocity = sweep(ground, hover + body.push, ticks);
        left.push = shove_left(body.push, delta);
        return left;
    }
    if body.flying {
        let mut velocity = body.velocity;
        velocity.y = maxf(f64::from(velocity.y) - GRAVITY * delta, -FALL_FASTEST) as f32;
        left.velocity = sweep(ground, velocity, ticks);
        if ground.on_floor() && left.velocity.y <= 0.0 {
            left.velocity = Vec3::default();
            left.stood = true;
            left.landed = true;
            left.flying = false;
        } else if body.ticks_since_leap > LEAP_LONGEST {
            left.flying = false;
        }
        return left;
    }
    let horizontal = body.wish.scale(body.pace) + body.push;
    if body.climb_top > f64::from(ground.at().y) && body.climb_speed > 0.0 {
        let up = Vec3::new(
            (f64::from(horizontal.x) * CLIMB_DRIFT) as f32,
            body.climb_speed as f32,
            (f64::from(horizontal.z) * CLIMB_DRIFT) as f32,
        );
        left.velocity = sweep(ground, up, ticks);
        left.push = shove_left(body.push, delta);
        if f64::from(ground.at().y) >= body.climb_top {
            left.topped = true;
            left.velocity.y = 0.0;
        }
        return left;
    }
    let ask = Ask {
        velocity: body.velocity,
        horizontal,
        delta,
        ticks,
        cheap: body.cheap,
    };
    let done = advance(ground, &ask, no_step);
    left.velocity = done.velocity;
    left.stood = done.stood;
    if done.decays {
        left.push = shove_left(body.push, delta);
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: f64 = 1.0 / 64.0;

    #[test]
    fn turns_the_short_way_and_no_further() {
        assert_eq!(turn_to(0.0, 1.0, 0.25), 0.25);
        assert_eq!(turn_to(0.0, 0.1, 0.25), 0.1);
        let over = turn_to(3.0, -3.0, 0.1);
        assert!((over - 3.1).abs() < 1e-9, "{over}");
    }

    /// An empty world with a floor or none, where a slide moves by the engine's tick.
    #[derive(Default)]
    struct Air {
        at: Vec3,
        floor: bool,
        slides: Vec<Vec3>,
    }

    impl Ground for Air {
        fn on_floor(&self) -> bool {
            self.floor
        }
        fn at(&self) -> Vec3 {
            self.at
        }
        fn place(&mut self, at: Vec3) {
            self.at = at;
        }
        fn slide(&mut self, velocity: Vec3) -> Vec3 {
            self.slides.push(velocity);
            self.at = self.at + velocity.scale(TICK);
            velocity
        }
        fn open(&mut self, _motion: Vec3) -> bool {
            false
        }
        fn barred(&self) -> bool {
            false
        }
        fn hits(&mut self, _from: Vec3, _motion: Vec3) -> bool {
            true
        }
        fn drop(&mut self, _from: Vec3, _motion: Vec3) -> Option<f32> {
            None
        }
    }

    fn body() -> Body {
        Body {
            velocity: Vec3::default(),
            wish: Vec3::new(2.0, 0.0, 0.0),
            pace: 0.5,
            push: Vec3::default(),
            held: false,
            hover: None,
            flying: false,
            ticks_since_leap: 1 << 30,
            climb_top: f64::NEG_INFINITY,
            climb_speed: 3.0,
            cheap: false,
        }
    }

    fn run(world: &mut Air, body: &Body, ticks: i64) -> Moved {
        step(
            world,
            body,
            TICK * ticks as f64,
            ticks,
            &mut NoStep::default(),
        )
    }

    #[test]
    fn a_far_body_waits_its_turn_unless_it_flies_hovers_or_is_shoved() {
        let still = Vec3::default();
        assert!(waits(1, 4, false, false, still));
        assert!(!waits(4, 4, false, false, still));
        assert!(!waits(1, 4, true, false, still));
        assert!(!waits(1, 4, false, true, still));
        assert!(!waits(1, 4, false, false, Vec3::new(0.1, 0.0, 0.0)));
    }

    #[test]
    fn a_shove_dies_at_its_own_pace_and_never_turns_back() {
        let left = shove_left(Vec3::new(2.0, 0.0, 0.0), 0.1);
        assert!((left.x - 0.8).abs() < 1e-6);
        assert_eq!(shove_left(Vec3::new(0.01, 0.0, 0.0), 0.1), Vec3::default());
    }

    #[test]
    fn a_held_body_neither_moves_nor_keeps_its_speed() {
        let (mut world, mut b) = (Air::default(), body());
        b.held = true;
        b.velocity.x = 3.0;
        b.push.x = 1.0;
        let got = run(&mut world, &b, 1);
        assert!(world.slides.is_empty());
        assert_eq!((got.velocity, got.push), (Vec3::default(), b.push));
    }

    #[test]
    fn a_hoverer_goes_where_it_is_flown() {
        let (mut world, mut b) = (Air::default(), body());
        b.hover = Some(Vec3::new(0.0, 1.0, 0.0));
        b.push.x = 2.0;
        let got = run(&mut world, &b, 2);
        assert_eq!(world.slides, [Vec3::new(4.0, 2.0, 0.0)]);
        assert_eq!(got.velocity, Vec3::new(2.0, 1.0, 0.0));
        assert!(got.push.x < 2.0);
    }

    #[test]
    fn a_leap_lands_on_a_floor_only_on_its_way_down() {
        let (mut world, mut b) = (Air::default(), body());
        world.floor = true;
        b.flying = true;
        b.ticks_since_leap = 1;
        b.velocity.y = 5.0;
        assert!(run(&mut world, &b, 1).flying);
        b.velocity.y = 0.1;
        let got = run(&mut world, &b, 1);
        assert!(got.landed && got.stood && !got.flying);
        assert_eq!(got.velocity, Vec3::default());
    }

    #[test]
    fn a_leap_that_never_lands_walks_again() {
        let (mut world, mut b) = (Air::default(), body());
        b.flying = true;
        b.ticks_since_leap = LEAP_LONGEST;
        assert!(run(&mut world, &b, 1).flying);
        b.ticks_since_leap += 1;
        let got = run(&mut world, &b, 1);
        assert!(!got.flying && !got.landed && got.velocity.y < 0.0);
    }

    #[test]
    fn a_climber_goes_up_until_its_top() {
        let (mut world, mut b) = (Air::default(), body());
        b.climb_top = 0.06;
        let got = run(&mut world, &b, 1);
        assert_eq!(world.slides, [Vec3::new(0.5, 3.0, 0.0)]);
        assert!(!got.topped && got.velocity.y == 3.0);
        let got = run(&mut world, &b, 1);
        assert!(got.topped && got.velocity.y == 0.0);
    }

    #[test]
    fn a_walker_goes_at_its_pace() {
        let mut world = Air {
            floor: true,
            ..Air::default()
        };
        let got = run(&mut world, &body(), 1);
        assert_eq!(world.slides[0], Vec3::new(1.0, 0.0, 0.0));
        assert!(got.stood);
    }
}
