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
        let effect = Effect::default();
        assert!(v.add(
            kind,
            Volume {
                bounds,
                stand,
                effect
            }
        ));
    }
    assert!(!v.add(
        KINDS,
        Volume {
            bounds: UNIT,
            stand: false,
            effect: Effect::default()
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

fn with(effect: Effect) -> Volume {
    Volume {
        bounds: UNIT,
        stand: false,
        effect,
    }
}

fn body(at: [f32; 3], grounded: bool) -> Body {
    Body {
        hull: hull(at),
        feet: at,
        radius: 0.4,
        block_reach: 0.36,
        grounded,
    }
}

const RULES: Rules = Rules {
    lethal: 100.0,
    gravity: 20.0,
    delta: 0.5,
};

const OUT: [f32; 3] = [9.0; 3];

#[test]
fn a_held_push_becomes_the_riders_own_on_leaving() {
    let mut v = HullVolumes::default();
    let push = [3.0, 0.0, 0.0];
    v.add(
        PUSH,
        with(Effect {
            push,
            ..Default::default()
        }),
    );
    let mut r = Rider::default();
    assert_eq!(r.step(&v, &body(OUT, true), 1, &RULES), 0);
    assert_eq!(r.step(&v, &body([0.0; 3], true), 2, &RULES), PUSHED);
    assert_eq!((r.base, r.carry), (push, [0.0; 3]));
    assert_eq!(r.step(&v, &body(OUT, true), 3, &RULES), PUSHED);
    assert_eq!((r.base, r.carry), ([0.0; 3], push));
    // The same tick replayed reads the same last tick.
    assert_eq!(r.step(&v, &body(OUT, true), 3, &RULES), PUSHED);
    assert_eq!(r.step(&v, &body(OUT, true), 4, &RULES), 0);
}

#[test]
fn once_pushes_act_on_entering_and_leave_ones_on_leaving() {
    let mut v = HullVolumes::default();
    for (x, leave) in [(1.0, false), (2.0, true)] {
        v.add(
            PUSH,
            with(Effect {
                push: [x, 1.0, 0.0],
                once: true,
                leave,
                ..Default::default()
            }),
        );
    }
    let mut r = Rider::default();
    assert_eq!(r.step(&v, &body([0.0; 3], true), 1, &RULES), PUSHED);
    assert_eq!(r.impulses, vec![[1.0, 1.0, 0.0]]);
    assert_eq!(r.step(&v, &body([0.0; 3], true), 2, &RULES), 0);
    assert_eq!(r.step(&v, &body(OUT, true), 3, &RULES), PUSHED);
    assert_eq!(r.impulses, vec![[2.0, 1.0, 0.0]]);
}

#[test]
fn a_block_sinks_after_its_delay_and_only_under_a_grounded_rider() {
    let mut v = HullVolumes::default();
    v.add(
        BLOCK,
        with(Effect {
            amount: 1.0,
            ..Default::default()
        }),
    );
    let mut r = Rider::default();
    let at = [0.0; 3];
    assert_eq!(r.step(&v, &body(at, true), 1, &RULES), 0);
    assert_eq!(r.step(&v, &body(at, false), 2, &RULES), 0);
    assert_eq!(r.step(&v, &body(at, true), 3, &RULES), 0);
    assert_eq!(r.step(&v, &body(at, true), 4, &RULES), SANK);
    assert_eq!(r.last, 0);
}

#[test]
fn gravity_belts_and_hurt_are_told_apart() {
    let mut v = HullVolumes::default();
    let amount = |amount| {
        with(Effect {
            amount,
            ..Default::default()
        })
    };
    v.add(GRAVITY, amount(0.25));
    v.add(CONVEYOR, amount(0.0));
    let mut r = Rider::default();
    let at = [0.0; 3];
    assert_eq!(r.step(&v, &body(at, false), 1, &RULES), FALLS);
    assert_eq!(r.fall, 0.75 * 20.0 * 0.5);
    assert_eq!(r.step(&v, &body(at, true), 2, &RULES), CARRIED);
    v.add(HURT, amount(99.0));
    v.add(HURT, amount(100.0));
    assert_eq!(r.step(&v, &body(at, true), 3, &RULES), CARRIED | HURTS);
    assert_eq!(r.last, 1);
}

#[test]
fn a_ride_ends_at_the_goal_the_limit_or_when_it_settles() {
    let rules = RideRules {
        limit: 10,
        settle_ticks: 3,
        settle_radius: 1.5,
        tick_rate: 2,
        ..Default::default()
    };
    let mut r = Ride::default();
    assert!(!r.judge([0.0; 3], EVENT_NONE, &rules));
    for _ in 0..3 {
        r.drove([3.0, 4.0, 0.0], 7, &rules);
    }
    assert_eq!((r.ticks, r.far, r.worst_usec, r.usec), (3, 5.0, 7, 21));
    assert!(r.judge([1.0, 0.0, 0.0], EVENT_NONE, &rules));
    assert_eq!(r.stuck, 1);
    assert!(!r.judge([9.0, 0.0, 0.0], EVENT_NONE, &rules));
    assert!(r.judge([9.0, 0.0, 0.0], EVENT_GOAL, &rules));
    assert_eq!((r.arrived, r.best), (1, 1.5));
    assert!(r.judge([0.0; 3], EVENT_BELOW, &rules));
    r.ticks = 10;
    assert!(r.judge([50.0; 3], EVENT_NONE, &rules));
    assert_eq!((r.fell, r.stuck), (1, 2));
}

#[test]
fn a_guide_line_measures_the_floor_plan() {
    let line = GuideLine {
        points: vec![[0.0, 10.0, 0.0], [10.0, 0.0, 0.0], [10.0, 0.0, 10.0]],
    };
    assert_eq!(line.progress([5.0, -90.0, 1.0]), 5.0);
    assert_eq!(line.height([5.0, -90.0, 1.0]), 5.0);
    assert_eq!(line.progress([12.0, 0.0, 4.0]), 14.0);
    assert_eq!(line.progress([-3.0, 0.0, 0.0]), 0.0);
    assert_eq!(GuideLine::default().height([0.0, 2.0, 0.0]), 2.0);
}
