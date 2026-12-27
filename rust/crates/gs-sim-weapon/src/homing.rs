//! Guided munitions and the cones that pick for them: an infrared or top-attack seeker turning a projectile toward its
//! mark, the lock that builds while a launcher holds its cone on one, and the directional mine's trigger.

use crate::bullet::{V3, add, dot, length, normalized, scale, sub};

/// How a seeker flies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Homing {
    /// Radians a second it can turn.
    pub turn: f64,
    /// Top attack: it flies this far above the mark until it is this close over the ground, then dives. 0 flies straight.
    pub loft: f64,
}

/// The velocity after one tick of turning toward `target`, at the same speed.
pub fn steer(velocity: V3, position: V3, target: V3, homing: &Homing, delta: f64) -> V3 {
    let speed = f64::from(length(velocity));
    let mut aim = target;
    if homing.loft > 0.0 {
        let away = sub(target, position);
        if f64::from(away[0].hypot(away[2])) > homing.loft {
            aim = add(aim, [0.0, homing.loft as f32, 0.0]);
        }
    }
    let to = sub(aim, position);
    if speed <= 0.0 || f64::from(length(to)) <= 0.0 {
        return velocity;
    }
    let (now, want) = (normalized(velocity), normalized(to));
    let angle = f64::from(dot(now, want).clamp(-1.0, 1.0)).acos();
    let step = (homing.turn * delta).max(0.0);
    if angle <= step {
        return scale(want, speed);
    }
    let mut side = sub(want, scale(now, f64::from(dot(now, want))));
    if length(side) < 1e-4 {
        // Dead astern: any way round will do.
        side = if now[1].abs() < 0.9 {
            [-now[2], 0.0, now[0]]
        } else {
            [1.0, 0.0, 0.0]
        };
    }
    let turned = add(scale(now, step.cos()), scale(normalized(side), step.sin()));
    scale(normalized(turned), speed)
}

/// The point nearest the middle of the cone, within `range`; `cos_half` is the cosine of its half angle.
pub fn cone_pick(from: V3, forward: V3, cos_half: f64, range: f64, points: &[V3]) -> Option<usize> {
    let forward = normalized(forward);
    let mut best: Option<(usize, f64)> = None;
    for (i, &point) in points.iter().enumerate() {
        let to = sub(point, from);
        let far = f64::from(length(to));
        if far <= 0.0 || far > range {
            continue;
        }
        let on = f64::from(dot(normalized(to), forward));
        if on >= cos_half && best.is_none_or(|(_, b)| on > b) {
            best = Some((i, on));
        }
    }
    best.map(|(i, _)| i)
}

/// One launcher's lock: the mark it is on and for how many ticks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lock {
    pub mark: Option<i64>,
    pub ticks: i64,
}

impl Lock {
    /// Counts `seen` for this tick; another mark, or none, starts over.
    pub fn step(&mut self, seen: Option<i64>) {
        self.ticks = match seen {
            Some(_) if seen == self.mark => self.ticks + 1,
            Some(_) => 1,
            None => 0,
        };
        self.mark = seen;
    }

    pub fn locked(&self, need: i64) -> Option<i64> {
        self.mark.filter(|_| self.ticks >= need)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 66.0;

    #[test]
    fn a_seeker_turns_no_faster_than_it_can_and_keeps_its_speed() {
        let homing = Homing {
            turn: 1.0,
            loft: 0.0,
        };
        let v = steer([0.0, 0.0, -40.0], [0.0; 3], [10.0, 0.0, 0.0], &homing, DT);
        assert!((f64::from(length(v)) - 40.0).abs() < 1e-3);
        let turned = f64::from(dot(normalized(v), [0.0, 0.0, -1.0])).acos();
        assert!((turned - DT).abs() < 1e-3 && v[0] > 0.0);
    }

    #[test]
    fn a_top_attack_climbs_far_out_and_dives_close_in() {
        let homing = Homing {
            turn: 10.0,
            loft: 30.0,
        };
        let far = steer([0.0, 0.0, -40.0], [0.0; 3], [0.0, 0.0, -200.0], &homing, DT);
        assert!(far[1] > 0.0);
        let near = steer(
            [0.0, 0.0, -40.0],
            [0.0, 30.0, -190.0],
            [0.0, 0.0, -200.0],
            &homing,
            DT,
        );
        assert!(near[1] < 0.0);
    }

    #[test]
    fn a_seeker_with_its_mark_astern_comes_round() {
        let homing = Homing {
            turn: 2.0,
            loft: 0.0,
        };
        let v = steer([0.0, 0.0, -40.0], [0.0; 3], [0.0, 0.0, 50.0], &homing, DT);
        assert!(v[2] > -40.0 && (f64::from(length(v)) - 40.0).abs() < 1e-3);
    }

    #[test]
    fn a_cone_picks_the_point_nearest_its_middle() {
        let points = [
            [3.0, 0.0, -10.0],
            [0.5, 0.0, -10.0],
            [0.0, 0.0, 5.0],
            [0.0, 0.0, -90.0],
        ];
        let pick = cone_pick([0.0; 3], [0.0, 0.0, -1.0], 0.9, 50.0, &points);
        assert_eq!(pick, Some(1));
        assert_eq!(
            cone_pick([0.0; 3], [1.0, 0.0, 0.0], 0.99, 50.0, &points),
            None
        );
    }

    #[test]
    fn a_lock_builds_on_one_mark_and_starts_over_on_another() {
        let mut lock = Lock::default();
        lock.step(Some(4));
        lock.step(Some(4));
        assert_eq!(lock.locked(2), Some(4));
        lock.step(Some(5));
        assert_eq!(lock.locked(2), None);
        lock.step(None);
        assert_eq!(lock.ticks, 0);
    }
}
