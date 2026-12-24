//! Bots steering off the team mates they would walk inside: gs-bot's `GSBotSpacing` (its `pushes` over a
//! [`Grid`], `nudge` and `_tie`) in the script's order and precision (f32 vectors, f64 script floats).

use crate::Grid;
use gs_sim_math::Vec3;

/// The smallest cell side of the grid, metres.
const CELL: f64 = 0.5;

/// Which bodies stand close to another, and the push that parts those of one group.
#[derive(Default)]
pub struct Spacing {
    grid: Grid,
    near: Vec<i32>,
    done: Vec<i32>,
}

impl Spacing {
    /// Whether each body of `at` has another within `radius`. Nobody else can be pushed, whatever their groups are.
    pub fn crowded(&mut self, at: &[Vec3], radius: f64) -> Vec<bool> {
        self.grid = Grid::new(radius.max(CELL));
        for (i, p) in at.iter().enumerate() {
            self.grid.add(i as i64, *p);
        }
        at.iter()
            .map(|p| {
                self.grid.near(*p, radius, &mut self.near);
                self.near.len() > 1
            })
            .collect()
    }

    /// `GSBotSpacing.pushes`: a unit flat push (or zero) per body, away from the others of its group within `radius`.
    /// A body of a negative group is neither pushed nor avoided.
    pub fn pushes(&mut self, ids: &[i64], at: &[Vec3], groups: &[i32], radius: f64) -> Vec<Vec3> {
        let mut out = vec![Vec3::default(); ids.len()];
        if radius <= 0.0 {
            return out;
        }
        self.done.clear();
        for &group in groups {
            if group < 0 || self.done.contains(&group) {
                continue;
            }
            self.done.push(group);
            let rows = || (0..ids.len()).filter(|&i| groups[i] == group);
            self.grid = Grid::new(radius.max(CELL));
            for i in rows() {
                self.grid.add(ids[i], at[i]);
            }
            for i in rows() {
                let row = self.grid.index_of(ids[i]);
                out[i] = self
                    .grid
                    .separation(row, at[i], radius, radius, tie(ids[i]));
            }
        }
        out
    }
}

/// `GSBotSpacing._tie`: where a body goes that stands exactly on another.
pub fn tie(id: i64) -> Vec3 {
    let turn = (id % 1024) as f64 * 2.399963;
    Vec3::new(turn.cos() as f32, 0.0, turn.sin() as f32)
}

/// `GSBotSpacing.nudge`: `stick` (x right, y forward) with `weight` of the world space `push` added for a view of `yaw`
/// degrees, no longer than a full input.
pub fn nudge(stick: [f32; 2], yaw: f64, push: Vec3, weight: f64) -> [f32; 2] {
    if push == Vec3::default() {
        return stick;
    }
    let r = yaw * (std::f64::consts::PI / 180.0);
    let (x, z) = (f64::from(push.x), f64::from(push.z));
    let right = (x * r.cos() - z * r.sin()) as f32;
    let ahead = (-x * r.sin() - z * r.cos()) as f32;
    let share = weight as f32;
    let (sx, sy) = (stick[0] + right * share, stick[1] + ahead * share);
    let length = (sx * sx + sy * sy).sqrt();
    if length > 1.0 {
        [sx / length, sy / length]
    } else {
        [sx, sy]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn team_mates_part_and_enemies_do_not() {
        let at = [v(0.0, 0.0, 0.0), v(0.3, 0.0, 0.0), v(0.1, 0.0, 0.0)];
        let push = Spacing::default().pushes(&[1, 2, 3], &at, &[1, 1, 2], 0.9);
        assert_eq!(push, [v(-1.0, 0.0, 0.0), v(1.0, 0.0, 0.0), Vec3::default()]);
        let none = Spacing::default().pushes(&[1, 2, 3], &at, &[-1, -1, -1], 0.9);
        assert_eq!(none, [Vec3::default(); 3]);
    }

    #[test]
    fn leaving_out_the_uncrowded_changes_no_push() {
        let mut seed = 7u32;
        let mut roll = |span: f32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 * span
        };
        let mut pushed = 0;
        for _ in 0..200 {
            let at: Vec<Vec3> = (0..24)
                .map(|_| v(roll(8.0) - 4.0, roll(1.0), roll(8.0) - 4.0))
                .collect();
            let ids: Vec<i64> = (0..24).map(|i| 100 - i).collect();
            let groups: Vec<i32> = (0..24).map(|_| roll(3.0) as i32 - 1).collect();
            let mut spacing = Spacing::default();
            let all = spacing.pushes(&ids, &at, &groups, 0.9);
            let crowded = spacing.crowded(&at, 0.9);
            let kept: Vec<usize> = (0..24).filter(|&i| crowded[i]).collect();
            let some = spacing.pushes(
                &kept.iter().map(|&i| ids[i]).collect::<Vec<_>>(),
                &kept.iter().map(|&i| at[i]).collect::<Vec<_>>(),
                &kept.iter().map(|&i| groups[i]).collect::<Vec<_>>(),
                0.9,
            );
            for i in 0..24 {
                let got = kept
                    .iter()
                    .position(|&k| k == i)
                    .map_or(Vec3::default(), |k| some[k]);
                assert_eq!(got, all[i]);
                pushed += usize::from(got != Vec3::default());
            }
        }
        assert!(pushed > 200, "{pushed}");
    }

    #[test]
    fn a_nudge_turns_with_the_view_and_stays_a_full_input() {
        assert_eq!(nudge([0.2, 0.4], 30.0, Vec3::default(), 0.6), [0.2, 0.4]);
        let right = nudge([0.0, 0.0], 0.0, v(1.0, 0.0, 0.0), 0.6);
        assert_eq!(right, [0.6, 0.0]);
        let turned = nudge([0.0, 0.0], 90.0, v(1.0, 0.0, 0.0), 0.6);
        assert!((turned[1] + 0.6).abs() < 1e-6 && turned[0].abs() < 1e-6);
        let full = nudge([0.0, 1.0], 0.0, v(1.0, 0.0, 0.0), 0.6);
        assert!((full[0].hypot(full[1]) - 1.0).abs() < 1e-6 && full[0] > 0.5);
    }
}
