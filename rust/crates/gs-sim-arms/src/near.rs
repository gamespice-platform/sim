//! How near the drawn first-person gun's boxes come to the eye (fc-weapons' `AwViewModelWall`): the slide that keeps a
//! part off the eye, and the near plane's cut. One box at a time, in the script's order: vectors in `f32`, its floats in `f64`.

use crate::{Aabb, Vec3, lerp};
use gs_sim_math::{Xform, maxf, minf};

/// `_body_slide` for one box: how far away from the eye the part must go to be `keep` from it, or `None` when it already is.
pub fn slide_off_eye(
    eye: &Xform,
    inverse: &Xform,
    to_mesh: &Xform,
    b: &Aabb,
    keep: f64,
) -> Option<f64> {
    let to_box = to_mesh.affine_inverse();
    let inside = to_box.xform(eye.origin);
    let end = b.end();
    let near = to_mesh.xform(Vec3::new(
        held(inside.x, b.position.x, end.x),
        held(inside.y, b.position.y, end.y),
        held(inside.z, b.position.z, end.z),
    ));
    if (eye.origin - near).length_squared() as f64 >= keep * keep {
        return None;
    }
    if b.has_point(inside) {
        let back = Vec3::new(eye.rows[0].z, eye.rows[1].z, eye.rows[2].z);
        return Some(way_out(b, inside, to_box.basis_xform(back)) + keep);
    }
    let at = inverse.xform(near);
    let off_axis = (at.x * at.x + at.y * at.y) as f64;
    Some(maxf(keep * keep - off_axis, 0.0).sqrt() + at.z as f64)
}

/// `CLAMP`, as `Vector3.clamp` spells it per axis.
fn held(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// `_way_out`: how far from `at`, inside `b`, the box ends along `along`, in lengths of that vector.
fn way_out(b: &Aabb, at: Vec3, along: Vec3) -> f64 {
    let end = b.end();
    let mut out = f64::INFINITY;
    for (along, lo, hi, at) in [
        (along.x, b.position.x, end.x, at.x),
        (along.y, b.position.y, end.y, at.y),
        (along.z, b.position.z, end.z, at.z),
    ] {
        let along = along as f64;
        if along.abs() > 0.000001 {
            let face = if along > 0.0 { hi } else { lo };
            out = minf(out, (face as f64 - at as f64) / along);
        }
    }
    if out < f64::INFINITY { out } else { 0.0 }
}

/// The eight corners of `b` through `to_eye`, in `AABB.get_endpoint` order (bit 0 z, bit 1 y, bit 2 x).
pub fn corners(to_eye: &Xform, b: &Aabb) -> [Vec3; 8] {
    let (p, s) = (b.position, b.size);
    std::array::from_fn(|i| {
        to_eye.xform(Vec3::new(
            if i & 4 != 0 { p.x + s.x } else { p.x },
            if i & 2 != 0 { p.y + s.y } else { p.y },
            if i & 1 != 0 { p.z + s.z } else { p.z },
        ))
    })
}

/// How far in front of the eye the nearest of `corners` is.
pub fn nearest(corners: &[Vec3; 8]) -> f64 {
    corners
        .iter()
        .fold(f64::INFINITY, |n, c| minf(n, -(c.z as f64)))
}

/// What the pull itself brought a box at `nearest` through the plane `clear` ahead: it sat at `nearest / pull` before.
pub fn pulled_share(nearest: f64, clear: f64, pull: f64) -> f64 {
    maxf(clear - nearest, 0.0) - maxf(clear - nearest / pull, 0.0)
}

/// Where the box's edges cross the plane `depth` in front of the eye (x, y on it), as `_section_meets` collects them.
pub fn section(corners: &[Vec3; 8], depth: f64) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(12);
    for i in 0..8usize {
        for bit in [1, 2, 4] {
            let j = i | bit;
            if j == i {
                continue;
            }
            let da = -(corners[i].z as f64) - depth;
            let db = -(corners[j].z as f64) - depth;
            if (da < 0.0) != (db < 0.0) {
                let p = lerp(corners[i], corners[j], da / (da - db));
                out.push((p.x, p.y));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, z: f32) -> Xform {
        Xform {
            origin: Vec3::new(x, y, z),
            ..Xform::IDENTITY
        }
    }

    fn cube(half: f32) -> Aabb {
        Aabb {
            position: Vec3::new(-half, -half, -half),
            size: Vec3::new(2.0 * half, 2.0 * half, 2.0 * half),
        }
    }

    fn slide(mesh: &Xform, half: f32, keep: f64) -> Option<f64> {
        let eye = Xform::IDENTITY;
        slide_off_eye(&eye, &eye.affine_inverse(), mesh, &cube(half), keep)
    }

    #[test]
    fn a_far_part_stays_and_a_near_one_ends_at_the_distance() {
        assert_eq!(slide(&at(0.0, 0.0, -4.0), 0.5, 1.0), None);
        // Its face is 0.5 ahead, so it goes 0.5 further.
        assert_eq!(slide(&at(0.0, 0.0, -1.0), 0.5, 1.0), Some(0.5));
    }

    #[test]
    fn a_part_round_the_eye_puts_its_back_end_in_front() {
        // The back end is 0.25 behind the eye.
        assert_eq!(slide(&at(0.0, 0.0, -0.25), 0.5, 1.0), Some(1.25));
    }

    #[test]
    fn the_plane_cuts_a_box_in_a_square() {
        let c = corners(&at(0.0, 0.0, -1.0), &cube(0.5));
        assert_eq!(nearest(&c), 0.5);
        assert_eq!(c[1], Vec3::new(-0.5, -0.5, -0.5));
        let mut cut = section(&c, 1.0);
        cut.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(
            cut,
            vec![(-0.5, -0.5), (-0.5, 0.5), (0.5, -0.5), (0.5, 0.5)]
        );
        assert!(section(&c, 2.0).is_empty());
    }

    #[test]
    fn only_the_pulls_own_cut_is_its_share() {
        // Pulled from 1.0 to 0.5 ahead: a plane at 0.75 cuts 0.25, all of it the pull's.
        assert_eq!(pulled_share(0.5, 0.75, 0.5), 0.25);
        // Cut by 0.5 already before the pull.
        assert_eq!(pulled_share(0.5, 1.5, 0.5), 0.5);
        assert_eq!(pulled_share(2.0, 0.75, 0.5), 0.0);
    }
}
