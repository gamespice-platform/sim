//! Where a segment enters a lying weapon's box, in the box's own frame (gs-weapon's `GSWeaponDrops.raycast`).
//! `f32` places as the engine's `Vector3`s, `f64` slabs as the script's floats.

/// The distance at which the segment from `o` along unit `d` (both in the body's frame), `length` long, enters
/// the box at `centre` with half sizes `half`; `None` when it misses.
pub fn entry(
    o: [f32; 3],
    d: [f32; 3],
    centre: [f32; 3],
    half: [f32; 3],
    length: f64,
) -> Option<f64> {
    let (mut tmin, mut tmax) = (0.0f64, length);
    for axis in 0..3 {
        let (o, d) = (f64::from(o[axis]), f64::from(d[axis]));
        let lo = f64::from(centre[axis]) - f64::from(half[axis]);
        let hi = f64::from(centre[axis]) + f64::from(half[axis]);
        if d.abs() < 0.00001 {
            if o < lo || o > hi {
                return None;
            }
        } else {
            let (t1, t2) = ((lo - o) / d, (hi - o) / d);
            tmin = tmin.max(t1.min(t2));
            tmax = tmax.min(t1.max(t2));
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enters_the_near_face_and_misses_beside_it() {
        let (d, half) = ([1.0, 0.0, 0.0], [0.5; 3]);
        assert_eq!(entry([-2.0, 0.0, 0.0], d, [0.0; 3], half, 10.0), Some(1.5));
        assert_eq!(entry([-2.0, 1.0, 0.0], d, [0.0; 3], half, 10.0), None);
        assert_eq!(entry([-2.0, 0.0, 0.0], d, [0.0; 3], half, 1.0), None);
        assert_eq!(entry([0.0; 3], d, [0.0; 3], half, 10.0), Some(0.0));
    }
}
