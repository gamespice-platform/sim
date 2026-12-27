//! A stand-in's next corner: game-hide-n-seek's `HsBots._next_corner` with `_pass_within` and
//! `_body_clear`, to the bit and in the script's order. The rays are the caller's (`clear(from, to)`).

use gs_sim_math::Vec3;

/// The body and the walk's constants, at the script's own `f64`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    /// `BODY_RADIUS`.
    pub radius: f64,
    /// `BODY_STEP`: a line that climbs more is not asked.
    pub step: f64,
    /// `CORNER_CLOSE`: nearer than this a corner is passed without asking the way on.
    pub corner_close: f64,
    /// A corner further than this in height is another storey's.
    pub level: f64,
}

fn flat(from: Vec3, to: Vec3) -> (f32, f32) {
    (to.x - from.x, to.z - from.z)
}

fn length((x, y): (f32, f32)) -> f64 {
    f64::from((x * x + y * y).sqrt())
}

/// `_pass_within`: how near a corner counts as passed, less where the path turns sharply.
pub fn pass_within(path: &[Vec3], i: usize) -> f64 {
    if i == 0 || i + 1 >= path.len() {
        return 0.5;
    }
    let into = flat(path[i - 1], path[i]);
    let out = flat(path[i], path[i + 1]);
    if length(into) < 0.01 || length(out) < 0.01 {
        return 0.5;
    }
    let cross = into.0 * out.1 - into.1 * out.0;
    let dot = into.0 * out.0 + into.1 * out.1;
    let turn = f64::from(cross.atan2(dot)).abs();
    if turn < 45.0 * (std::f64::consts::PI / 180.0) {
        0.5
    } else {
        0.3
    }
}

/// [`hop_and_duck`]'s bits.
pub const JUMP: u8 = 1;
pub const CROUCH: u8 = 2;

/// Whether a walker hops or ducks on its way: [`JUMP`] when the corner is more than a step up, it
/// is grounded and a jump link's foot is near; [`CROUCH`] when the way over its head one pace
/// along `dir` is not `clear`. `height` is the standing body's.
#[allow(clippy::too_many_arguments)]
pub fn hop_and_duck(
    rules: &Rules,
    at: Vec3,
    corner: Vec3,
    dir: Vec3,
    height: f64,
    grounded: bool,
    feet: &mut dyn Iterator<Item = Vec3>,
    clear: &mut dyn FnMut(Vec3, Vec3) -> bool,
) -> u8 {
    let mut bits = 0;
    if f64::from(corner.y) - f64::from(at.y) > rules.step + 0.05
        && grounded
        && feet.any(|foot| {
            let (x, z) = flat(at, foot);
            f64::from(Vec3::new(x, 0.0, z).length()) < 1.2
                && (f64::from(foot.y) - f64::from(at.y)).abs() < 0.6
        })
    {
        bits |= JUMP;
    }
    if f64::from(dir.length()) > 0.01 {
        let ahead = at + dir.normalized().scale(0.6);
        let low = ahead + Vec3::new(0.0, 0.5, 0.0);
        let high = ahead + Vec3::new(0.0, (height + 0.05) as f32, 0.0);
        if !clear(low, high) {
            bits |= CROUCH;
        }
    }
    bits
}

/// `_body_clear`: whether a body walking straight from `at` to `to` meets nothing on three lines
/// at two heights.
pub fn body_clear(
    rules: &Rules,
    at: Vec3,
    to: Vec3,
    clear: &mut dyn FnMut(Vec3, Vec3) -> bool,
) -> bool {
    if (f64::from(to.y) - f64::from(at.y)).abs() > rules.step {
        return true;
    }
    let (x, z) = flat(at, to);
    let way = Vec3::new(x, 0.0, z);
    if f64::from(way.length()) < 0.05 {
        return true;
    }
    let side = way
        .normalized()
        .cross(Vec3::new(0.0, 1.0, 0.0))
        .scale(rules.radius);
    let end = Vec3::new(to.x, at.y, to.z);
    [0.47f32, 0.97].iter().all(|&height| {
        let up = Vec3::new(0.0, height, 0.0);
        [Vec3::default(), side, -side]
            .iter()
            .all(|&off| clear(at + up + off, end + up + off))
    })
}

/// `_next_corner`: the corner a walker at `at` is on its way to, from `corner` on.
pub fn next_corner(
    rules: &Rules,
    path: &[Vec3],
    corner: usize,
    at: Vec3,
    clear: &mut dyn FnMut(Vec3, Vec3) -> bool,
) -> usize {
    let mut corner = corner;
    while corner + 1 < path.len() {
        let here = path[corner];
        let near = length(flat(at, here));
        let passed = near < pass_within(path, corner)
            && (f64::from(here.y) - f64::from(at.y)).abs() < rules.level;
        if !passed || (near > rules.corner_close && !body_clear(rules, at, path[corner + 1], clear))
        {
            break;
        }
        corner += 1;
    }
    corner
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        radius: 0.35,
        step: 0.4,
        corner_close: 0.2,
        level: 0.9,
    };

    fn at(x: f32, z: f32) -> Vec3 {
        Vec3::new(x, 0.0, z)
    }

    #[test]
    fn a_sharp_turn_is_passed_closer() {
        let path = [at(0.0, 0.0), at(2.0, 0.0), at(4.0, 0.1), at(4.0, 3.0)];
        assert_eq!(pass_within(&path, 0), 0.5);
        assert_eq!(pass_within(&path, 1), 0.5);
        assert_eq!(pass_within(&path, 2), 0.3);
        assert_eq!(pass_within(&path, 3), 0.5);
    }

    #[test]
    fn a_corner_is_passed_when_near_and_the_way_on_is_clear() {
        let path = [at(0.0, 0.0), at(2.0, 0.0), at(4.0, 0.0)];
        let mut open = |_: Vec3, _: Vec3| true;
        let mut shut = |_: Vec3, _: Vec3| false;
        assert_eq!(next_corner(&RULES, &path, 0, at(0.4, 0.0), &mut open), 1);
        assert_eq!(next_corner(&RULES, &path, 0, at(0.4, 0.0), &mut shut), 0);
        assert_eq!(next_corner(&RULES, &path, 0, at(0.1, 0.0), &mut shut), 1);
        assert_eq!(next_corner(&RULES, &path, 0, at(0.6, 0.0), &mut open), 0);
        // The last corner is never passed, and another storey's is not near.
        assert_eq!(next_corner(&RULES, &path, 2, at(4.0, 0.0), &mut open), 2);
        let above = Vec3::new(0.1, 1.0, 0.0);
        assert_eq!(next_corner(&RULES, &path, 0, above, &mut open), 0);
        assert_eq!(next_corner(&RULES, &[], 0, above, &mut open), 0);
    }

    #[test]
    fn a_body_is_six_lines_wide() {
        let mut asked = Vec::new();
        let mut clear = |from: Vec3, to: Vec3| {
            asked.push((from, to));
            true
        };
        assert!(body_clear(&RULES, at(0.0, 0.0), at(2.0, 0.0), &mut clear));
        assert_eq!(asked.len(), 6);
        assert_eq!(asked[1].0, Vec3::new(0.0, 0.47, 0.35));
        assert_eq!(asked[2].1, Vec3::new(2.0, 0.47, -0.35));
        let up = Vec3::new(2.0, 0.5, 0.0);
        assert!(body_clear(&RULES, at(0.0, 0.0), up, &mut |_, _| false));
    }
}

#[cfg(test)]
mod hop_tests {
    use super::*;

    #[test]
    fn jumps_at_a_near_foot_and_ducks_under_a_blocked_head() {
        let rules = Rules {
            radius: 0.35,
            step: 0.4,
            corner_close: 0.2,
            level: 1.0,
        };
        let at = Vec3::default();
        let up = Vec3::new(0.0, 1.0, 1.0);
        let along = Vec3::new(0.0, 0.0, 1.0);
        let near = [Vec3::new(0.5, 0.0, 0.5)];
        let far = [Vec3::new(3.0, 0.0, 0.0)];
        let ask = |feet: &[Vec3], grounded, open: bool| {
            hop_and_duck(
                &rules,
                at,
                up,
                along,
                1.8,
                grounded,
                &mut feet.iter().copied(),
                &mut |_, _| open,
            )
        };
        assert_eq!(ask(&near, true, true), JUMP);
        assert_eq!(ask(&near, false, true), 0);
        assert_eq!(ask(&far, true, false), CROUCH);
        assert_eq!(ask(&near, true, false), JUMP | CROUCH);
    }
}
