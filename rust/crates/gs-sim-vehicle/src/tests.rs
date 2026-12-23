use super::*;

fn handling() -> Handling {
    Handling {
        engine_force: 4000.0,
        top_speed: 20.0,
        reverse_fraction: 0.4,
        brake_force: 6000.0,
        handbrake_force: 9000.0,
        limit_deg: 30.0,
        rate_deg: 90.0,
        falloff: 0.5,
        return_deg: 180.0,
    }
}

#[test]
fn the_steering_limit_shrinks_with_speed_and_stops_at_top_speed() {
    let h = handling();
    let full = 30f64.to_radians();
    assert!((h.limit_at(0.0) - full).abs() < 1e-12);
    assert!((h.limit_at(-20.0) - full * 0.5).abs() < 1e-12);
    assert_eq!(h.limit_at(20.0), h.limit_at(500.0));
}

#[test]
fn steering_moves_at_its_rate_and_returns_faster() {
    let h = handling();
    let one = h.steer(0.0, 1.0, 0.0, 0.1);
    assert!((one - 9f64.to_radians()).abs() < 1e-12);
    assert_eq!(h.steer(0.2, 0.0, 0.0, 0.1), 0.0);
    // Full lock is over the limit once at speed.
    assert_eq!(h.steer(0.52, 1.0, 20.0, 0.001), h.limit_at(20.0));
}

#[test]
fn the_engine_stops_at_top_speed_both_ways() {
    let h = handling();
    assert_eq!(h.engine(0.5, 3.0), 2000.0);
    assert_eq!(h.engine(1.0, 20.0), 0.0);
    assert_eq!(h.engine(-1.0, -8.0), 0.0);
    assert_eq!(h.engine(-1.0, 0.0), -1600.0);
    assert_eq!(h.engine(0.0, 0.0), 0.0);
}

#[test]
fn the_handbrake_is_added_to_the_foot_brake() {
    let cmd = Command {
        brake: 0.5,
        handbrake: true,
        ..Command::default()
    };
    let (foot, hand) = handling().brakes(&cmd, 0.02, 4, 2);
    assert!((foot - 15.0).abs() < 1e-9);
    assert!((hand - 90.0).abs() < 1e-9);
}

#[test]
fn a_spring_pushes_up_and_never_pulls() {
    let hover = Hover {
        ride_height: 1.0,
        stiffness: 40.0,
        damping: 4.0,
        mass: 10.0,
        ..Hover::default()
    };
    let mut body = Motion {
        at: Xform::IDENTITY,
        ..Motion::default()
    };
    let from = Vec3::new(1.0, 0.0, 0.0);
    let ground = Vec3::new(1.0, -0.5, 0.0);
    assert_eq!(hover.spring(&body, from, ground).0.y, 200.0);
    body.linear.y = 50.0;
    assert_eq!(hover.spring(&body, from, ground).0.y, 0.0);
}

#[test]
fn a_hovercraft_brakes_against_the_way_it_goes() {
    let body = Motion {
        at: Xform::IDENTITY,
        linear: Vec3::new(0.0, 0.0, -5.0),
        ..Motion::default()
    };
    let cmd = Command {
        brake: 1.0,
        ..Command::default()
    };
    let t = Hover::default().thrust(&handling(), &body, &cmd, 0.1, 0.02);
    assert_eq!(t.braking, Some(Vec3::new(0.0, 0.0, 6000.0)));
    assert!(t.torque.y < 0.0);
}

#[test]
fn a_hit_is_felt_at_the_contact_that_faces_the_lost_speed() {
    let lost = Vec3::new(0.0, 0.0, -4.0);
    let wall = Contact {
        impulse: Vec3::default(),
        at: Vec3::new(0.0, 0.0, -2.0),
        normal: Vec3::new(0.0, 0.0, 1.0),
    };
    let road = Contact {
        at: Vec3::new(0.0, -1.0, 0.0),
        normal: Vec3::new(0.0, 1.0, 0.0),
        ..wall
    };
    let (at, dv) = felt([wall, road], lost, 1000.0, 1.5).unwrap();
    assert_eq!(dv, 4.0);
    assert!(at.z < -1.9 && at.y > -0.05);
    assert!(felt([wall], lost, 1000.0, 4.5).is_none());
    assert!(felt([], lost, 1000.0, 1.5).is_none());
}

#[test]
fn an_impulse_counts_by_the_bodys_mass() {
    let c = Contact {
        impulse: Vec3::new(3000.0, 0.0, 0.0),
        at: Vec3::new(1.0, 2.0, 3.0),
        normal: Vec3::new(1.0, 0.0, 0.0),
    };
    assert_eq!(
        felt([c], Vec3::default(), 1000.0, 1.5),
        Some((Vec3::new(1.0, 2.0, 3.0), 3.0))
    );
}

#[test]
fn damaged_wheels_drag_and_shake() {
    let rub = Rub {
        popped_drag: 0.06,
        hub_drag: 0.5,
        popped_wobble: 0.35,
        worn_wobble: 0.2,
    };
    let mut wheel = Rolling {
        state: Wheel::Lost,
        worn: 1.0,
        radius: 0.4,
        point_v: Vec3::new(0.0, 3.0, -10.0),
        right: Vec3::new(1.0, 0.0, 0.0),
        mass: 1000.0,
        load: 2450.0,
    };
    let mut phase = 0.0;
    let hub = rub.step(&wheel, &mut phase, 0.02);
    assert_eq!((hub.speed, hub.shake, phase), (10.0, None, 0.0));
    assert_eq!(hub.drag, Some(Vec3::new(0.0, 0.0, 1225.0)));
    wheel.state = Wheel::Popped;
    let burst = rub.step(&wheel, &mut phase, 0.02);
    assert!(burst.drag.is_some() && burst.shake.is_some() && phase > 0.0);
    wheel.state = Wheel::Intact;
    assert!(rub.step(&wheel, &mut phase, 0.02).drag.is_none());
}
