use super::*;

const UNIT: Hull = Hull {
    position: [0.0; 3],
    size: [1.0; 3],
};

fn hull(position: [f32; 3]) -> Hull {
    Hull {
        position,
        size: [1.0; 3],
    }
}

#[test]
fn a_box_zone_holds_its_low_faces_only() {
    let z = Zone::Box {
        from: [0.0; 3],
        to: [2.0; 3],
    };
    assert!(z.contains([0.0; 3]));
    assert!(!z.contains([2.0, 1.0, 1.0]));
    assert!(!z.contains([1.0, f32::NAN, 1.0]));
    // Corners the wrong way round hold nothing.
    let inverted = Zone::Box {
        from: [2.0; 3],
        to: [0.0; 3],
    };
    assert!(!inverted.contains([1.0; 3]));
}

#[test]
fn a_sphere_zone_holds_its_surface() {
    let z = Zone::Sphere {
        centre: [1.0, 0.0, 0.0],
        radius: 2.0,
    };
    assert!(z.contains([3.0, 0.0, 0.0]));
    assert!(!z.contains([3.001, 0.0, 0.0]));
}

#[test]
fn events_keep_their_order() {
    let all = Zone::Box {
        from: [-10.0; 3],
        to: [10.0; 3],
    };
    let mut c = CourseZones {
        goals: vec![all],
        pits: vec![all],
        stuck_fall: 45.7,
    };
    assert_eq!(c.event_of([0.0, -5.0, 0.0], -50.0, -4.0), EVENT_BELOW);
    assert_eq!(c.event_of([0.0; 3], -50.0, -4.0), EVENT_PIT);
    assert_eq!(c.event_of([0.0; 3], -45.0, -4.0), EVENT_GOAL);
    c.goals.clear();
    assert_eq!(c.event_of([0.0; 3], 0.0, -4.0), EVENT_PIT);
    assert_eq!(c.event_of([11.0, 0.0, 0.0], 0.0, -4.0), EVENT_NONE);
}

#[test]
fn hulls_that_only_meet_do_not_touch() {
    assert!(UNIT.intersects(&hull([0.5; 3])));
    assert!(!UNIT.intersects(&hull([1.0, 0.0, 0.0])));
    assert!(!UNIT.intersects(&hull([-1.0, 0.0, 0.0])));
}

#[test]
fn feet_stand_within_reach_of_a_top() {
    assert!(UNIT.stood_on([1.2, 1.05, 0.5], 0.4, 0.1));
    assert!(!UNIT.stood_on([1.2, 1.2, 0.5], 0.4, 0.1));
    assert!(!UNIT.stood_on([1.5, 1.0, 0.5], 0.4, 0.1));
}

#[test]
fn volumes_answer_by_kind_and_in_order() {
    let mut v = HullVolumes {
        tolerance: 0.1,
        ..Default::default()
    };
    for (kind, bounds, stand) in [
        (0, hull([50.0; 3]), false),
        (0, UNIT, false),
        (0, hull([0.5; 3]), false),
        (2, UNIT, true),
        (2, UNIT, false),
    ] {
        assert!(v.add(kind, Volume { bounds, stand }));
    }
    assert!(!v.add(
        KINDS,
        Volume {
            bounds: UNIT,
            stand: false
        }
    ));
    assert_eq!(v.len(), 5);
    let body = hull([0.6; 3]);
    let far = [90.0; 3];
    assert_eq!(v.touches(&body, far, 0.4), 0b101);
    assert_eq!(v.hits(0, &body), vec![1, 2]);
    assert_eq!(v.hits(2, &body), vec![1]);
    assert_eq!(v.first_on(2, &body, far, 0.4), Some(1));
    assert_eq!(v.first_on(2, &body, [0.5, 1.0, 0.5], 0.4), Some(0));
    assert_eq!(v.first_on(1, &body, far, 0.4), None);
    assert_eq!(v.first_on(9, &body, far, 0.4), None);
    v.clear();
    assert!(v.is_empty());
    assert_eq!(v.touches(&body, far, 0.4), 0);
}
