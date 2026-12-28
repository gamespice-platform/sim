use super::*;

// Grown 1 under the low corner on every axis, 1/2/1 over the high one.
const BELOW: [f32; 3] = [1.0, 1.0, 1.0];
const ABOVE: [f32; 3] = [1.0, 2.0, 1.0];

fn set() -> VolumeSet {
    let mut s = VolumeSet::default();
    s.add(Bounds::from_position_size(
        [10.0, 0.0, 10.0],
        [2.0, 2.0, 2.0],
    ));
    // A negative size, as an importer's corners can give: flipped to [-12, -10] on x.
    s.add(Bounds::from_position_size(
        [-10.0, 0.0, 0.0],
        [-2.0, 1.0, 1.0],
    ));
    s
}

#[test]
fn empty_set_is_clear_everywhere() {
    let s = VolumeSet::default();
    assert!(s.is_empty());
    assert_eq!(
        s.clear_of(&[[0.0; 3], [1e9, -1e9, 3.0]], BELOW, ABOVE),
        vec![1, 1]
    );
}

#[test]
fn inside_and_far() {
    let s = set();
    assert_eq!(s.len(), 2);
    let pts = [
        [11.0, 1.0, 11.0],
        [0.0, 0.0, 0.0],
        [-11.0, 0.5, 0.5],
        [50.0, 0.0, 50.0],
    ];
    assert_eq!(s.clear_of(&pts, BELOW, ABOVE), vec![0, 1, 0, 1]);
}

#[test]
fn flipped_box_matches_abs() {
    let b = Bounds::from_position_size([-10.0, 0.0, 0.0], [-2.0, 1.0, 1.0]);
    assert_eq!(b.position, [-12.0, 0.0, 0.0]);
    assert_eq!(b.size, [2.0, 1.0, 1.0]);
}

#[test]
fn meeting_a_face_counts_as_near() {
    let s = set();
    // The low face grown by 1: x = 9.0 exactly is near.
    assert_eq!(s.clear_of(&[[9.0, 1.0, 11.0]], BELOW, ABOVE), vec![0]);
    // One ulp short of it is clear.
    let x = f32::from_bits(9.0f32.to_bits() - 1);
    assert_eq!(s.clear_of(&[[x, 1.0, 11.0]], BELOW, ABOVE), vec![1]);
}

#[test]
fn reach_is_asymmetric_on_y() {
    let s = set();
    // Top 2.0 grown by 2 reaches 4.0; bottom 0.0 grown by 1 reaches -1.0.
    assert_eq!(
        s.clear_of(
            &[
                [11.0, 4.0, 11.0],
                [11.0, 4.5, 11.0],
                [11.0, -1.0, 11.0],
                [11.0, -1.5, 11.0]
            ],
            BELOW,
            ABOVE
        ),
        vec![0, 1, 0, 1]
    );
}

#[test]
fn nan_is_never_clear() {
    let s = VolumeSet::default();
    assert_eq!(
        s.clear_of(
            &[[f32::NAN, 0.0, 0.0], [0.0, f32::INFINITY, 0.0]],
            BELOW,
            ABOVE
        ),
        vec![0, 0]
    );
}

#[test]
fn clear_resets() {
    let mut s = set();
    s.clear();
    assert!(s.is_empty());
    assert_eq!(s.clear_of(&[[11.0, 1.0, 11.0]], BELOW, ABOVE), vec![1]);
}

#[test]
fn columns_touch_boxes_by_feet_and_head() {
    let mut set = VolumeSet::default();
    set.add(Bounds::from_position_size([0.0, 0.0, 0.0], [2.0, 1.0, 2.0]));
    set.add(Bounds::from_position_size(
        [10.0, 5.0, 0.0],
        [2.0, 1.0, 2.0],
    ));
    set.add(Bounds::from_position_size(
        [50.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
    ));
    // Feet on the first box's top face; the second's low face at head height.
    let feet = [[1.0, 1.0, 1.0], [11.0, 3.0, 1.0]];
    assert_eq!(set.touched(&feet, &[2.0, 2.0]), vec![0, 1]);
    // A shorter body stops under the second.
    assert_eq!(set.touched(&feet, &[2.0, 1.5]), vec![0]);
    assert_eq!(
        set.touched_columns(&feet, &[2.0, 2.0]),
        vec![0, 1, 0, 1, 1, 1]
    );
    assert_eq!(set.touched_columns(&feet, &[2.0, 1.5]), vec![0, 1, 0]);
    // Beside the first box: only a wide body reaches it.
    let beside = [[2.3, 0.0, 1.0]];
    assert!(set.touched_columns(&beside, &[1.8]).is_empty());
    assert_eq!(set.touched_bodies(&beside, &[1.8], &[0.4]), vec![0, 1, 0]);
    assert!(set.touched_bodies(&beside, &[1.8], &[0.2]).is_empty());
    assert!(set.touched(&[], &[]).is_empty());
    assert_eq!(set.touched(&[[f32::NAN; 3]], &[1.0]), vec![0, 1, 2]);
}

#[test]
fn near_bits_joins_the_near_boxes() {
    let mut set = VolumeSet::default();
    set.add_masked(
        Bounds::from_position_size([0.0, 0.0, 0.0], [2.0, 1.0, 2.0]),
        1,
    );
    set.add_masked(
        Bounds::from_position_size([1.0, 0.0, 0.0], [2.0, 1.0, 2.0]),
        4,
    );
    set.add(Bounds::from_position_size([0.0, 0.0, 0.0], [9.0, 9.0, 9.0]));
    let (below, above) = ([0.5, 2.0, 0.5], [0.5, 0.0, 0.5]);
    assert_eq!(set.near_bits([1.5, 0.5, 1.0], below, above), 5);
    // Feet two metres under the boxes, on the grown face, and just past it.
    assert_eq!(set.near_bits([0.0, -2.0, 0.0], below, above), 1);
    assert_eq!(set.near_bits([0.0, -2.01, 0.0], below, above), 0);
    assert_eq!(set.near_bits([3.5, 1.0, 2.5], below, above), 4);
    assert_eq!(set.near_bits([f32::NAN, 0.0, 0.0], below, above), -1);
    set.clear();
    assert_eq!(set.near_bits([1.5, 0.5, 1.0], below, above), 0);
}
