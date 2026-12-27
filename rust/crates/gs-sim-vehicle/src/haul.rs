//! What Dangerous Delivery hauls and hauls over: a trailer's rolling resistance and brakes (`DdTrailer`), and a plank
//! bridge's sag, failure and fall (gs-props' `GSPropBridge`). Script floats are `f64` and vectors `f32`, in the
//! script's order, so the answers are the scripts' to the bit.

use gs_sim_math::{Vec3, Xform, clampf, maxf, minf};

/// Under this speed a trailer is at rest and nothing drags it, metres a second.
const CRAWL: f64 = 0.05;
/// How fast a deck gives and comes back, metres a second.
const GIVE: f64 = 0.6;
/// The mass that makes half a deck's strain, kilograms, and the speed that doubles it.
const SOFT_MASS: f64 = 8000.0;
const REF_SPEED: f64 = 7.0;

/// The tyres' rolling resistance and the air behind the tractor, as a force; `None` at rest.
pub fn drag(velocity: Vec3, mass: f64, rolling: f64, area: f64) -> Option<Vec3> {
    let speed = f64::from(velocity.length());
    if speed <= CRAWL {
        return None;
    }
    let resist =
        rolling * mass * 9.8 * clampf(speed / 0.5, 0.0, 1.0) + 0.5 * 1.2 * area * speed * speed;
    Some((-velocity).div_scalar(speed).scale(resist))
}

/// Each wheel's brake: `fraction` of what stops `mass` at `decel`, as the impulse a step the engine reads it as.
pub fn brake(fraction: f64, mass: f64, decel: f64, delta: f64, wheels: usize) -> f64 {
    fraction * mass * decel * delta / wheels.max(1) as f64
}

/// `GSPropBridge.strain`: what a load at a speed puts on a deck.
pub fn strain(mass: f64, speed: f64) -> f64 {
    let s = speed / REF_SPEED;
    mass / (mass + SOFT_MASS) * (1.0 + s * s)
}

/// Whether `position` is over the deck from `a` to `b`, in the route's frame.
pub fn over(position: Vec3, a: Vec3, b: Vec3) -> bool {
    let along = b - a;
    let t = f64::from((position - a).dot(along)) / maxf(f64::from(along.length_squared()), 0.001);
    t > -0.05 && t < 1.05 && (f64::from(position.y) - f64::from(a.y)).abs() < 6.0
}

/// A deck as configured.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub rating: f64,
    pub sag_max: f64,
    pub hold: f64,
    pub restore_after: f64,
}

/// A deck between ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Deck {
    pub sag: f64,
    pub peak: f64,
    pub over: f64,
    pub down: f64,
    pub fall: f64,
}

/// What a deck's tick calls for beyond its numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    /// It has just settled under its load.
    pub sagged: bool,
    pub collapse: bool,
    pub stand: bool,
}

impl Deck {
    /// A standing deck: it sags toward the tick's strain and goes when that has been too much for too long.
    pub fn stand(&mut self, rules: &Rules, delta: f64) -> Event {
        let target = clampf(self.peak / rules.rating, 0.0, 1.0) * rules.sag_max;
        let before = self.sag;
        self.sag = crate::move_toward(self.sag, target, delta * GIVE);
        let sagged =
            (self.sag - before).abs() > 0.0 && (self.sag - target).abs() < 0.001 && self.sag > 0.05;
        self.over = if self.peak > rules.rating {
            self.over + delta
        } else {
            0.0
        };
        self.peak = 0.0;
        Event {
            sagged,
            collapse: self.over >= rules.hold,
            stand: false,
        }
    }

    /// A deck that is down: it falls, and is put back when its time is up.
    pub fn lie(&mut self, rules: &Rules, delta: f64) -> Event {
        self.down += delta;
        self.fall += delta;
        self.peak = 0.0;
        Event {
            stand: self.down >= rules.restore_after,
            ..Event::default()
        }
    }

    /// A mirror's deck: it only draws what the authority reported.
    pub fn mirror(&mut self, collapsed: bool, reported: f64, delta: f64) {
        if collapsed {
            self.fall += delta;
        } else {
            self.sag = crate::move_toward(self.sag, reported, delta * GIVE);
        }
    }

    /// Where it is, `rest` being where it was laid.
    pub fn at(&self, rest: &Xform, collapsed: bool) -> Xform {
        if !collapsed {
            return lowered(rest, self.sag);
        }
        let drop = minf(self.fall * self.fall * 4.0, 12.0);
        let axis = Vec3::new(rest.rows[0].z, rest.rows[1].z, rest.rows[2].z);
        let tilt = Xform::from_axis_angle(axis, minf(self.fall * 0.4, 0.6) as f32);
        Xform {
            rows: tilt.mul(rest).rows,
            origin: lowered(rest, drop).origin,
        }
    }
}

fn lowered(rest: &Xform, by: f64) -> Xform {
    Xform {
        rows: rest.rows,
        origin: rest.origin - Vec3::new(0.0, by as f32, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        rating: 1.8,
        sag_max: 0.35,
        hold: 0.3,
        restore_after: 25.0,
    };
    const TICK: f64 = 1.0 / 60.0;

    #[test]
    fn a_trailer_at_rest_is_not_dragged_and_a_moving_one_is_held_back() {
        assert_eq!(drag(Vec3::new(0.04, 0.0, 0.0), 9000.0, 0.008, 1.5), None);
        let force = drag(Vec3::new(10.0, 0.0, 0.0), 9000.0, 0.008, 1.5).unwrap();
        assert!((f64::from(force.x) + 795.6).abs() < 0.01 && force.y == 0.0);
    }

    #[test]
    fn a_trailer_with_no_wheels_divides_by_one() {
        assert_eq!(brake(0.5, 1000.0, 5.0, 0.1, 0), 250.0);
        assert_eq!(brake(0.5, 1000.0, 5.0, 0.1, 2), 125.0);
    }

    #[test]
    fn a_deck_holds_a_bump_and_fails_under_a_load_that_stays() {
        let mut deck = Deck {
            peak: 3.0,
            ..Deck::default()
        };
        assert!(!deck.stand(&RULES, TICK).collapse && deck.peak == 0.0);
        assert!(!deck.stand(&RULES, TICK).collapse && deck.over == 0.0);
        let mut ticks = 0;
        loop {
            deck.peak = 3.0;
            ticks += 1;
            if deck.stand(&RULES, TICK).collapse {
                break;
            }
            assert!(ticks < 60);
        }
        assert!((18..=19).contains(&ticks));
    }

    #[test]
    fn a_settled_deck_says_so_once() {
        let mut deck = Deck::default();
        let mut said = 0;
        for _ in 0..120 {
            deck.peak = 1.0;
            said += i32::from(deck.stand(&RULES, TICK).sagged);
        }
        assert_eq!(said, 1);
        assert!((deck.sag - 0.35 / 1.8).abs() < 1e-9);
    }

    #[test]
    fn a_deck_that_is_down_falls_twelve_metres_and_comes_back_in_time() {
        let mut deck = Deck::default();
        let mut time = 0.0;
        while !deck.lie(&RULES, TICK).stand {
            time += TICK;
            assert!(time < 26.0);
        }
        assert!(time > 24.9);
        assert_eq!(deck.at(&Xform::IDENTITY, true).origin.y, -12.0);
    }

    #[test]
    fn a_mirror_follows_what_it_was_told() {
        let mut deck = Deck::default();
        deck.mirror(false, 0.2, 1.0);
        assert_eq!(deck.sag, 0.2);
        deck.mirror(true, 0.0, 0.5);
        assert_eq!((deck.sag, deck.fall), (0.2, 0.5));
    }

    #[test]
    fn a_load_is_on_a_deck_only_between_its_ends() {
        let (a, b) = (Vec3::new(0.0, 5.0, 0.0), Vec3::new(20.0, 5.0, 0.0));
        assert!(over(Vec3::new(10.0, 6.0, 2.0), a, b));
        assert!(!over(Vec3::new(22.0, 6.0, 0.0), a, b));
        assert!(!over(Vec3::new(10.0, -2.0, 0.0), a, b));
    }
}
