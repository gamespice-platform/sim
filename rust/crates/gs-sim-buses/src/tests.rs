use super::*;

const FLAT: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const HALF: [f64; 3] = [1.5, 2.5, 3.2];

#[test]
fn a_prop_under_the_bus_is_covered_and_one_beside_it_is_not() {
    let bus = Frame::new(FLAT, [10.0, 0.0, -4.0]).unwrap();
    assert!(bus.may_cover([11.4, 1.0, -7.0], HALF));
    assert!(!bus.may_cover([11.6, 1.0, -4.0], HALF));
    assert!(!bus.may_cover([10.0, 2.6, -4.0], HALF));
    assert!(!bus.may_cover([10.0, 0.0, -7.3], HALF));
}

#[test]
fn a_turned_bus_covers_along_its_own_length() {
    // A quarter turn about Y: the bus's length runs along the world's X.
    let turned = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
    let bus = Frame::new(turned, [0.0; 3]).unwrap();
    assert!(bus.may_cover([3.0, 0.0, 0.0], HALF));
    assert!(!bus.may_cover([0.0, 0.0, 3.0], HALF));
}

#[test]
fn a_scaled_frame_is_turned_round_too() {
    let bus = Frame::new(
        [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]],
        [1.0; 3],
    )
    .unwrap();
    assert_eq!(bus.to_local([3.0, 5.0, 1.0]), [1.0, 2.0, 0.0]);
}

#[test]
fn reach_is_a_sphere_with_the_slack_on_it() {
    let bus = Frame::new(FLAT, [0.0; 3]).unwrap();
    assert!(bus.may_reach([4.2, 0.0, 0.0], 4.2));
    assert!(bus.may_reach([4.205, 0.0, 0.0], 4.2));
    assert!(!bus.may_reach([4.22, 0.0, 0.0], 4.2));
    assert!(!bus.may_reach([3.0, 3.0, 0.5], 4.2));
}

#[test]
fn a_flat_basis_is_refused_and_a_broken_position_is_handed_back() {
    assert!(Frame::new([[0.0; 3]; 3], [0.0; 3]).is_none());
    let bus = Frame::new(FLAT, [0.0; 3]).unwrap();
    assert!(bus.may_cover([f32::NAN, 0.0, 0.0], HALF));
    assert!(bus.may_reach([f32::NAN, 0.0, 0.0], 4.2));
}
