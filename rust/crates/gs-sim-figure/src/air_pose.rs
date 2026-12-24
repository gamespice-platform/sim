//! The legs of a body off the floor, worked out for one pose of a clip as it is made.
//!
//! The twin of gs-player-char's `GSHumanoidPoseMath._air_pose` and what it calls (`_place_leg`,
//! `_turn_subtree`, `_move_subtree`, `_globals`, `_back_to_locals`), bit for bit: `f32` transforms in
//! the engine's order, angles and lengths in `f64` as the script's floats.

use gs_sim_math::{Vec3, Xform, basis_from_quat};

use crate::quat_arc;

/// One leg's bones, -1 for one the rig lacks.
#[derive(Clone, Copy, Debug)]
pub struct Leg {
    pub thigh: i32,
    pub knee: i32,
    pub foot: i32,
    pub pole: i32,
    /// The thigh's and shin's degrees from straight down, ahead positive.
    pub thigh_deg: f32,
    pub shin_deg: f32,
}

fn index(bone: i32) -> Option<usize> {
    usize::try_from(bone).ok()
}

/// `T(at) * basis * T(-at)`: a turn about a point.
fn about(at: Vec3, basis: Xform) -> Xform {
    let to = |origin: Vec3| Xform {
        origin,
        ..Xform::IDENTITY
    };
    to(at).mul(&basis).mul(&to(-at))
}

fn shift(by: Vec3) -> Xform {
    Xform {
        origin: by,
        ..Xform::IDENTITY
    }
}

/// Bone `bone` and everything under it, moved by `by` in skeleton space.
fn move_subtree(g: &mut [Xform], parents: &[i32], bone: usize, by: &Xform) {
    for (i, bone_at) in g.iter_mut().enumerate() {
        let mut j = Some(i);
        while let Some(at) = j.filter(|&at| at != bone) {
            j = index(parents[at]);
        }
        if j.is_some() {
            *bone_at = by.mul(bone_at);
        }
    }
}

/// Bone `bone` turned about its own origin from `from` to `to` by the shortest turn, which is returned.
fn turn_subtree(g: &mut [Xform], parents: &[i32], bone: usize, from: Vec3, to: Vec3) -> Xform {
    let (a, b) = (from.normalized(), to.normalized());
    let zero = |v: Vec3| v.is_equal_approx(Vec3::new(0.0, 0.0, 0.0));
    if zero(a) || zero(b) || a.is_equal_approx(b) {
        return Xform::IDENTITY;
    }
    let turn = Xform {
        rows: basis_from_quat(quat_arc(a, b)),
        origin: Vec3::new(0.0, 0.0, 0.0),
    };
    let by = about(g[bone].origin, turn);
    move_subtree(g, parents, bone, &by);
    turn
}

/// Lays one leg along `thigh_dir` from the hip and `shin_dir` from the knee, its foot at the shin's end.
fn place_leg(
    g: &mut [Xform],
    parents: &[i32],
    leg: &Leg,
    thigh_dir: Vec3,
    shin_dir: Vec3,
    shin: f64,
) {
    let (Some(thigh), Some(knee), Some(foot)) =
        (index(leg.thigh), index(leg.knee), index(leg.foot))
    else {
        return;
    };
    let shin_was = g[foot].origin - g[knee].origin;
    let shin = if shin <= 0.0 {
        f64::from(shin_was.length())
    } else {
        shin
    };
    let (knee_was, foot_was) = (g[knee].origin, g[foot].origin);
    let along = g[knee].origin - g[thigh].origin;
    let turned = turn_subtree(g, parents, thigh, along, thigh_dir);
    turn_subtree(g, parents, knee, turned.basis_xform(shin_was), shin_dir);
    let ankle = g[knee].origin + shin_dir.normalized().scale(shin);
    move_subtree(g, parents, foot, &shift(ankle - foot_was));
    if let Some(pole) = index(leg.pole) {
        let by = shift(g[knee].origin - knee_was);
        move_subtree(g, parents, pole, &by);
    }
}

fn global_of(i: usize, locals: &[Xform], parents: &[i32], out: &mut [Option<Xform>]) -> Xform {
    if let Some(done) = out[i] {
        return done;
    }
    let g = match index(parents[i]) {
        None => locals[i],
        Some(p) => global_of(p, locals, parents, out).mul(&locals[i]),
    };
    out[i] = Some(g);
    g
}

/// `locals` with both legs at their angles and the feet turned with `toes` of the shins' lean.
/// `rest` is the skeleton-space rest pose, which gives the shins' length. `parents` is as long as
/// `locals` and `rest`, and every bone it and `legs` name is one of theirs.
pub fn air_pose(
    locals: &[Xform],
    rest: &[Xform],
    parents: &[i32],
    legs: &[Leg; 2],
    toes: f64,
) -> Vec<Xform> {
    let mut done = vec![None; locals.len()];
    let mut g: Vec<Xform> = (0..locals.len())
        .map(|i| global_of(i, locals, parents, &mut done))
        .collect();
    for leg in legs {
        let (Some(knee), Some(foot)) = (index(leg.knee), index(leg.foot)) else {
            continue;
        };
        let thigh = f64::from(leg.thigh_deg) * (std::f64::consts::PI / 180.0);
        let shin = f64::from(leg.shin_deg) * (std::f64::consts::PI / 180.0);
        let lower = f64::from((rest[foot].origin - rest[knee].origin).length());
        let down = |a: f64| Vec3::new(0.0, -a.cos() as f32, a.sin() as f32);
        place_leg(&mut g, parents, leg, down(thigh), down(shin), lower);
        let lean = Xform::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), (-shin * toes) as f32);
        let by = about(g[foot].origin, lean);
        move_subtree(&mut g, parents, foot, &by);
    }
    (0..g.len())
        .map(|i| match index(parents[i]) {
            None => g[i],
            Some(p) => g[p].affine_inverse().mul(&g[i]),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, z: f32) -> Xform {
        shift(Vec3::new(x, y, z))
    }

    /// Root, hips, then a left leg whose foot and pole hang off the root.
    const PARENTS: [i32; 6] = [-1, 0, 1, 2, 0, 0];

    fn rest() -> Vec<Xform> {
        vec![
            at(0.0, 0.0, 0.0),
            at(0.0, 1.0, 0.0),
            at(0.1, 0.0, 0.0),
            at(0.0, -0.5, 0.0),
            at(0.1, 0.1, 0.0),
            at(0.1, 0.5, 1.0),
        ]
    }

    fn legs(thigh: i32) -> [Leg; 2] {
        let leg = Leg {
            thigh,
            knee: 3,
            foot: 4,
            pole: 5,
            thigh_deg: 90.0,
            shin_deg: 0.0,
        };
        [
            leg,
            Leg {
                knee: -1,
                foot: -1,
                ..leg
            },
        ]
    }

    fn globals(locals: &[Xform]) -> Vec<Xform> {
        let mut done = vec![None; locals.len()];
        (0..locals.len())
            .map(|i| global_of(i, locals, &PARENTS, &mut done))
            .collect()
    }

    fn near(a: Vec3, b: Vec3) -> bool {
        a.distance_to(b) < 1e-5
    }

    #[test]
    fn a_leg_lies_along_its_angles_and_the_foot_ends_the_shin() {
        let rest_g = globals(&rest());
        let g = globals(&air_pose(&rest(), &rest_g, &PARENTS, &legs(2), 0.6));
        assert!(near(g[2].origin, Vec3::new(0.1, 1.0, 0.0)), "the hip stays");
        assert!(near(g[3].origin, Vec3::new(0.1, 1.0, 0.5)), "{:?}", g[3]);
        assert!(near(g[4].origin, Vec3::new(0.1, 0.6, 0.5)), "{:?}", g[4]);
        assert!(
            near(g[5].origin, Vec3::new(0.1, 1.0, 1.5)),
            "the pole goes with the knee"
        );
    }

    #[test]
    fn a_missing_bone_leaves_the_leg() {
        let rest_g = globals(&rest());
        let g = globals(&air_pose(&rest(), &rest_g, &PARENTS, &legs(-1), 0.6));
        for (a, b) in g.iter().zip(&rest_g) {
            assert!(near(a.origin, b.origin));
        }
    }
}
