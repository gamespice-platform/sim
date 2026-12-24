//! The engine's closest points, in its order of operations.

use gs_sim_math::Vec3;

/// `Vector3 * real_t`.
#[inline]
pub fn mul(v: Vec3, s: f32) -> Vec3 {
    Vec3::new(v.x * s, v.y * s, v.z * s)
}

/// `Vector3::distance_squared_to`.
#[inline]
pub fn distance_squared(a: Vec3, b: Vec3) -> f32 {
    (b - a).length_squared()
}

#[inline]
fn unit(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// `Face3::get_closest_point_to`.
pub fn face_closest(v0: Vec3, v1: Vec3, v2: Vec3, point: Vec3) -> Vec3 {
    let edge0 = v1 - v0;
    let edge1 = v2 - v0;
    let off = v0 - point;
    let a = edge0.dot(edge0);
    let b = edge0.dot(edge1);
    let c = edge1.dot(edge1);
    let d = edge0.dot(off);
    let e = edge1.dot(off);
    let det = a * c - b * b;
    let mut s = b * e - c * d;
    let mut t = b * d - a * e;
    let along0 = |d: f32| unit(-d / a);
    let along1 = |e: f32| unit(-e / c);
    if s + t < det {
        if s < 0.0 {
            if t < 0.0 && d < 0.0 {
                s = along0(d);
                t = 0.0;
            } else {
                s = 0.0;
                t = along1(e);
            }
        } else if t < 0.0 {
            s = along0(d);
            t = 0.0;
        } else {
            let inv = 1.0 / det;
            s *= inv;
            t *= inv;
        }
    } else {
        let denom = a - 2.0 * b + c;
        if s < 0.0 {
            let tmp0 = b + d;
            let tmp1 = c + e;
            if tmp1 > tmp0 {
                s = unit((tmp1 - tmp0) / denom);
                t = 1.0 - s;
            } else {
                t = along1(e);
                s = 0.0;
            }
        } else if t < 0.0 {
            if a + d > b + e {
                s = unit((c + e - b - d) / denom);
                t = 1.0 - s;
            } else {
                s = along0(d);
                t = 0.0;
            }
        } else {
            s = unit((c + e - b - d) / denom);
            t = 1.0 - s;
        }
    }
    v0 + mul(edge0, s) + mul(edge1, t)
}

/// `Geometry3D::get_closest_point_to_segment`.
pub fn segment_closest(point: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let p = point - a;
    let n = b - a;
    let l2 = n.length_squared();
    if l2 < 1e-20 {
        return a;
    }
    let d = n.dot(p) / l2;
    if d <= 0.0 {
        a
    } else if d >= 1.0 {
        b
    } else {
        a + mul(n, d)
    }
}

/// `Plane(normal, d)::intersects_segment`.
pub fn plane_segment(normal: Vec3, d: f32, begin: Vec3, end: Vec3) -> Option<Vec3> {
    const EPSILON: f32 = 0.00001;
    let segment = begin - end;
    let den = normal.dot(segment);
    if den.abs() < EPSILON {
        return None;
    }
    let dist = (normal.dot(begin) - d) / den;
    if !(-EPSILON..=1.0 + EPSILON).contains(&dist) {
        return None;
    }
    Some(begin + mul(segment, -dist))
}

/// The height part of the engine's `cross3(a, b, c)`: `(c - a) x (b - a)`.
#[inline]
pub fn turn(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    (c - a).cross(b - a).y
}
