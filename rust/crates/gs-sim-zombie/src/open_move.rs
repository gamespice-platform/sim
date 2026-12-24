//! A far zombie's move in the open by rays instead of a sweep: `zz_zombie_body.gd`'s `_cheap_move`. The binding casts
//! the rays; where they run, what stops the move and where it ends are here, rounded as the script rounds them.

use gs_sim_math::Vec3;

/// A move is no move under this many metres.
const STILL: f64 = 0.0001;
/// How far above the highest lip the low ray runs, in metres.
const OVER_LIP: f64 = 0.05;
/// The chest ray's height as a share of the body's.
const CHEST: f64 = 0.8;

/// The sizes a move is judged by.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub radius: f64,
    pub height: f64,
    /// The highest lip a mover is lifted over.
    pub step_up: f64,
    /// How far under its feet a floor still holds it.
    pub snap: f64,
    /// The steepest floor it walks on, in radians.
    pub floor_angle: f64,
}

/// What a move did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    /// Too short to be one: done, nothing moved.
    Still,
    /// Something is in the way or there is no floor: the caller sweeps.
    Sweep,
    /// It stands here now.
    To(Vec3),
}

/// The move from `at` by `motion`. `ray(from, to)` answers the first hit's position and normal.
pub fn open_move(
    at: Vec3,
    motion: Vec3,
    size: &Size,
    mut ray: impl FnMut(Vec3, Vec3) -> Option<(Vec3, Vec3)>,
) -> Move {
    let length = f64::from(motion.length());
    if length < STILL {
        return Move::Still;
    }
    let ahead = motion.scale((length + size.radius) / length);
    let lip = Vec3::new(0.0, (size.step_up + OVER_LIP) as f32, 0.0);
    for up in [lip, Vec3::new(0.0, (size.height * CHEST) as f32, 0.0)] {
        let from = at + up;
        if ray(from, from + ahead).is_some() {
            return Move::Sweep;
        }
    }
    let to = at + motion;
    match ray(to + lip, to - Vec3::new(0.0, size.snap as f32, 0.0)) {
        Some((floor, normal)) if f64::from(normal.y) >= size.floor_angle.cos() => {
            Move::To(Vec3::new(to.x, floor.y, to.z))
        }
        _ => Move::Sweep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        radius: 0.5,
        height: 2.0,
        step_up: 0.45,
        snap: 0.5,
        floor_angle: 0.872_664_6,
    };
    const MOTION: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    fn floor_at(y: f32, normal: Vec3) -> impl FnMut(Vec3, Vec3) -> Option<(Vec3, Vec3)> {
        move |from, to| (from.y > to.y).then_some((Vec3::new(from.x, y, from.z), normal))
    }

    #[test]
    fn stands_on_the_floor_ahead() {
        let up = Vec3::new(0.0, 1.0, 0.0);
        let got = open_move(Vec3::default(), MOTION, &SIZE, floor_at(0.25, up));
        assert_eq!(got, Move::To(Vec3::new(0.0, 0.25, 1.0)));
    }

    #[test]
    fn casts_low_chest_and_floor_in_the_scripts_order() {
        let mut cast = Vec::new();
        let _ = open_move(Vec3::default(), MOTION, &SIZE, |from, to| {
            cast.push((from, to));
            None
        });
        assert_eq!(
            cast,
            [
                (Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 0.5, 1.5)),
                (Vec3::new(0.0, 1.6, 0.0), Vec3::new(0.0, 1.6, 1.5)),
                (Vec3::new(0.0, 0.5, 1.0), Vec3::new(0.0, -0.5, 1.0)),
            ]
        );
    }

    #[test]
    fn sweeps_at_a_wall_a_ledge_and_a_slope() {
        let at = Vec3::default();
        let mut asked = 0;
        let wall = open_move(at, MOTION, &SIZE, |from, _| {
            asked += 1;
            Some((from, Vec3::new(0.0, 0.0, -1.0)))
        });
        assert_eq!((wall, asked), (Move::Sweep, 1));
        assert_eq!(open_move(at, MOTION, &SIZE, |_, _| None), Move::Sweep);
        let steep = Vec3::new(0.0, 0.6, 0.8);
        assert_eq!(
            open_move(at, MOTION, &SIZE, floor_at(0.0, steep)),
            Move::Sweep
        );
    }

    #[test]
    fn a_hair_of_motion_is_no_move() {
        let got = open_move(Vec3::default(), Vec3::default(), &SIZE, |_, _| {
            panic!("no ray")
        });
        assert_eq!(got, Move::Still);
    }
}
