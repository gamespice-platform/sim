//! The world box round a skinned mesh's posed bones (fc-weapons' `AwViewModel.posed_bounds`), which the
//! view model's wall probe takes per drawn mesh per frame. `AABB.expand` and `AABB.grow` as the engine
//! spells them, so the box agrees with the script to the bit.

use crate::{Aabb, Vec3};
use gs_sim_math::Xform;

/// The box holding every point of `bones` (skeleton space) through `world`, grown by `pad`. An empty box for no bones.
pub fn posed_box(world: &Xform, bones: impl IntoIterator<Item = Vec3>, pad: f32) -> Aabb {
    let mut points = bones.into_iter().map(|b| world.xform(b));
    let Some(first) = points.next() else {
        return Aabb::default();
    };
    let start = Aabb {
        position: first,
        size: Vec3::default(),
    };
    grow(points.fold(start, expand), pad)
}

/// `Transform3D * AABB` as the engine spells it: each axis summed from the smaller and larger product.
pub fn xform_box(t: &Xform, b: &Aabb) -> Aabb {
    let (lo, hi) = (b.position, b.end());
    let axis = |row: Vec3, origin: f32| {
        let (mut from, mut to) = (origin, origin);
        for (m, l, h) in [
            (row.x, lo.x, hi.x),
            (row.y, lo.y, hi.y),
            (row.z, lo.z, hi.z),
        ] {
            let (e, f) = (m * l, m * h);
            if e < f {
                from += e;
                to += f;
            } else {
                from += f;
                to += e;
            }
        }
        (from, to)
    };
    let x = axis(t.rows[0], t.origin.x);
    let y = axis(t.rows[1], t.origin.y);
    let z = axis(t.rows[2], t.origin.z);
    Aabb {
        position: Vec3::new(x.0, y.0, z.0),
        size: Vec3::new(x.1 - x.0, y.1 - y.0, z.1 - z.0),
    }
}

/// `AABB.merge`.
pub fn merge(a: &Aabb, b: &Aabb) -> Aabb {
    let (a_end, b_end) = (a.end(), b.end());
    let least = |p: f32, q: f32| if p < q { p } else { q };
    let most = |p: f32, q: f32| if p > q { p } else { q };
    let lo = Vec3::new(
        least(a.position.x, b.position.x),
        least(a.position.y, b.position.y),
        least(a.position.z, b.position.z),
    );
    let hi = Vec3::new(
        most(a_end.x, b_end.x),
        most(a_end.y, b_end.y),
        most(a_end.z, b_end.z),
    );
    Aabb {
        position: lo,
        size: Vec3::new(hi.x - lo.x, hi.y - lo.y, hi.z - lo.z),
    }
}

/// `AABB.expand`: the far corner is worked out again from the size each time, as the engine does.
fn expand(b: Aabb, p: Vec3) -> Aabb {
    let (mut lo, mut hi) = (b.position, b.end());
    for (lo, hi, p) in [
        (&mut lo.x, &mut hi.x, p.x),
        (&mut lo.y, &mut hi.y, p.y),
        (&mut lo.z, &mut hi.z, p.z),
    ] {
        if p < *lo {
            *lo = p;
        }
        if p > *hi {
            *hi = p;
        }
    }
    Aabb {
        position: lo,
        size: hi - lo,
    }
}

/// `AABB.grow`.
fn grow(b: Aabb, by: f32) -> Aabb {
    Aabb {
        position: b.position - Vec3::new(by, by, by),
        size: b.size + Vec3::new(2.0 * by, 2.0 * by, 2.0 * by),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(x: f32, y: f32, z: f32) -> Xform {
        Xform {
            rows: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
            origin: Vec3::new(x, y, z),
        }
    }

    #[test]
    fn holds_every_bone_and_the_pad() {
        let bones = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, -2.0, 0.5),
            Vec3::new(-0.5, 1.0, 0.25),
        ];
        let b = posed_box(&moved(1.0, 2.0, 3.0), bones, 0.25);
        assert_eq!(b.position, Vec3::new(0.25, -0.25, 2.75));
        assert_eq!(b.size, Vec3::new(2.0, 3.5, 1.0));
    }

    #[test]
    fn one_bone_is_its_pad_and_none_is_empty() {
        let b = posed_box(&moved(0.0, 0.0, 0.0), [Vec3::new(1.0, 1.0, 1.0)], 0.5);
        assert_eq!(b.position, Vec3::new(0.5, 0.5, 0.5));
        assert_eq!(b.size, Vec3::new(1.0, 1.0, 1.0));
        assert_eq!(posed_box(&moved(1.0, 1.0, 1.0), [], 0.5), Aabb::default());
    }

    #[test]
    fn a_box_turned_and_moved_keeps_its_far_corner() {
        let mut turned = moved(1.0, 2.0, 3.0);
        // A quarter turn about up: x goes to -z, z to x.
        turned.rows = [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
        ];
        let b = Aabb {
            position: Vec3::new(0.0, 0.0, 0.0),
            size: Vec3::new(2.0, 1.0, 4.0),
        };
        let out = xform_box(&turned, &b);
        assert_eq!(out.position, Vec3::new(1.0, 2.0, 1.0));
        assert_eq!(out.size, Vec3::new(4.0, 1.0, 2.0));
    }

    #[test]
    fn merging_holds_both() {
        let a = Aabb {
            position: Vec3::new(0.0, 0.0, 0.0),
            size: Vec3::new(1.0, 1.0, 1.0),
        };
        let b = Aabb {
            position: Vec3::new(-1.0, 0.5, 2.0),
            size: Vec3::new(1.0, 1.0, 1.0),
        };
        let out = merge(&a, &b);
        assert_eq!(out.position, Vec3::new(-1.0, 0.0, 0.0));
        assert_eq!(out.size, Vec3::new(2.0, 1.5, 3.0));
    }
}
