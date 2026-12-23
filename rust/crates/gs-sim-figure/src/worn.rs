//! An uploaded model worn over a figure, as gs-player-char's `GSHumanoidWorn.follow` (with `_ground`
//! and `_under_hips`) poses it: the kit bones read parents first, each driven bone turned as its kit
//! bone, the hips moved so the lower sole stands where the kit's does. In the script's order, vectors
//! in `f32`, script floats in `f64`.

use gs_sim_math::{Vec3, Xform, minf, orthonormalized};

/// A bone of the figure scaled under this is shot off or shrunk away (`GSHumanoidWorn.GONE`).
const GONE: f64 = 0.01;

/// The figure's side of the fit.
#[derive(Clone, Debug, Default)]
pub struct Kit {
    /// The skeleton's bones read, parents first, and where each one's parent is in this list (-1 none).
    pub read: Vec<i32>,
    pub parent: Vec<i32>,
    /// Places in `read`.
    pub thighs: [i32; 2],
    pub feet: Vec<i32>,
    pub centre: Vec3,
    pub ankle: f64,
}

/// One entry of the worn model, parents first.
#[derive(Clone, Copy, Debug, Default)]
pub struct Entry {
    pub rest: Xform,
    pub parent: i32,
    /// The place in [`Kit::read`] of the bone that turns it, -1 for none.
    pub kit: i32,
    /// Its turn undone at rest (a basis).
    pub undo: Xform,
}

/// The model's side of the fit.
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub entries: Vec<Entry>,
    /// Scene to kit frame (a basis), and the scale.
    pub facing: Xform,
    pub size: f64,
    /// The hips' entry (-1 none), their rest origin from the hip centre, and that centre.
    pub hips: i32,
    pub hips_off: Vec3,
    pub centre: Vec3,
    /// An entry and the point on it for each sole, and the lowest one's height at rest.
    pub soles: Vec<(i32, Vec3)>,
    pub sole_rest: f64,
}

/// One worn model's fit and its scratch.
#[derive(Default)]
pub struct WornPose {
    kit: Kit,
    model: Model,
    back: Xform,
    /// The entries the hips carry, themselves included.
    carried: Vec<usize>,
    pose: Vec<Xform>,
    off: Vec<bool>,
    now: Vec<Xform>,
}

fn turn(a: &Xform, b: &Xform) -> Xform {
    Xform {
        rows: a.mul(b).rows,
        origin: Vec3::default(),
    }
}

fn transposed(b: &Xform) -> Xform {
    let [x, y, z] = b.rows;
    Xform {
        rows: [
            Vec3::new(x.x, y.x, z.x),
            Vec3::new(x.y, y.y, z.y),
            Vec3::new(x.z, y.z, z.z),
        ],
        origin: Vec3::default(),
    }
}

/// Every index is below `n`, or -1 where `none` allows it.
fn within(list: impl IntoIterator<Item = i32>, n: usize, none: bool) -> bool {
    list.into_iter()
        .all(|i| (none && i == -1) || usize::try_from(i).is_ok_and(|i| i < n))
}

/// Each parent stands before its child.
fn ordered(parents: impl IntoIterator<Item = i32>) -> bool {
    parents
        .into_iter()
        .enumerate()
        .all(|(i, p)| p >= -1 && p < i as i32)
}

impl WornPose {
    /// The fit, or None when an index in it points nowhere (the script then keeps the model).
    pub fn new(kit: Kit, model: Model) -> Option<Self> {
        let (bones, count) = (kit.read.len(), model.entries.len());
        let fits = kit.parent.len() == bones
            && ordered(kit.parent.iter().copied())
            && within(kit.thighs, bones, false)
            && within(kit.feet.iter().copied(), bones, false)
            && ordered(model.entries.iter().map(|e| e.parent))
            && within(model.entries.iter().map(|e| e.kit), bones, true)
            && within([model.hips], count, true)
            && within(model.soles.iter().map(|s| s.0), count, false);
        if !fits {
            return None;
        }
        let under = |mut i: i32| {
            while i > model.hips {
                i = model.entries[i as usize].parent;
            }
            i == model.hips
        };
        let carried = if model.hips < 0 {
            Vec::new()
        } else {
            (model.hips..count as i32)
                .filter(|&i| under(i))
                .map(|i| i as usize)
                .collect()
        };
        Some(Self {
            back: transposed(&model.facing),
            carried,
            pose: vec![Xform::default(); bones],
            off: vec![false; bones],
            now: vec![Xform::default(); count],
            kit,
            model,
        })
    }

    /// One step: `pose` and `rest` read a bone of the figure, `write` takes a driven entry's local transform.
    pub fn follow(
        &mut self,
        pose: impl Fn(i32) -> Xform,
        rest: impl Fn(i32) -> Xform,
        mut write: impl FnMut(usize, &Xform),
    ) {
        for (i, (&bone, &up)) in self.kit.read.iter().zip(&self.kit.parent).enumerate() {
            let mut local = pose(bone);
            let wide = |v: f32| f64::from(v).abs();
            let x = wide(local.rows[0].x) + wide(local.rows[1].x) + wide(local.rows[2].x);
            let gone = x < GONE;
            self.off[i] = gone || (up >= 0 && self.off[up as usize]);
            if gone {
                local.rows = rest(bone).rows;
            }
            self.pose[i] = if up < 0 {
                local
            } else {
                self.pose[up as usize].mul(&local)
            };
        }
        let m = &self.model;
        let [left, right] = self.kit.thighs.map(|t| self.pose[t as usize].origin);
        let centre = (left + right).scale(0.5);
        let shift = self
            .back
            .basis_xform(centre - self.kit.centre)
            .div_scalar(m.size);
        for (i, e) in m.entries.iter().enumerate() {
            let mut at = if e.parent < 0 {
                e.rest
            } else {
                self.now[e.parent as usize].mul(&e.rest)
            };
            if e.kit >= 0 {
                let kit = Xform {
                    rows: orthonormalized(&self.pose[e.kit as usize].rows),
                    origin: Vec3::default(),
                };
                at.rows = turn(&turn(&self.back, &kit), &e.undo).rows;
                if i as i32 == m.hips {
                    at.origin = m.centre + shift + at.basis_xform(m.hips_off);
                }
            }
            self.now[i] = at;
        }
        self.ground();
        for (i, e) in self.model.entries.iter().enumerate() {
            if e.kit < 0 {
                continue;
            }
            let mut local = if e.parent < 0 {
                self.now[i]
            } else {
                self.now[e.parent as usize]
                    .affine_inverse()
                    .mul(&self.now[i])
            };
            if self.off[e.kit as usize] {
                local.rows = local.rows.map(|r| r.scale(0.001));
            }
            write(i, &local);
        }
    }

    /// Legs of another length than the kit's stand on the same floor.
    fn ground(&mut self) {
        let m = &self.model;
        if m.hips < 0 || m.soles.is_empty() || self.kit.feet.is_empty() {
            return;
        }
        let kit = self.kit.feet.iter().fold(f64::INFINITY, |low, &f| {
            minf(low, f64::from(self.pose[f as usize].origin.y))
        });
        let own = m.soles.iter().fold(f64::INFINITY, |low, &(entry, at)| {
            let sole = self.now[entry as usize].xform(at);
            minf(low, f64::from(m.facing.basis_xform(sole).y))
        });
        let up = m.sole_rest + (kit - self.kit.ankle) / m.size - own;
        let by = self.back.basis_xform(Vec3::new(0.0, up as f32, 0.0));
        for &i in &self.carried {
            self.now[i].origin = self.now[i].origin + by;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(y: f32) -> Xform {
        Xform {
            origin: Vec3::new(0.0, y, 0.0),
            ..Xform::IDENTITY
        }
    }

    /// A kit of a body with two thighs and feet; a model half as tall: a root, hips, a leg and a hat not driven.
    fn fit() -> (Kit, Model, Vec<Xform>) {
        let kit = Kit {
            read: vec![4, 5, 6, 7, 8],
            parent: vec![-1, 0, 0, 1, 2],
            thighs: [1, 2],
            feet: vec![3, 4],
            centre: Vec3::new(0.0, 1.0, 0.0),
            ankle: 0.0,
        };
        let entry = |y, parent, kit| Entry {
            rest: up(y),
            parent,
            kit,
            undo: Xform::IDENTITY,
        };
        let model = Model {
            entries: vec![
                entry(0.0, -1, -1),
                entry(0.5, 0, 0),
                entry(0.0, 1, 1),
                entry(0.4, 1, -1),
            ],
            facing: Xform::IDENTITY,
            size: 2.0,
            hips: 1,
            hips_off: Vec3::default(),
            centre: Vec3::new(0.0, 0.5, 0.0),
            soles: vec![(2, Vec3::new(0.0, -0.5, 0.0))],
            sole_rest: 0.0,
        };
        (
            kit,
            model,
            vec![up(1.0), up(0.0), up(0.0), up(-1.0), up(-1.0)],
        )
    }

    fn run(kit: Kit, model: Model, bones: &[Xform]) -> Vec<(usize, Xform)> {
        let mut out = Vec::new();
        WornPose::new(kit, model).expect("fits").follow(
            |b| bones[b as usize - 4],
            |_| Xform::IDENTITY,
            |i, x| out.push((i, *x)),
        );
        out
    }

    #[test]
    fn at_rest_only_the_driven_entries_are_written_and_stay_at_rest() {
        let (kit, model, bones) = fit();
        assert_eq!(run(kit, model, &bones), vec![(1, up(0.5)), (2, up(0.0))]);
    }

    #[test]
    fn a_body_that_drops_takes_the_hips_down_by_its_size() {
        let (kit, model, mut bones) = fit();
        bones[0] = up(0.6);
        let hips = run(kit, model, &bones)[0].1.origin.y;
        assert!((hips - 0.3).abs() < 1e-6, "{hips}");
    }

    #[test]
    fn short_legs_still_reach_the_kits_floor() {
        let (kit, mut model, bones) = fit();
        model.soles[0].1.y = -0.3;
        let hips = run(kit, model, &bones)[0].1.origin.y;
        assert!((hips - 0.3).abs() < 1e-6, "{hips}");
    }

    #[test]
    fn a_leg_shot_off_shrinks_and_the_body_does_not() {
        let (kit, model, mut bones) = fit();
        bones[1].rows = [Vec3::default(); 3];
        let got = run(kit, model, &bones);
        assert_eq!(got[0].1.rows, Xform::IDENTITY.rows);
        assert!((got[1].1.rows[0].x - 0.001).abs() < 1e-9);
    }

    #[test]
    fn a_quarter_turn_turns_the_hips_and_not_the_leg_under_them() {
        let (kit, model, mut bones) = fit();
        let quarter = Xform::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), 1.0);
        bones[0].rows = quarter.rows;
        let got = run(kit, model, &bones);
        for (a, b) in got[0].1.rows.iter().zip(&quarter.rows) {
            assert!((*a - *b).length() < 1e-5);
        }
        for (a, b) in got[1].1.rows.iter().zip(&Xform::IDENTITY.rows) {
            assert!((*a - *b).length() < 1e-5);
        }
    }

    #[test]
    fn an_index_that_points_nowhere_is_refused() {
        let (kit, mut model, _) = fit();
        model.entries[2].kit = 5;
        assert!(WornPose::new(kit.clone(), model.clone()).is_none());
        model.entries[2] = Entry {
            parent: 2,
            ..Entry::default()
        };
        assert!(WornPose::new(kit, model).is_none());
    }
}
