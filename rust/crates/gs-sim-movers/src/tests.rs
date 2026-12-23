use super::*;

fn door() -> Mover {
    Mover {
        to: 1.0,
        start: 10,
        seconds: 2.0,
        off: 1.0,
        stretch: 1.0,
        reach: 1.0,
        ..Mover::default()
    }
}

fn due(m: Mover, tick: i64, feet: Vec3, ride: f64, pushes: bool) -> bool {
    let bodies = Bodies {
        feet: &[feet],
        heights: &[1.8],
        radii: &[0.4],
    };
    Movers { rows: vec![m] }
        .due(tick, 20, bodies, ride, pushes)
        .next()
        .is_some()
}

#[test]
fn a_door_opens_in_a_straight_line_and_stops() {
    let d = door();
    assert_eq!(d.travel(10, 20), 0.0);
    assert_eq!(d.travel(30, 20), 0.5);
    assert_eq!(d.travel(50, 20), 1.0);
    assert_eq!(d.travel(500, 20), 1.0);
}

#[test]
fn a_spinner_ramps_to_its_speed() {
    let s = Mover {
        kind: Kind::Spin,
        speed: 2.0,
        accel: 1.0,
        ..Mover::default()
    };
    assert_eq!(s.travel(20, 20), 0.5);
    assert_eq!(s.travel(40, 20), 2.0);
    assert_eq!(s.travel(60, 20), 4.0);
}

#[test]
fn a_ring_wraps_both_ways_and_an_open_path_stops_at_its_ends() {
    let mut t = Mover {
        kind: Kind::Path,
        at: 9.0,
        speed: 2.0,
        length: 10.0,
        ring: true,
        ..Mover::default()
    };
    assert_eq!(t.travel(20, 20), 1.0);
    t.speed = -10.0;
    assert_eq!(t.travel(20, 20), 9.0);
    t.ring = false;
    assert_eq!(t.travel(20, 20), 0.0);
    t.length = 0.0;
    assert_eq!(t.travel(20, 20), 0.0);
}

#[test]
fn only_a_moving_box_with_somebody_near_is_due() {
    let near = Vec3::new(2.0, 0.0, 0.0);
    let far = Vec3::new(20.0, 0.0, 0.0);
    assert!(due(door(), 20, near, 0.15, true));
    assert!(!due(door(), 20, far, 0.15, true));
    assert!(!due(door(), 10, near, 0.15, true) || door().travel(9, 20) != door().travel(10, 20));
    assert!(!due(door(), 200, near, 0.15, true));
    let boxless = Mover {
        reach: -1.0,
        ..door()
    };
    assert!(!due(boxless, 20, near, 0.15, true));
}

#[test]
fn a_mover_nothing_bounds_is_due_wherever_the_bodies_are() {
    let train = Mover {
        kind: Kind::Path,
        speed: 1.0,
        length: 100.0,
        off: -1.0,
        ..door()
    };
    assert!(due(train, 40, Vec3::new(500.0, 0.0, 0.0), 0.15, true));
}

#[test]
fn riding_and_pushing_each_set_the_reach() {
    let at = Vec3::new(4.0, 0.0, 0.0);
    assert!(due(door(), 20, at, 0.0, true));
    assert!(!due(door(), 20, at, 0.15, false));
    assert!(due(door(), 20, at, 2.0, false));
}

#[test]
fn a_row_of_another_length_or_kind_is_refused() {
    let mut row = [0.0; ROW];
    row[13] = 2.0;
    row[14] = 7.0;
    let m = Mover::from_row(&row).expect("a full row");
    assert_eq!((m.kind, m.reach, m.centre.x), (Kind::Fraction, 2.0, 7.0));
    assert!(Mover::from_row(&row[1..]).is_none());
    row[0] = 3.0;
    assert!(Mover::from_row(&row).is_none());
}
