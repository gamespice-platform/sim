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
