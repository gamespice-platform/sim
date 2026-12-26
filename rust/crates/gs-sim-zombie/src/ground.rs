//! One grounded move of a zombie's body: `zz_zombie_body.gd`'s `advance` from "standing still on the floor" to the
//! shove's decay, with its `_sweep` and `_step_up`. The binding answers for the engine through [`Ground`]; what is
//! asked, in which order and with which numbers is here, rounded as the script rounds it.

use gs_sim_math::{Vec3, maxf, minf};

pub(crate) const GRAVITY: f64 = 20.0;
pub(crate) const FALL_FASTEST: f64 = 25.0;
/// How far past a lip the lift goes.
const STEP_REACH: f64 = 0.2;
/// The lifts tried over a lip, lowest first.
const STEP_RISES: [f64; 3] = [0.15, 0.3, 0.45];
/// Squared speed under which a body wants to stand.
const STILL: f64 = 0.0004;
/// Of the way it meant to go, the share under which a body was stopped.
const STOPPED: f64 = 0.3;

/// The engine's half of a move.
pub trait Ground {
    /// `is_on_floor()`.
    fn on_floor(&self) -> bool;
    /// `global_position`.
    fn at(&self) -> Vec3;
    /// Puts the body at a place, its basis kept.
    fn place(&mut self, at: Vec3);
    /// `move_and_slide()` at a velocity; the velocity after it.
    fn slide(&mut self, velocity: Vec3) -> Vec3;
    /// The move in the open by rays: whether it was made.
    fn open(&mut self, motion: Vec3) -> bool;
    /// Whether the last slide touched a barricade.
    fn barred(&self) -> bool;
    /// `test_move` from a place.
    fn hits(&mut self, from: Vec3, motion: Vec3) -> bool;
    /// How far the body falls from a place along a motion before it lands, if it does.
    fn drop(&mut self, from: Vec3, motion: Vec3) -> Option<f32>;
}

/// The lift that found no tread last: where it was tried and which way.
#[derive(Clone, Copy, Debug)]
pub struct NoStep {
    at: Vec3,
    dir: Vec3,
}

impl Default for NoStep {
    fn default() -> Self {
        Self {
            at: Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
            dir: Vec3::default(),
        }
    }
}

/// What a move is asked with.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub velocity: Vec3,
    /// The wish at its pace, plus the shove.
    pub horizontal: Vec3,
    /// The whole time of the move.
    pub delta: f64,
    /// Ticks moved at once.
    pub ticks: i64,
    /// Whether the rays are tried before the sweep.
    pub cheap: bool,
}

/// What a move left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Done {
    pub velocity: Vec3,
    /// It stands on a floor where it is now.
    pub stood: bool,
    /// The shove dies away by this move.
    pub decays: bool,
}

/// `_sweep`: the engine moves by its own tick, so a move of several is swept at that many times the velocity.
pub fn sweep(ground: &mut impl Ground, velocity: Vec3, ticks: i64) -> Vec3 {
    if ticks <= 1 {
        return ground.slide(velocity);
    }
    let ticks = ticks as f64;
    ground.slide(velocity.scale(ticks)).div_scalar(ticks)
}

/// Moves the body once.
pub fn advance(ground: &mut impl Ground, ask: &Ask, no_step: &mut NoStep) -> Done {
    let h = ask.horizontal;
    let on_floor = ground.on_floor();
    let done = |velocity, stood, decays| Done {
        velocity,
        stood,
        decays,
    };
    if f64::from(h.length_squared()) < STILL && on_floor && f64::from(ask.velocity.y).abs() < 0.01 {
        return done(Vec3::default(), false, false);
    }
    let down = f64::from(ask.velocity.y);
    let y = if on_floor {
        minf(down, 0.0)
    } else {
        maxf(down - GRAVITY * ask.delta, -FALL_FASTEST)
    };
    let mut velocity = Vec3::new(h.x, y as f32, h.z);
    if ask.cheap && on_floor && ground.open(Vec3::new(h.x, 0.0, h.z).scale(ask.delta)) {
        return done(velocity, true, false);
    }
    let before = ground.at();
    velocity = sweep(ground, velocity, ask.ticks);
    if ground.on_floor() && f64::from(h.length_squared()) > 0.04 {
        let now = ground.at();
        let flat = Vec3::new(now.x - before.x, 0.0, now.z - before.z);
        if f64::from(flat.length()) < f64::from(h.length()) * ask.delta * STOPPED {
            step_up(ground, h.normalized(), no_step);
        }
    }
    done(velocity, ground.on_floor(), true)
}

fn step_up(ground: &mut impl Ground, dir: Vec3, no_step: &mut NoStep) {
    if ground.barred() {
        return;
    }
    let at = ground.at();
    let off = Vec3::new(
        at.x - no_step.at.x,
        at.y - no_step.at.y,
        at.z - no_step.at.z,
    );
    if f64::from(off.length_squared()) < 0.0025 && f64::from(dir.dot(no_step.dir)) > 0.97 {
        return;
    }
    let reach = dir.scale(STEP_REACH);
    for rise in STEP_RISES {
        let lifted = Vec3::new(at.x, (f64::from(at.y) + rise) as f32, at.z);
        if ground.hits(at, Vec3::new(0.0, rise as f32, 0.0)) || ground.hits(lifted, reach) {
            continue;
        }
        let mut over = lifted + reach;
        if let Some(fell) = ground.drop(over, Vec3::new(0.0, -rise as f32, 0.0)) {
            over.y = (f64::from(over.y) - f64::from(fell)) as f32;
        }
        ground.place(over);
        *no_step = NoStep {
            at: NoStep::default().at,
            dir: no_step.dir,
        };
        return;
    }
    *no_step = NoStep { at, dir };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A floor at 0 with a lip `lip` high in the way of every slide.
    struct Lip {
        at: Vec3,
        floor: bool,
        lip: f32,
        barred: bool,
        slides: Vec<Vec3>,
        tests: usize,
    }

    impl Lip {
        fn new(lip: f32) -> Self {
            Self {
                at: Vec3::default(),
                floor: true,
                lip,
                barred: false,
                slides: Vec::new(),
                tests: 0,
            }
        }
    }

    impl Ground for Lip {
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
            velocity
        }
        fn open(&mut self, _motion: Vec3) -> bool {
            true
        }
        fn barred(&self) -> bool {
            self.barred
        }
        fn hits(&mut self, from: Vec3, motion: Vec3) -> bool {
            self.tests += 1;
            motion.y == 0.0 && from.y < self.lip
        }
        fn drop(&mut self, from: Vec3, _motion: Vec3) -> Option<f32> {
            Some(from.y - self.lip)
        }
    }

    fn ask(x: f32) -> Ask {
        Ask {
            velocity: Vec3::default(),
            horizontal: Vec3::new(x, 0.0, 0.0),
            delta: 1.0 / 64.0,
            ticks: 1,
            cheap: false,
        }
    }

    #[test]
    fn a_body_that_stands_is_not_swept() {
        let mut world = Lip::new(1.0);
        let got = advance(&mut world, &ask(0.0), &mut NoStep::default());
        assert!(world.slides.is_empty() && !got.stood && !got.decays);
    }

    #[test]
    fn a_low_lip_is_climbed_by_the_lowest_lift_that_clears_it() {
        let mut world = Lip::new(0.25);
        let got = advance(&mut world, &ask(2.0), &mut NoStep::default());
        assert!(got.stood && got.decays);
        assert!((world.at.y - 0.25).abs() < 1e-6 && (world.at.x - 0.2).abs() < 1e-6);
    }

    #[test]
    fn a_wall_is_tested_once_from_one_place() {
        let (mut world, mut memory) = (Lip::new(3.0), NoStep::default());
        advance(&mut world, &ask(2.0), &mut memory);
        let tests = world.tests;
        advance(&mut world, &ask(2.0), &mut memory);
        assert_eq!((tests, world.tests), (6, 6));
    }

    #[test]
    fn a_barricade_is_never_climbed() {
        let mut world = Lip::new(0.1);
        world.barred = true;
        advance(&mut world, &ask(2.0), &mut NoStep::default());
        assert_eq!(world.tests, 0);
    }

    #[test]
    fn a_fall_gathers_speed_to_its_cap_and_a_stride_is_swept_whole() {
        let mut world = Lip::new(1.0);
        world.floor = false;
        let mut long = ask(2.0);
        long.velocity.y = -24.9;
        long.ticks = 2;
        let got = advance(&mut world, &long, &mut NoStep::default());
        assert_eq!(world.slides, [Vec3::new(4.0, -50.0, 0.0)]);
        assert_eq!(got.velocity, Vec3::new(2.0, -25.0, 0.0));
    }

    #[test]
    fn a_far_body_in_the_open_is_moved_by_its_rays() {
        let mut world = Lip::new(1.0);
        let mut far = ask(2.0);
        far.cheap = true;
        let got = advance(&mut world, &far, &mut NoStep::default());
        assert!(world.slides.is_empty() && got.stood && !got.decays);
    }
}
