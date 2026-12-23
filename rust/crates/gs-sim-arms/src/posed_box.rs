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
}
