//! A rider's tick and a shot's broadphase. The scripts are the spec.

use gs_sim_math::Vec3;

/// Battlefield 3 jet mouse: the held roll and pitch stick decayed by `hold` and moved by the look change in degrees.
/// A change past `jump` degrees on either axis is a teleport of the view and moves nothing.
pub fn jet_stick(
    held: (f64, f64),
    mut yawed: f64,
    mut pitched: f64,
    gain: f64,
    hold: f64,
    jump: f64,
) -> (f64, f64) {
    if yawed.abs() > jump || pitched.abs() > jump {
        yawed = 0.0;
        pitched = 0.0;
    }
    (
        (held.0 * hold - yawed * gain).clamp(-1.0, 1.0),
        (held.1 * hold + pitched * gain).clamp(-1.0, 1.0),
    )
}

/// Whether the segment from `from` along the unit `direction` for `length` passes within `reach` of `centre`.
pub fn segment_near(from: Vec3, direction: Vec3, length: f64, centre: Vec3, reach: f64) -> bool {
    let to = [
        f64::from(centre.x - from.x),
        f64::from(centre.y - from.y),
        f64::from(centre.z - from.z),
    ];
    let d = [
        f64::from(direction.x),
        f64::from(direction.y),
        f64::from(direction.z),
    ];
    let along = (to[0] * d[0] + to[1] * d[1] + to[2] * d[2]).clamp(0.0, length);
    let off = (0..3).map(|i| (to[i] - d[i] * along).powi(2)).sum::<f64>();
    off <= reach * reach
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jet_stick_holds_and_ignores_jumps() {
        assert_eq!(
            jet_stick((0.0, 0.0), 2.0, 2.0, 0.25, 0.97, 30.0),
            (-0.5, 0.5)
        );
        assert_eq!(
            jet_stick((1.0, -1.0), 40.0, 1.0, 0.25, 0.5, 30.0),
            (0.5, -0.5)
        );
    }

    #[test]
    fn segment_near_is_clamped_to_the_segment() {
        let (from, along) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        assert!(segment_near(
            from,
            along,
            10.0,
            Vec3::new(5.0, 2.0, 0.0),
            2.5
        ));
        assert!(!segment_near(
            from,
            along,
            10.0,
            Vec3::new(5.0, 3.0, 0.0),
            2.5
        ));
        assert!(!segment_near(
            from,
            along,
            10.0,
            Vec3::new(20.0, 0.0, 0.0),
            2.5
        ));
        assert!(!segment_near(
            from,
            along,
            10.0,
            Vec3::new(-5.0, 0.0, 0.0),
            2.5
        ));
    }
}
