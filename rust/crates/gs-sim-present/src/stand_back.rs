//! Where a death camera stands off a body: straight away from the killer when the whole distance is clear, else the first
//! clear turn either way, else the roomiest. Chosen on a death's first frame and kept, so the camera does not swing.
//! The one thing asked of the level is `clear(from, to)`: how far a camera-sized sphere gets, in metres.

use gs_sim_math::Vec3;
use std::f64::consts::PI;

/// Turns from "away from the killer", radians, in the order tried.
const TURNS: [f64; 8] = [
    0.0,
    PI / 4.0,
    -PI / 4.0,
    PI / 2.0,
    -PI / 2.0,
    PI * 0.75,
    -PI * 0.75,
    PI,
];
/// Shares of the height asked for that the body camera tries, for a ceiling that blocks every turn at full height.
const HEIGHT_SHARES: [f64; 3] = [1.0, 0.55, 0.22];
/// Metres from the body under which a kept choice is looked at again, once.
const MIN_STAND_OFF: f64 = 1.2;
/// Metres a new choice has to gain before the camera cuts to it.
const RECUT_GAIN: f64 = 0.3;
const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

/// How far back and how high the eye stands.
#[derive(Clone, Copy, Debug)]
pub struct Reach {
    pub distance: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug)]
struct Kept {
    death: Vec3,
    offset: Vec3,
    /// Its one second look is spent.
    recut: bool,
}

/// One viewer's choices, each kept for the death it was made for.
#[derive(Clone, Copy, Debug, Default)]
pub struct StandBack {
    hidden: Option<(Vec3, bool)>,
    side: Option<(Vec3, Vec3)>,
    body: Option<Kept>,
}

type Clear<'a> = &'a mut dyn FnMut(Vec3, Vec3) -> f64;

/// `away` turned about the vertical, as `Vector3.rotated(UP, turn)` is.
fn turned(away: Vec3, turn: f64) -> Vec3 {
    let (sin, cos) = (turn.sin() as f32, turn.cos() as f32);
    Vec3::new(
        away.x * cos + away.z * sin,
        away.y,
        away.z * cos - away.x * sin,
    )
}

/// `away` flat and of length one; towards +Z when there is nothing of it.
pub fn flat(away: Vec3) -> Vec3 {
    let away = Vec3::new(away.x, 0.0, away.z);
    if away.length_squared() > 0.0001 {
        away.normalized()
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    }
}

/// How far from `body` an eye wanted at `eye` is once the level has pulled it toward `pivot`, and whether nothing did.
fn stand_off(body: Vec3, pivot: Vec3, eye: Vec3, clear: Clear) -> (f64, bool) {
    let reach = clear(pivot, eye);
    let at = pivot + (eye - pivot).normalized().scale(reach);
    let whole = reach >= f64::from(pivot.distance_to(eye)) - 0.001;
    (f64::from(body.distance_to(at)), whole)
}

impl StandBack {
    /// Whether the killer is out of sight, judged by `judge` once for a death at `death`.
    pub fn hidden(&mut self, death: Vec3, judge: impl FnOnce() -> bool) -> bool {
        if let Some((at, hidden)) = self.hidden
            && at.is_equal_approx(death)
        {
            return hidden;
        }
        let hidden = judge();
        self.hidden = Some((death, hidden));
        hidden
    }

    /// The way across the floor to stand from `death`, `away` first. The eye is pulled toward `pivot`.
    pub fn side(
        &mut self,
        death: Vec3,
        pivot: Vec3,
        away: Vec3,
        reach: Reach,
        clear: Clear,
    ) -> Vec3 {
        if let Some((at, side)) = self.side
            && at.is_equal_approx(death)
        {
            return side;
        }
        let (mut chosen, mut most) = (away, -1.0);
        for turn in TURNS {
            let dir = turned(away, turn);
            let eye = death + dir.scale(reach.distance) + UP.scale(reach.height);
            let room = clear(pivot, eye) / f64::from(pivot.distance_to(eye)).max(0.001);
            if room > most + 0.001 {
                (chosen, most) = (dir, room);
            }
            if room > 0.999 {
                break;
            }
        }
        self.side = Some((death, chosen));
        chosen
    }

    /// The eye's offset from `body`: the first height, then the first turn, whose whole line from `pivot` is clear, else
    /// the one that leaves the eye furthest off. Chosen again at most once, when a falling body has carried the kept one
    /// to within `MIN_STAND_OFF`.
    pub fn offset(
        &mut self,
        death: Vec3,
        body: Vec3,
        pivot: Vec3,
        away: Vec3,
        reach: Reach,
        clear: Clear,
    ) -> Vec3 {
        let kept = self.body.filter(|k| k.death.is_equal_approx(death));
        let next = match kept {
            Some(k) if k.recut => return k.offset,
            Some(k) => {
                let had = stand_off(body, pivot, body + k.offset, clear).0;
                if had >= MIN_STAND_OFF {
                    return k.offset;
                }
                let (better, room) = search(body, pivot, away, reach, clear);
                let gains = room >= had + RECUT_GAIN;
                Kept {
                    offset: if gains { better } else { k.offset },
                    recut: true,
                    ..k
                }
            }
            None => Kept {
                death,
                offset: search(body, pivot, away, reach, clear).0,
                recut: false,
            },
        };
        self.body = Some(next);
        next.offset
    }
}

/// The offset to stand at and how far off the body that leaves the eye.
fn search(body: Vec3, pivot: Vec3, away: Vec3, reach: Reach, clear: Clear) -> (Vec3, f64) {
    let mut chosen = away.scale(reach.distance) + UP.scale(reach.height);
    let mut most = -1.0;
    for share in HEIGHT_SHARES {
        for turn in TURNS {
            let offset = turned(away, turn).scale(reach.distance) + UP.scale(reach.height * share);
            let (room, whole) = stand_off(body, pivot, body + offset, clear);
            if whole {
                return (offset, room);
            }
            if room > most + 0.001 {
                (chosen, most) = (offset, room);
            }
        }
    }
    (chosen, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REACH: Reach = Reach {
        distance: 2.5,
        height: 1.8,
    };
    const AWAY: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    fn open(a: Vec3, b: Vec3) -> f64 {
        f64::from(a.distance_to(b))
    }

    #[test]
    fn stands_straight_back_in_the_open() {
        let mut s = StandBack::default();
        assert_eq!(s.side(Vec3::ZERO, UP, AWAY, REACH, &mut open), AWAY);
        let at = s.offset(Vec3::ZERO, Vec3::ZERO, UP, AWAY, REACH, &mut open);
        assert_eq!(at, Vec3::new(0.0, 1.8, 2.5));
    }

    #[test]
    fn turns_from_a_wall_and_keeps_its_choice() {
        let mut s = StandBack::default();
        let mut wall = |a: Vec3, b: Vec3| if b.z > 0.1 { 0.1 } else { open(a, b) };
        let side = s.side(Vec3::ZERO, UP, AWAY, REACH, &mut wall);
        assert!(side.z < 0.1 && side.x > 0.9);
        assert_eq!(s.side(Vec3::ZERO, UP, AWAY, REACH, &mut open), side);
        assert_eq!(s.side(AWAY, UP, AWAY, REACH, &mut open), AWAY);
    }

    #[test]
    fn a_low_ceiling_lowers_the_eye() {
        let mut s = StandBack::default();
        let mut roof = |a: Vec3, b: Vec3| if b.y > 1.0 { 0.2 } else { open(a, b) };
        let at = s.offset(Vec3::ZERO, Vec3::ZERO, UP, AWAY, REACH, &mut roof);
        assert!(at.y <= 1.0 && at.z > 2.4);
    }

    #[test]
    fn hidden_is_judged_once_a_death() {
        let mut s = StandBack::default();
        assert!(s.hidden(Vec3::ZERO, || true));
        assert!(s.hidden(Vec3::ZERO, || false));
        assert!(!s.hidden(AWAY, || false));
    }
}
