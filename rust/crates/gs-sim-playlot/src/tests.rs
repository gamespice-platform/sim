use super::*;

#[test]
fn fast_is_strictly_over_the_limit() {
    assert!(!is_fast([3.0, 0.0, 4.0], 25.0));
    assert!(is_fast([3.0, 0.1, 4.0], 25.0));
    assert!(!is_fast([f32::NAN, 0.0, 0.0], 25.0));
}

#[test]
fn fast_sums_in_single_precision() {
    // 4096^2 + 1 needs 25 bits: a double keeps the 1, the engine's Vector3 does not.
    assert!(!is_fast([4096.0, 1.0, 0.0], 16_777_216.0));
}

#[test]
fn approx_scales_with_the_first_argument() {
    assert!(is_equal_approx(f64::INFINITY, f64::INFINITY));
    assert!(is_equal_approx(0.0, 0.000_009));
    assert!(!is_equal_approx(0.0, 0.000_011));
    assert!(is_equal_approx(1000.0, 1000.009));
    assert!(!is_equal_approx(1.0, 1.009));
}

#[test]
fn doors_swing_until_they_arrive() {
    assert!(is_swinging(true, 0.0));
    assert!(is_swinging(false, 0.5));
    assert!(!is_swinging(true, 1.0));
    assert!(!is_swinging(false, 0.000_001));
}

#[test]
fn due_at_the_very_moment() {
    assert!(is_due(2.0, 2.0));
    assert!(!is_due(2.1, 2.0));
    assert!(!is_due(f64::NAN, 2.0));
}

#[test]
fn drive_pulls_the_ground_axes_only() {
    let falling = Vec3::new(0.0, -3.0, 0.0);
    let north = Vec3::new(0.0, 5.0, -2.0);
    assert_eq!(
        drive(falling, north, 4.0, 1.0, 1.0),
        Some(Vec3::new(0.0, -3.0, -4.0))
    );
    assert_eq!(
        drive(falling, north, 4.0, 0.125, 4.0),
        Some(Vec3::new(0.0, -3.0, -2.0))
    );
    assert_eq!(
        drive(falling, Vec3::new(0.0, 9.0, 0.009), 4.0, 1.0, 1.0),
        None
    );
}

#[test]
fn facing_turns_forward_onto_the_direction() {
    for direction in [
        Vec3::new(3.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, -2.0),
        Vec3::new(0.0, 0.0, 2.0),
        Vec3::new(-1.0, 0.0, 0.5),
    ] {
        let rows = facing(direction).expect("a direction");
        let ahead = Vec3::new(-rows[0].z, -rows[1].z, -rows[2].z);
        let want = Vec3::new(direction.x, 0.0, direction.z).normalized();
        assert!(ahead.distance_to(want) < 1.0e-5, "{ahead:?} for {want:?}");
    }
    assert!(facing(Vec3::new(0.0, 1.0, 0.0)).is_none());
}

#[test]
fn reach_is_flat_and_nearness_is_not() {
    let centre = Vec3::new(1.0, 0.0, 1.0);
    let above = Vec3::new(3.0, 50.0, 1.0);
    assert!(in_reach(above, centre, 2.0));
    assert!(!in_reach(above, centre, 1.9));
    assert!(!in_reach(Vec3::new(1.0, 5.0, 1.0), centre, 2.0));
    assert!(!is_near(above, centre, 2.0));
    assert!(is_near(Vec3::new(3.0, 0.0, 1.0), centre, 2.0));
}

#[test]
fn rope_pulls_only_when_stretched() {
    let end = |x: f32, vx: f32, inv_mass: f64| RopeEnd {
        at: Vec3::new(x, 0.0, 0.0),
        centre: Vec3::new(x, 0.0, 0.0),
        linear: Vec3::new(vx, 0.0, 0.0),
        angular: Vec3::new(0.0, 0.0, 0.0),
        inv_mass,
    };
    let world = end(0.0, 0.0, 0.0);
    assert!(rope_pull(&end(2.0, 1.0, 1.0), &world, 2.0, 0.25, 0.5).is_none());
    assert!(rope_pull(&end(3.0, 1.0, 0.0), &world, 2.0, 0.25, 0.5).is_none());
    // 1 m/s apart, plus a quarter of 1 m over half a second, on a body of 2 kg.
    let (along, size) = rope_pull(&end(3.0, 1.0, 0.5), &world, 2.0, 0.25, 0.5).expect("a pull");
    assert_eq!(along, Vec3::new(1.0, 0.0, 0.0));
    assert!((size - 3.0).abs() < 1.0e-12);
    // Already coming together: only the stretch.
    let (_, size) = rope_pull(&end(3.0, -4.0, 0.5), &world, 2.0, 0.25, 0.5).expect("a pull");
    assert!((size - 1.0).abs() < 1.0e-12);
}
