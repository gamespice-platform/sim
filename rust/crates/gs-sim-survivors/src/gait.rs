//! A stand-in's legs: whether its command of this tick also holds sprint, and crouch for a slide into the end of a run.
//! The button bits are `GSFpsCommand`'s. No Godot binding yet: it has to read the roster itself, in one call a drive.

const JUMP: i64 = 1;
const CROUCH: i64 = 1 << 1;
const SPRINT: i64 = 1 << 2;
const WALK: i64 = 1 << 3;

/// A run with more than this left to go is sprinted, metres.
pub const SPRINT_FROM: f64 = 3.0;
/// A sprint with no more than this left to go ends in a slide, metres.
pub const SLIDE_FROM: f64 = 7.0;
/// Least forward share of the move that sprints.
const FORWARD: f32 = 0.7;

/// What a stand-in's legs are asked from.
#[derive(Clone, Copy, Debug)]
pub struct Gait {
    pub buttons: i64,
    /// The command's move, forward part.
    pub forward: f32,
    /// Horizontal metres left of a run the stand-in is not aiming on, or less than 0 when it is not running.
    pub run: f64,
    /// Horizontal speed, m/s.
    pub speed: f64,
    pub sliding: bool,
    pub sprinting: bool,
    pub grounded: bool,
    /// Another slide may not start yet.
    pub cooling: bool,
}

/// The command's buttons with sprint and crouch added. A slide under way is held whatever else the stand-in does: letting
/// go of crouch ends it.
pub fn gait(g: &Gait, slide_speed: f64) -> i64 {
    if g.sliding {
        return g.buttons | SPRINT | CROUCH;
    }
    if g.run <= SPRINT_FROM || g.forward < FORWARD || g.buttons & (JUMP | CROUCH | WALK) != 0 {
        return g.buttons;
    }
    let slides =
        g.run <= SLIDE_FROM && g.sprinting && g.grounded && !g.cooling && g.speed >= slide_speed;
    g.buttons | SPRINT | if slides { CROUCH } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(run: f64) -> Gait {
        Gait {
            buttons: 0,
            forward: 1.0,
            run,
            speed: 6.0,
            sliding: false,
            sprinting: true,
            grounded: true,
            cooling: false,
        }
    }

    #[test]
    fn sprints_a_long_run_and_slides_into_its_end() {
        assert_eq!(gait(&running(20.0), 5.0), SPRINT);
        assert_eq!(gait(&running(5.0), 5.0), SPRINT | CROUCH);
        assert_eq!(gait(&running(2.0), 5.0), 0);
    }

    #[test]
    fn no_slide_slow_cooling_airborne_or_from_a_walk() {
        assert_eq!(gait(&running(5.0), 9.0), SPRINT);
        let cooling = Gait {
            cooling: true,
            ..running(5.0)
        };
        assert_eq!(gait(&cooling, 5.0), SPRINT);
        let air = Gait {
            grounded: false,
            ..running(5.0)
        };
        assert_eq!(gait(&air, 5.0), SPRINT);
        let walking = Gait {
            buttons: WALK,
            ..running(20.0)
        };
        assert_eq!(gait(&walking, 5.0), WALK);
        let sideways = Gait {
            forward: 0.2,
            ..running(20.0)
        };
        assert_eq!(gait(&sideways, 5.0), 0);
    }

    #[test]
    fn a_slide_is_held_while_the_stand_in_fights() {
        let sliding = Gait {
            sliding: true,
            ..running(-1.0)
        };
        assert_eq!(gait(&sliding, 5.0), SPRINT | CROUCH);
    }
}
