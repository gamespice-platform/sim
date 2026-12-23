//! Bots stepping round the people beside them: the pair loop of game-hide-n-seek's and
//! game-murder-mystery's `_step_round_people`, and the nearest-person query beside it, in the
//! script's order and precision (f32 vectors, f64 script floats).

use gs_sim_math::Vec3;

/// Below this a move is standing still, and is left as it is.
const STILL: f64 = 0.1;
/// Closer than this there is no direction to push in.
const TOUCHING: f64 = 0.001;

/// One person: their feet, whether they are in play (alive and not watching), and the game's own flags.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Person {
    pub at: Vec3,
    pub active: bool,
    pub flags: i32,
}

/// How far somebody is stepped round, over what height, and how hard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub radius: f64,
    pub height: f64,
    pub weight: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            radius: 1.1,
            height: 1.5,
            weight: 2.0,
        }
    }
}

/// The summed push off everybody in play within `rules.radius` of person `me`, in table order.
fn push_off(people: &[Person], rules: &Rules, me: usize) -> Vec3 {
    let at = people[me].at;
    let mut push = Vec3::default();
    for (i, other) in people.iter().enumerate() {
        if i == me || !other.active {
            continue;
        }
        let mut off = at - other.at;
        off.y = 0.0;
        let d = f64::from(off.length());
        if d < rules.radius
            && d > TOUCHING
            && (f64::from(at.y) - f64::from(other.at.y)).abs() < rules.height
        {
            push = push + off.div_scalar(d).scale(rules.radius - d);
        }
    }
    push
}

/// The move (`x` right, `y` forward) person `me` makes instead of `wish` while facing
/// `yaw_degrees`: aside from the people beside them, never back. `me` must be in the table.
pub fn step_round(
    people: &[Person],
    rules: &Rules,
    me: usize,
    wish: [f32; 2],
    yaw_degrees: f64,
) -> [f32; 2] {
    if f64::from((wish[0] * wish[0] + wish[1] * wish[1]).sqrt()) < STILL {
        return wish;
    }
    let mut push = push_off(people, rules, me);
    if push == Vec3::default() {
        return wish;
    }
    let yaw = yaw_degrees * (std::f64::consts::PI / 180.0);
    let forward = Vec3::new(-yaw.sin() as f32, 0.0, -yaw.cos() as f32);
    let right = Vec3::new(yaw.cos() as f32, 0.0, -yaw.sin() as f32);
    let mut world = forward.scale(f64::from(wish[1])) + right.scale(f64::from(wish[0]));
    let heading = world.normalized();
    let against = push.dot(heading);
    if against < 0.0 {
        push = push - heading.scale(f64::from(against));
    }
    world = world + push.scale(rules.weight);
    limit_one([world.dot(right), world.dot(forward)])
}

/// `Vector2.limit_length(1.0)`.
fn limit_one(v: [f32; 2]) -> [f32; 2] {
    let l = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if l > 1.0 { [v[0] / l, v[1] / l] } else { v }
}

/// The person in play nearest `at` whose index is not in `skip`; the first of equals, `None` for nobody.
pub fn nearest(people: &[Person], at: Vec3, skip: &[i32]) -> Option<usize> {
    let mut best = None;
    let mut best_d = f32::INFINITY;
    for (i, p) in people.iter().enumerate() {
        if !p.active || skip.iter().any(|&s| usize::try_from(s) == Ok(i)) {
            continue;
        }
        let d = p.at.distance_to(at);
        if d < best_d {
            best_d = d;
            best = Some(i);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32, z: f32) -> Person {
        Person {
            at: Vec3::new(x, y, z),
            active: true,
            flags: 0,
        }
    }

    const AHEAD: [f32; 2] = [0.0, 1.0];

    #[test]
    fn nobody_near_leaves_the_move() {
        let r = Rules::default();
        let wish = [0.3, 0.4];
        assert_eq!(step_round(&[p(0.0, 0.0, 0.0)], &r, 0, wish, 30.0), wish);
        let far = [p(0.0, 0.0, 0.0), p(1.2, 0.0, 0.0)];
        assert_eq!(step_round(&far, &r, 0, wish, 30.0), wish);
        let above = [p(0.0, 0.0, 0.0), p(0.5, 1.6, 0.0)];
        assert_eq!(step_round(&above, &r, 0, wish, 30.0), wish);
    }

    #[test]
    fn someone_out_of_play_or_on_the_same_spot_is_walked_through() {
        let r = Rules::default();
        let mut people = [p(0.0, 0.0, 0.0), p(0.5, 0.0, 0.0)];
        people[1].active = false;
        assert_eq!(step_round(&people, &r, 0, AHEAD, 0.0), AHEAD);
        let same = [p(0.0, 0.0, 0.0), p(0.0, 0.0, 0.0)];
        assert_eq!(step_round(&same, &r, 0, AHEAD, 0.0), AHEAD);
    }

    #[test]
    fn standing_still_is_left_alone() {
        let people = [p(0.0, 0.0, 0.0), p(0.5, 0.0, 0.0)];
        let wish = [0.05, 0.05];
        assert_eq!(step_round(&people, &Rules::default(), 0, wish, 0.0), wish);
    }

    #[test]
    fn steps_aside_from_somebody_beside_and_stays_in_unit_length() {
        // Yaw 0 faces -z with +x to the right; the other stands to the right, so the step is left.
        let people = [p(0.0, 0.0, 0.0), p(0.5, 0.0, -0.1)];
        let got = step_round(&people, &Rules::default(), 0, AHEAD, 0.0);
        assert!(got[0] < -0.1, "{got:?}");
        assert!(got[1] > 0.0, "{got:?}");
        assert!((got[0] * got[0] + got[1] * got[1]).sqrt() <= 1.000_001);
    }

    #[test]
    fn somebody_dead_ahead_never_pushes_back() {
        let people = [p(0.0, 0.0, 0.0), p(0.0, 0.0, -0.4)];
        let got = step_round(&people, &Rules::default(), 0, AHEAD, 0.0);
        assert!(
            (got[1] - 1.0).abs() < 1e-5 && got[0].abs() < 1e-5,
            "{got:?}"
        );
    }

    #[test]
    fn nearest_skips_and_keeps_the_first_of_equals() {
        let mut people = [p(1.0, 0.0, 0.0), p(-1.0, 0.0, 0.0), p(0.2, 0.0, 0.0)];
        let at = Vec3::default();
        assert_eq!(nearest(&people, at, &[]), Some(2));
        assert_eq!(nearest(&people, at, &[2, -1, 99]), Some(0));
        people[0].active = false;
        assert_eq!(nearest(&people, at, &[2]), Some(1));
        assert_eq!(nearest(&people, at, &[1, 2]), None);
    }
}
