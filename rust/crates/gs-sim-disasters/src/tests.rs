use super::*;

fn wind() -> Wind {
    Wind {
        origin: Vec3::default(),
        radius: 100.0,
        full: Vec3::new(0.0, 0.0, 10.0),
        gain: 0.35,
        cap: 3.0,
    }
}

fn funnel() -> Funnel {
    Funnel {
        centre: Vec3::default(),
        radius: 60.0,
        intensity: 1.0,
        envelope: 1.0,
        speed_cap: 38.0,
        strength: 1.0,
        lift: 1.8,
    }
}

#[test]
fn wind_fades_at_the_rim_and_stops_past_it() {
    let w = wind();
    assert_eq!(w.at(Vec3::new(50.0, 9.0, 0.0)), w.full);
    assert_eq!(w.at(Vec3::new(87.5, 0.0, 0.0)), Vec3::new(0.0, 0.0, 5.0));
    assert_eq!(w.at(Vec3::new(100.0, 0.0, 0.0)), Vec3::default());
}

#[test]
fn a_body_moving_with_the_wind_gets_no_push() {
    let w = wind();
    let still = w.impulse(w.full, Vec3::default(), 2.0, 1.0, 0.5);
    assert_eq!(still, Vec3::new(0.0, 0.0, 3.0));
    let along = w.impulse(w.full, Vec3::new(0.0, 0.0, 12.0), 2.0, 1.0, 0.5);
    assert_eq!(along, Vec3::default());
    assert_eq!(
        push_accel(Vec3::default(), w.full, 1.0, 1.0),
        Vec3::default()
    );
}

#[test]
fn a_funnel_pulls_in_and_lifts_only_near_its_axis() {
    let f = funnel();
    let near = f.flow(Vec3::new(10.0, 0.0, 0.0));
    assert!(near.x < 0.0 && near.y > 0.0);
    assert_eq!(f.flow(Vec3::new(50.0, 0.0, 0.0)).y, 0.0);
    assert_eq!(f.flow(Vec3::new(60.0, 0.0, 0.0)), Vec3::default());
    assert_eq!(
        f.shove(Vec3::new(1.0, 1.0, 0.0), 1.0),
        Vec3::new(1.0, 1.8, 0.0)
    );
}

#[test]
fn a_quake_draws_three_for_a_body_and_two_for_a_person() {
    let q = Quake {
        origin: Vec3::default(),
        radius: 90.0,
        intensity: 1.0,
        envelope: 1.0,
    };
    assert_eq!(q.falloff(Vec3::new(45.0, 0.0, 0.0)), 0.25);
    let mut asked = Vec::new();
    q.kick(1.0, 1.0, |lo, hi| {
        asked.push((lo, hi));
        hi
    });
    q.stumble(1.0, |lo, hi| {
        asked.push((lo, hi));
        hi
    });
    let side = (-1.0, 1.0);
    assert_eq!(asked, [side, (0.3, 1.0), side, side, side]);
}

#[test]
fn a_blast_reaches_its_radius() {
    let at = Vec3::default();
    assert_eq!(blast(at, 6.0, 1.0, Vec3::new(6.1, 0.0, 0.0), 1.0), None);
    let up = blast(at, 6.0, 1.0, Vec3::new(0.0, 3.0, 0.0), 1.0);
    assert_eq!(up, Some(Vec3::new(0.0, 4.5, 0.0)));
}
