use super::*;

const STEP: f64 = 1.0 / 60.0;

fn tunables(mode: i64) -> Tunables {
    Tunables {
        mode,
        max_speed: 300.0,
        acceleration: 2400.0,
        friction: 1800.0,
        turn_authority: 1.0,
        full_speed_reach: 120.0,
        dead_reach: 4.0,
        turn_rate: 4.0,
        face_velocity: true,
        face_min_speed: 5.0,
        boost_multiplier: 1.6,
        restitution: 0.5,
        ..Tunables::default()
    }
}

fn arena() -> Flat {
    Flat {
        bounds: Some(Bounds::new(V2::new(-100.0, -100.0), V2::new(200.0, 200.0))),
        obstacles: Vec::new(),
    }
}

#[test]
fn topdown_reaches_its_top_speed_and_brakes() {
    let t = tunables(0);
    let mut s = State::default();
    let right = Command {
        shove: V2::new(3.0, 0.0),
        ..Command::default()
    };
    for _ in 0..30 {
        t.simulate(&mut s, &right, None, STEP);
    }
    assert_eq!(s.velocity, V2::new(300.0, 0.0));
    for _ in 0..30 {
        t.simulate(&mut s, &Command::default(), None, STEP);
    }
    assert_eq!(s.velocity, V2::ZERO);
}

#[test]
fn thrust_turns_no_faster_than_its_rate_and_wraps() {
    let t = Tunables {
        follow_aim: true,
        ..tunables(THRUST)
    };
    let mut s = State {
        facing: 3.1,
        ..State::default()
    };
    let aim = Command {
        aim: V2::new(-1.0, -0.2),
        ..Command::default()
    };
    t.simulate(&mut s, &aim, None, STEP);
    assert!((s.facing - (3.1 + 4.0 * STEP - 2.0 * PI)).abs() < 1e-9);
}

#[test]
fn a_boosting_blob_pays_mass() {
    let t = Tunables {
        boost_mass_cost: 6.0,
        mass: Some(Rules {
            base_radius: 4.0,
            radius_exponent: 0.5,
            base_speed_scale: 1.0,
            min_speed_scale: 0.2,
            ..Rules::default()
        }),
        ..tunables(BLOB)
    };
    let mut s = State {
        mass: 100.0,
        ..State::default()
    };
    let command = Command {
        aim: V2::RIGHT,
        reach: 500.0,
        buttons: BOOST,
        ..Command::default()
    };
    t.simulate(&mut s, &command, None, STEP);
    assert!((s.mass - 99.9).abs() < 1e-9);
    assert_eq!(s.velocity, V2::new(480.0, 0.0));
    assert_eq!(s.radius, 4.0 * s.mass.powf(0.5));
}

#[test]
fn walls_slide_or_bounce() {
    let command = Command {
        shove: V2::RIGHT,
        ..Command::default()
    };
    for (bounce, wanted) in [(false, 0.0), (true, -150.0)] {
        let t = Tunables {
            bounce_off_walls: bounce,
            ..tunables(0)
        };
        let mut s = State {
            at: V2::new(89.0, 0.0),
            velocity: V2::new(300.0, 0.0),
            radius: 10.0,
            ..State::default()
        };
        assert!(t.simulate(&mut s, &command, Some(&arena()), STEP));
        assert_eq!(
            (s.at, s.velocity),
            (V2::new(90.0, 0.0), V2::new(wanted, 0.0))
        );
    }
}

#[test]
fn a_dead_centre_overlap_is_pushed_right() {
    let flat = Flat {
        bounds: None,
        obstacles: vec![(V2::ZERO, 20.0)],
    };
    let hit = flat.travel(V2::ZERO, V2::ZERO, 5.0);
    assert_eq!(
        hit,
        Hit {
            at: V2::new(25.0, 0.0),
            normal: V2::RIGHT,
            blocked: true
        }
    );
}

#[test]
fn an_administrator_freezes_or_walks_through() {
    let t = tunables(0);
    let mut flat = arena();
    flat.obstacles.push((V2::new(30.0, 0.0), 20.0));
    let start = State {
        velocity: V2::new(300.0, 0.0),
        radius: 9.0,
        ..State::default()
    };
    let command = Command {
        shove: V2::RIGHT,
        ..Command::default()
    };
    let mut s = State {
        admin: FREEZE,
        ..start
    };
    t.simulate(&mut s, &command, Some(&flat), STEP);
    assert_eq!((s.at, s.velocity), (V2::ZERO, V2::ZERO));
    s = State {
        admin: NOCLIP,
        ..start
    };
    for _ in 0..60 {
        assert!(!t.simulate(&mut s, &command, Some(&flat), STEP));
    }
    assert_eq!(s.at, V2::new(91.0, 0.0));
}
