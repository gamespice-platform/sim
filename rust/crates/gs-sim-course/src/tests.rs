use super::*;

const UPRIGHT: [Vec3; 3] = [
    Vec3::new(1.0, 0.0, 0.0),
    Vec3::new(0.0, 1.0, 0.0),
    Vec3::new(0.0, 0.0, 1.0),
];
/// The inverse of a quarter turn about up.
const QUARTER: [Vec3; 3] = [
    Vec3::new(0.0, 0.0, -1.0),
    Vec3::new(0.0, 1.0, 0.0),
    Vec3::new(1.0, 0.0, 0.0),
];
const REACH: Reach = Reach {
    start: 0.7,
    end: 0.6,
    height: 1.0,
};

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

fn zone(inverse: [Vec3; 3], at: Vec3, half: [f64; 3]) -> Zone {
    Zone {
        inverse,
        at,
        low: half.map(|h| -h),
        high: half,
    }
}

#[test]
fn a_face_is_inside_and_a_turn_swaps_the_sides() {
    let flat = zone(UPRIGHT, v(10.0, 0.0, 0.0), [2.0, 1.0, 0.5]);
    assert!(flat.holds(v(12.0, 1.0, 0.5)));
    assert!(!flat.holds(v(12.1, 0.0, 0.0)));
    assert!(!flat.holds(v(10.0, 0.0, 2.0)));
    let turned = zone(QUARTER, v(10.0, 0.0, 0.0), [2.0, 1.0, 0.5]);
    assert!(turned.holds(v(10.0, 0.0, 2.0)));
    assert!(!turned.holds(v(12.0, 0.0, 0.0)));
}

#[test]
fn no_number_is_in_no_zone() {
    let z = zone(UPRIGHT, v(0.0, 0.0, 0.0), [1.0, 1.0, 1.0]);
    assert!(!z.holds(v(f32::NAN, 0.0, 0.0)));
    assert!(!z.holds(v(0.0, f32::INFINITY, 0.0)));
}

#[test]
fn the_first_zone_wins_and_a_lift_is_per_group() {
    let mut set = ZoneSet::default();
    let at = v(0.0, 1.0, 0.0);
    assert!(set.add(1, zone(UPRIGHT, v(50.0, 0.0, 0.0), [1.0, 1.0, 1.0])));
    assert!(set.add(1, zone(UPRIGHT, at, [1.0, 0.2, 1.0])));
    assert!(set.add(1, zone(UPRIGHT, at, [1.0, 0.2, 1.0])));
    assert!(set.add(2, zone(UPRIGHT, at, [1.0, 0.2, 1.0])));
    assert!(set.set_lift(1, v(0.0, 0.9, 0.0)));
    assert_eq!((set.count(0), set.count(1), set.count(2)), (0, 3, 1));
    let points = [v(0.0, 0.0, 0.0), at];
    assert_eq!(
        set.first_in(&points, &[0, 1, 2, 9]),
        [-1, 1, -1, -1, -1, -1, 0, -1]
    );
    set.clear();
    assert_eq!(set.first(1, points[0]), -1);
}

#[test]
fn a_group_out_of_range_is_refused() {
    let mut set = ZoneSet::default();
    let z = zone(UPRIGHT, v(0.0, 0.0, 0.0), [1.0, 1.0, 1.0]);
    assert!(!set.add(-1, z));
    assert!(!set.add(MAX_GROUPS as i64, z));
    assert_eq!(set.first(-1, z.at), -1);
    let mut legs = LegSet::default();
    assert!(!legs.set(-1, &[], &[]));
    assert!(!legs.set(0, &[z.at], &[]));
}

#[test]
fn a_leg_needs_its_start_underfoot_and_its_end_on_the_path() {
    let mut legs = LegSet::default();
    let from = [v(5.0, 0.0, 0.0), v(0.5, 0.0, 0.0), v(0.0, 0.5, 0.5)];
    let to = [v(9.0, 0.0, 0.0), v(9.0, 0.0, 0.0), v(9.0, 0.0, 3.0)];
    assert!(legs.set(0, &from, &to));
    let feet = v(0.0, 0.0, 0.0);
    let path = [v(2.0, 0.0, 0.0), v(9.0, 0.5, 0.5), v(9.0, 0.0, 3.0)];
    assert_eq!(legs.leg_at(0, feet, &path, REACH, 0), 1);
    assert_eq!(legs.leg_at(0, feet, &path, REACH, 2), 2);
    assert_eq!(legs.leg_at(0, feet, &path, REACH, 3), -1);
    assert_eq!(legs.leg_at(0, feet, &path[..1], REACH, 0), -1);
    assert_eq!(legs.leg_at(0, v(0.0, 1.5, 0.0), &path, REACH, 0), -1);
    assert_eq!(legs.leg_at(3, feet, &path, REACH, 0), -1);
    assert!(legs.set(0, &[], &[]));
    assert_eq!(legs.count(0), 0);
}

fn at(origin: Vec3) -> gs_sim_math::Xform {
    gs_sim_math::Xform {
        origin,
        ..gs_sim_math::Xform::IDENTITY
    }
}

fn grid() -> Tiles {
    Tiles {
        cols: 3,
        rows: 4,
        tile: 2.0,
        gap: 0.25,
        period: 6.0,
        down: 0.3,
        seed: 1,
    }
}

#[test]
fn a_deck_holds_up_what_stands_on_it() {
    let mut deck = Deck::default();
    deck.add(Kind::Other, at(v(0.0, 0.0, 0.0)));
    assert!(!deck.supported(v(0.0, 0.0, 0.0), 0));
    let size = v(4.0, 1.0, 4.0);
    deck.add(Kind::Box { size }, at(v(10.0, 0.0, 0.0)));
    assert_eq!(deck.count(), 2);
    assert!(deck.supported(v(10.0, 0.5, 0.0), 0));
    assert!(!deck.supported(v(20.0, 0.5, 0.0), 0));
    deck.clear();
    assert_eq!(deck.count(), 0);
    assert!(deck.transform_at(0, 0.0).is_none());
}

#[test]
fn a_belt_carries_and_a_box_does_not() {
    let mut deck = Deck::default();
    let size = v(4.0, 1.0, 4.0);
    deck.add(Kind::Box { size }, at(v(0.0, 0.0, 0.0)));
    deck.add(
        Kind::Conveyor {
            size,
            speed: 6.4,
            yaw: 0.0,
            pitch: 0.0,
        },
        at(v(0.0, 0.0, 0.0)),
    );
    assert_eq!(deck.carry(0, v(0.0, 0.5, 0.0), 5), Vec3::default());
    let step = deck.carry(1, v(0.0, 0.5, 0.0), 5);
    assert!((step.z + 0.1).abs() < 1e-6, "{step:?}");
    assert_eq!(deck.carry(9, v(0.0, 0.5, 0.0), 5), Vec3::default());
}

#[test]
fn tiles_are_found_and_change_once() {
    let mut deck = Deck::default();
    deck.add(Kind::Tiles(grid()), at(v(0.0, 0.0, 0.0)));
    let cell = deck.tile_cell(v(0.0, 0.0, 0.0)).expect("the middle column");
    assert_eq!((cell.piece, cell.col), (0, 1));
    assert_eq!(deck.tile_columns(v(0.0, 0.0, 0.0)).len(), 3);
    // Everything is drawn once, then only what differs.
    assert_eq!(deck.tiles_changed(0, 1.0).len(), 12);
    assert!(deck.tiles_changed(0, 1.0).iter().all(|c| c.warning > 0.0));
    let grid = grid();
    for tile in 0..12 {
        let down = grid.is_down(tile, 1.0);
        assert!(!down || grid.warning(tile, 1.0) == 0.0);
    }
}

#[test]
fn a_walk_answers_the_first_that_fits() {
    let mut walk = Walk::default();
    assert_eq!(walk.next_point(v(0.0, 0.0, 0.0)), None);
    walk.set_path(vec![v(0.3, 0.0, 0.0), v(0.3, 1.5, 0.0), v(4.0, 0.0, 0.0)]);
    assert_eq!(walk.next_point(v(0.0, 0.0, 0.0)), Some(v(0.3, 1.5, 0.0)));
    let nowhere = v(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    assert!(walk.set_teleports(
        &[nowhere, v(1.0, 0.0, 0.0)],
        &[v(9.0, 0.0, 0.0), v(9.0, 0.0, 0.0)]
    ));
    assert!(!walk.set_teleports(&[nowhere], &[]));
    assert_eq!(
        walk.teleport_at(v(9.0, 0.0, 0.5), v(0.0, 0.0, 0.0)),
        Some(1)
    );
    assert_eq!(walk.teleport_at(v(5.0, 0.0, 0.0), v(0.0, 0.0, 0.0)), None);
    let size = v(2.0, 1.0, 2.0);
    assert!(walk.set_boxes(
        &[v(0.0, 0.0, 0.0), v(0.0, 2.5, 0.0), v(1.0, -4.0, 1.0)],
        &[size; 3]
    ));
    assert!(!walk.set_boxes(&[size], &[]));
    assert_eq!(walk.hurt_at(v(0.0, 0.0, 0.0), v(1.0, 0.0, 1.0)), vec![0, 2]);
}
