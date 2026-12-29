//! A drawn leg's next few turns, planned together ([`Plan::solve`]).
//!
//! A leg that may only speed up so fast ([`crate::track::TrackTune::last_accel`]) and looks at this frame's pose alone
//! brakes too late: it runs past the plant and drags the foot back over the floor. The even mean the legs are drawn as
//! runs some frames late, so the pose of the next frames is known already. This finds the change of turn of both bones
//! over [`FRAMES`] frames, each within the bound, that stays nearest those poses while a planted foot stands still.

use crate::track::{add, conj, cross, length, scale, turn_of, turned_by};
use gs_sim_math::{Quat, Vec3, quat_mul, quat_normalized};

/// Frames planned: this one and the next two.
pub(crate) const FRAMES: usize = 3;
const VARS: usize = 2 * FRAMES * 3;
/// Each bone's change of turn in each frame, radians: bone, frame, axis.
pub(crate) type Turns = [f32; VARS];

/// What a radian off the pose weighs, a metre at a planted ankle and a metre it moves between frames, under a body that
/// stands and under one that moves; against a metre at a swinging ankle. A moving body's foot stands rather than keeping
/// to its pose, which swings past it.
const POSED: [f64; 2] = [1.0, 0.5];
const PLANTED: [f64; 2] = [3.0, 1.0];
const STILL: [f64; 2] = [3.0, 20.0];
/// What a metre under the floor weighs.
const FLOOR: f64 = 10.0;
/// An ankle this far in the floor is let be, metres.
const SINKS: f64 = 0.005;
/// What a metre off the pose's height over the floor weighs at a foot on it, fading out [`LANDS`] metres over it: a foot
/// that comes down early slides, one that comes down late never stands.
const HEIGHT: f64 = 20.0;
const LANDS: f64 = 0.1;
/// This far from where it was drawn, metres, a foot is not held still any more.
const STRAYS: f64 = 0.1;
/// How much more than the bound a leg may change whose planted foot misses its pose by [`MISSES`] metres, as a share.
const WIDER: f64 = 1.0;
const MISSES: f64 = 0.02;
const STEPS: usize = 60;

/// Where the leg should be in one frame.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Aim {
    /// The upper and lower bone.
    pub turns: [Quat; 2],
    /// The ankle in the world, and its height over the floor, metres.
    pub ankle: Vec3,
    pub over: f64,
    pub planted: bool,
}

/// One leg's plan.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plan {
    pub aims: [Aim; FRAMES],
    /// The bones as drawn last, and their turn in one frame at that speed.
    pub drawn: [Quat; 2],
    pub turning: [[f64; 3]; 2],
    /// How the ankle moves in the skeleton per radian about each axis of each bone.
    pub moves: [[[f64; 3]; 3]; 2],
    /// The world's axes for the skeleton's.
    pub world: [[f64; 3]; 3],
    /// How much higher the ankle gets per metre along each of the skeleton's axes; none without a floor.
    pub up: Option<[f64; 3]>,
    /// The ankle as last drawn, in the world.
    pub seen: Option<Vec3>,
    /// How much the body moves along the ground: 0 stands, 1 moves.
    pub goes: f64,
    /// The most a bone's turn may change in a frame, radians; up to [`WIDER`] more to reach a planted foot.
    pub most: f64,
}

/// How a point `arm` away moves per radian about each of the parent's axes, which stand as `axes`.
pub(crate) fn moved(axes: [[f64; 3]; 3], arm: [f64; 3]) -> [[f64; 3]; 3] {
    axes.map(|axis| cross(axis, arm))
}

/// `v`'s mix of `axes`.
fn mix(axes: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    add(
        add(scale(axes[0], v[0]), scale(axes[1], v[1])),
        scale(axes[2], v[2]),
    )
}

/// How often a change of turn in frame `m` counts by the end of frame `j`.
fn counts(j: usize, m: usize) -> f64 {
    if m <= j { (j + 1 - m) as f64 } else { 0.0 }
}

/// The least-squares rows, summed.
struct Rows {
    g: [[f64; VARS]; VARS],
    rhs: [f64; VARS],
}

impl Rows {
    fn add(&mut self, row: &[f64; VARS], rhs: f64, weight: f64) {
        let w = weight * weight;
        for (i, &a) in row.iter().enumerate() {
            if a == 0.0 {
                continue;
            }
            for (into, &b) in self.g[i].iter_mut().zip(row) {
                *into += w * a * b;
            }
            self.rhs[i] += w * a * rhs;
        }
    }
}

fn product(m: &[[f32; VARS]; VARS], v: &Turns) -> Turns {
    let mut out = [0.0; VARS];
    for (into, row) in out.iter_mut().zip(m) {
        *into = row.iter().zip(v).map(|(a, b)| a * b).sum();
    }
    out
}

/// The largest factor `m` stretches by, a little over.
fn stretch(m: &[[f32; VARS]; VARS]) -> f32 {
    let mut v: Turns = std::array::from_fn(|i| 1.0 + 0.1 * (i % 5) as f32);
    let mut most = 0.0;
    for _ in 0..12 {
        let next = product(m, &v);
        most = next.iter().map(|x| x * x).sum::<f32>().sqrt();
        if most <= 0.0 {
            return 1.0;
        }
        v = next.map(|x| x / most);
    }
    most * 1.05
}

/// The plan one frame on: what is left of it, for the next frame to start from.
pub(crate) fn shifted(turns: &Turns) -> Turns {
    let mut next = [0.0; VARS];
    for bone in 0..2 {
        let at = bone * FRAMES * 3;
        next[at..at + (FRAMES - 1) * 3].copy_from_slice(&turns[at + 3..at + FRAMES * 3]);
    }
    next
}

/// Bone `bone`'s change of turn in this frame.
pub(crate) fn first(turns: &Turns, bone: usize) -> [f64; 3] {
    std::array::from_fn(|c| turns[bone * FRAMES * 3 + c] as f64)
}

impl Plan {
    /// The changes of turn, from `warm` on (what the last frame's plan left).
    pub fn solve(&self, warm: &Turns) -> Turns {
        // Each frame's turn left to do if both bones went on as they are, and what that is at the ankle.
        let mut left = [[[0.0; 3]; FRAMES]; 2];
        for (bone, left) in left.iter_mut().enumerate() {
            let on = turned_by(self.turning[bone]);
            let mut q = self.drawn[bone];
            for (left, aim) in left.iter_mut().zip(&self.aims) {
                q = quat_normalized(quat_mul(on, q));
                *left = turn_of(quat_mul(aim.turns[bone], conj(q)));
            }
        }
        let mut short = [[0.0; 3]; FRAMES];
        let mut reach = [[[0.0; VARS]; 3]; FRAMES];
        for j in 0..FRAMES {
            short[j] = add(
                mix(&self.moves[0], left[0][j]),
                mix(&self.moves[1], left[1][j]),
            );
            for (axis, row) in reach[j].iter_mut().enumerate() {
                for (i, into) in row.iter_mut().enumerate() {
                    let (bone, m, c) = (i / (FRAMES * 3), i / 3 % FRAMES, i % 3);
                    *into = counts(j, m) * self.moves[bone][c][axis];
                }
            }
        }
        // The same along the world's axes, where feet stand.
        let ground = |j: usize, axis: usize| -> [f64; VARS] {
            std::array::from_fn(|i| (0..3).map(|a| self.world[a][axis] * reach[j][a][i]).sum())
        };
        let [posed, plants, still] =
            [POSED, PLANTED, STILL].map(|[stands, moves]| stands + (moves - stands) * self.goes);
        // A foot its pose has left behind steps after it instead of standing on.
        let strays = |j: usize| -> f64 {
            let Some(seen) = self.seen else {
                return 1.0;
            };
            let off = self.aims[j].ankle - seen;
            let off = (off.x as f64).hypot(off.z as f64);
            (1.0 - (off / STRAYS).powi(2)).max(0.0)
        };
        let mut rows = Rows {
            g: [[0.0; VARS]; VARS],
            rhs: [0.0; VARS],
        };
        for j in 0..FRAMES {
            for (bone, left) in left.iter().enumerate() {
                for (c, &rhs) in left[j].iter().enumerate() {
                    let mut row = [0.0; VARS];
                    for m in 0..FRAMES {
                        row[bone * FRAMES * 3 + m * 3 + c] = counts(j, m);
                    }
                    rows.add(&row, rhs, posed);
                }
            }
            let planted = self.aims[j].planted;
            for axis in 0..3 {
                let weight = if planted { plants } else { 1.0 };
                rows.add(&reach[j][axis], short[j][axis], weight);
            }
            if let Some(up) = self.up {
                let near = (1.0 - self.aims[j].over / LANDS).clamp(0.0, 1.0);
                let row = std::array::from_fn(|i| (0..3).map(|a| up[a] * reach[j][a][i]).sum());
                let rise = (0..3).map(|a| up[a] * short[j][a]).sum();
                rows.add(&row, rise, HEIGHT * near);
            }
            if planted && j > 0 && self.aims[j - 1].planted {
                let still = still * strays(j);
                for axis in 0..3 {
                    let row = std::array::from_fn(|i| reach[j][axis][i] - reach[j - 1][axis][i]);
                    rows.add(&row, short[j][axis] - short[j - 1][axis], still);
                }
            }
        }
        // The ankle in the world with nothing changed.
        let bare: [[f64; 3]; FRAMES] = std::array::from_fn(|j| {
            let at = self.aims[j].ankle;
            let at = [at.x as f64, at.y as f64, at.z as f64];
            add(at, scale(mix(&self.world, short[j]), -1.0))
        });
        let seen = self.seen.map(|v| [v.x as f64, v.y as f64, v.z as f64]);
        if let Some(seen) = seen.filter(|_| self.aims[0].planted) {
            let still = still * strays(0);
            for axis in [0, 2] {
                rows.add(&ground(0, axis), seen[axis] - bare[0][axis], still);
            }
        }
        // The floor pushes only from below: it is kept apart from the rows.
        let mut floor = [[0.0f32; VARS]; FRAMES];
        let mut bare_over = [0.0; FRAMES];
        if let Some(up) = self.up {
            for j in 0..FRAMES {
                floor[j] = std::array::from_fn(|i| {
                    (FLOOR * (0..3).map(|a| up[a] * reach[j][a][i]).sum::<f64>()) as f32
                });
                let rise: f64 = (0..3).map(|a| up[a] * short[j][a]).sum();
                bare_over[j] = self.aims[j].over - rise;
            }
        }
        let g = rows.g.map(|row| row.map(|v| v as f32));
        let rhs = rows.rhs.map(|v| v as f32);
        let mut whole = g;
        for row in &floor {
            for i in 0..VARS {
                for c in 0..VARS {
                    whole[i][c] += row[i] * row[c];
                }
            }
        }
        let rate = 1.0 / stretch(&whole);
        let dot = |a: &Turns, b: &Turns| -> f32 { a.iter().zip(b).map(|(a, b)| a * b).sum() };
        let most = (self.most * 0.999) as f32;
        let need = bare_over.map(|over| (FLOOR * (-SINKS - over)) as f32);
        let solved = |from: &Turns, most: f32| -> Turns {
            let (mut x, mut z, mut t) = (*from, *from, 1.0f32);
            for _ in 0..STEPS {
                let mut slope = product(&g, &z);
                for (s, r) in slope.iter_mut().zip(&rhs) {
                    *s -= r;
                }
                if self.up.is_some() {
                    for (row, need) in floor.iter().zip(need) {
                        let under = (dot(row, &z) - need).min(0.0);
                        for (s, r) in slope.iter_mut().zip(row) {
                            *s += r * under;
                        }
                    }
                }
                let mut next: Turns = std::array::from_fn(|i| z[i] - slope[i] * rate);
                for v in next.as_chunks_mut::<3>().0 {
                    let long = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                    if long > most {
                        v.iter_mut().for_each(|c| *c *= most / long);
                    }
                }
                let t2 = (1.0 + (1.0 + 4.0 * t * t).sqrt()) * 0.5;
                let on = (t - 1.0) / t2;
                z = std::array::from_fn(|i| next[i] + on * (next[i] - x[i]));
                (x, t) = (next, t2);
            }
            x
        };
        let mut x = solved(warm, most);
        // A planted foot out of reach within the bound gets more of it.
        let missed = (0..FRAMES).filter(|&j| self.aims[j].planted).map(|j| {
            let off: [f64; 3] = std::array::from_fn(|a| {
                short[j][a] - (0..VARS).map(|i| reach[j][a][i] * x[i] as f64).sum::<f64>()
            });
            length(off)
        });
        let wider = (missed.fold(0.0, f64::max) / MISSES).min(1.0) * WIDER;
        if wider > 0.0 {
            x = solved(&x, most * (1.0 + wider) as f32);
        }
        // Numbers gone wrong (a pose with none) change nothing.
        if x.iter().all(|v| v.is_finite()) {
            x
        } else {
            [0.0; VARS]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];
    const AXES: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    /// A leg hanging straight down under a body that walks `step` metres a frame, its foot planted at the origin.
    fn walking(step: f64) -> Plan {
        Plan {
            aims: std::array::from_fn(|j| Aim {
                turns: [turned_by([step * (j + 1) as f64 / 0.9, 0.0, 0.0]), IDENTITY],
                ankle: Vec3::default(),
                over: 0.0,
                planted: true,
            }),
            drawn: [IDENTITY; 2],
            turning: [[0.0; 3]; 2],
            moves: [
                moved(AXES, [0.0, -0.9, 0.0]),
                moved(AXES, [0.0, -0.45, 0.0]),
            ],
            world: AXES,
            up: Some([0.0, 1.0, 0.0]),
            seen: Some(Vec3::default()),
            goes: 0.0,
            most: 0.1,
        }
    }

    #[test]
    fn a_plan_keeps_every_turn_within_the_bound() {
        let longest = |planted: bool| {
            let mut plan = walking(0.08);
            plan.most = 0.004;
            plan.aims.iter_mut().for_each(|aim| aim.planted = planted);
            let turns = plan.solve(&[0.0; VARS]);
            let long = |v: &[f32]| length([v[0] as f64, v[1] as f64, v[2] as f64]);
            turns.chunks_exact(3).map(long).fold(0.0, f64::max)
        };
        let (swings, stands) = (longest(false), longest(true));
        assert!(swings <= 0.004 && swings > 0.0039, "{swings}");
        // A planted foot this far behind gets the wider bound.
        assert!(stands <= 0.008 && stands > 0.0078, "{stands}");
    }

    #[test]
    fn a_foot_comes_down_with_its_pose() {
        // The next poses bring the ankle down 3 cm a frame, more than the bound lets it follow at once.
        let mut plan = walking(0.0);
        let down = |j: usize| -0.03 * (j + 1) as f64;
        for (j, aim) in plan.aims.iter_mut().enumerate() {
            // A leg bent sideways: a turn about Z lowers the ankle.
            aim.turns = [turned_by([0.0, 0.0, down(j) / 0.9]), IDENTITY];
            aim.ankle = Vec3::new(0.0, (0.06 + down(j)) as f32, 0.0);
            aim.over = 0.06 + down(j);
            aim.planted = false;
        }
        plan.moves = [moved(AXES, [0.9, 0.0, 0.0]), moved(AXES, [0.45, 0.0, 0.0])];
        plan.seen = None;
        plan.most = 0.03;
        let turns = plan.solve(&[0.0; VARS]);
        // The ankle's height in the second frame, on the floor in its pose.
        let of = |bone: usize, m: usize| turns[bone * FRAMES * 3 + m * 3 + 2] as f64;
        let turned = |bone: usize| 2.0 * of(bone, 0) + of(bone, 1);
        let over = 0.06 + 0.9 * turned(0) + 0.45 * turned(1);
        assert!(over.abs() < 0.004, "{over}");
    }

    #[test]
    fn a_foot_left_behind_is_not_held() {
        let slid = |ahead: f32| {
            let mut plan = walking(0.02);
            plan.goes = 1.0;
            plan.aims.iter_mut().for_each(|aim| aim.ankle.z = ahead);
            let turns = plan.solve(&[0.0; VARS]);
            length(add(
                mix(&plan.moves[0], first(&turns, 0)),
                mix(&plan.moves[1], first(&turns, 1)),
            ))
        };
        // 2 cm of the pose's own step, and what the hold takes back of the way to the pose.
        assert!((slid(0.12) - 0.02).abs() < 0.003, "{}", slid(0.12));
        assert!((slid(0.03) - 0.02).abs() > 0.01, "{}", slid(0.03));
    }

    #[test]
    fn a_plan_with_room_lands_on_its_poses() {
        let plan = walking(0.02);
        let turns = plan.solve(&[0.0; VARS]);
        let at = first(&turns, 0);
        assert!((at[0] - 0.02 / 0.9).abs() < 2e-3, "{at:?}");
        assert!(length(first(&turns, 1)) < 4e-3, "{turns:?}");
    }

    #[test]
    fn a_moving_body_holds_its_planted_foot_stiller() {
        // Where the ankle goes in this frame, the legs' poses 3 cm ahead of the foot.
        let slid = |goes: f64| {
            let mut plan = walking(0.02);
            for aim in &mut plan.aims {
                aim.ankle.z = 0.03;
            }
            plan.goes = goes;
            let turns = plan.solve(&[0.0; VARS]);
            let of = |bone: usize| mix(&plan.moves[bone], first(&turns, bone));
            let bare = 0.03 + 0.02;
            (add(of(0), of(1))[2] + bare).abs()
        };
        let (stands, moves) = (slid(0.0), slid(1.0));
        assert!(moves < stands * 0.5, "{moves} against {stands}");
    }

    #[test]
    fn a_plan_that_is_not_a_number_changes_nothing() {
        let mut plan = walking(0.02);
        plan.aims[1].turns[0] = [f32::NAN; 4];
        assert_eq!(plan.solve(&[0.0; VARS]), [0.0; VARS]);
    }

    /// `cargo test --release -- --ignored --nocapture a_plan_costs`
    #[test]
    #[ignore = "a timing, not a check"]
    fn a_plan_costs() {
        let plan = walking(0.08);
        let mut warm = [0.0; VARS];
        let from = std::time::Instant::now();
        for _ in 0..10_000 {
            warm = shifted(&std::hint::black_box(&plan).solve(&warm));
        }
        println!("{:?} a leg", from.elapsed() / 10_000);
    }
}
