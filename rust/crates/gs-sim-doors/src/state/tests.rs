use super::*;

const BODY: Body = Body {
    radius: 0.35,
    below: 0.5,
    above: 0.95,
    look: 2.0,
};

/// A metre wide door at the origin, hinged on its left (x = -0.5), opening ninety degrees.
fn door(motion: Motion) -> Door {
    Door {
        spec: Spec {
            at: [0.0, 1.0, 0.0],
            size: [1.0, 2.0, 0.1],
            angle: 90.0,
            side: -1.0,
            motion,
            away: true,
            ..Spec::default()
        },
        swing: Swing {
            open: false,
            flip: false,
            since: -1,
            ticks: 10,
        },
        posed: None,
    }
}

fn close(a: Vec3, b: Vec3) -> bool {
    a.distance_to(b) < 1e-5
}

#[test]
fn a_use_runs_from_one_end_to_the_other() {
    let mut s = door(Motion::Swing).swing;
    assert_eq!(s.fraction(50), 0.0);
    s.open = true;
    assert_eq!(s.fraction(50), 1.0);
    s.since = 100;
    assert_eq!(
        (s.fraction(100), s.fraction(105), s.fraction(200)),
        (0.0, 0.5, 1.0)
    );
    s.open = false;
    assert_eq!((s.fraction(100), s.fraction(110)), (1.0, 0.0));
    assert!(!s.moving(99) && s.moving(100) && s.moving(109) && !s.moving(110));
}

#[test]
fn the_hinge_edge_stays_and_the_free_edge_swings() {
    let d = door(Motion::Swing).spec;
    let shut = d.ends(0.0, false);
    assert!(close(shut[0], Vec3::new(-0.5, 1.0, 0.0)) && close(shut[1], Vec3::new(0.5, 1.0, 0.0)));
    let open = d.ends(1.0, false);
    assert!(close(open[0], shut[0]) && close(open[1], Vec3::new(-0.5, 1.0, -1.0)));
    let other = d.ends(1.0, true);
    assert!(close(other[1], Vec3::new(-0.5, 1.0, 1.0)));
}

#[test]
fn slides_and_lifts_travel() {
    let slide = door(Motion::Slide).spec;
    assert!(close(
        slide.panel(1.0, false).origin,
        Vec3::new(-1.0, 1.0, 0.0)
    ));
    let mut lift = door(Motion::Lift).spec;
    assert!(close(
        lift.panel(1.0, false).origin,
        Vec3::new(0.0, 2.92, 0.0)
    ));
    lift.travel = 0.5;
    assert!(close(
        lift.panel(1.0, false).origin,
        Vec3::new(0.0, 1.5, 0.0)
    ));
}

#[test]
fn a_door_opens_away_from_its_user() {
    let d = door(Motion::Swing).spec;
    for z in [-1.0f32, 1.0] {
        let user = Vec3::new(0.0, 1.6, z);
        let free = d.ends(1.0, d.flips_for(user))[1];
        assert!(free.z * z < 0.0, "user at {z}, free edge at {}", free.z);
    }
    assert!(
        !door(Motion::Slide)
            .spec
            .flips_for(Vec3::new(0.0, 1.6, -1.0))
    );
}

#[test]
fn a_sweep_meets_a_body_on_its_side_only() {
    let d = door(Motion::Swing).spec;
    let inside = Vec3::new(0.0, 0.0, -0.6);
    assert!(d.sweeps(inside, 0.35, 1.8, 0.0, 1.0, false));
    assert!(!d.sweeps(inside, 0.35, 1.8, 0.0, 1.0, true));
    assert!(!d.sweeps(Vec3::new(0.0, 5.0, -0.6), 0.35, 1.8, 0.0, 1.0, false));
}

#[test]
fn a_door_is_due_once_until_it_moves() {
    let mut doors = [door(Motion::Swing), door(Motion::Lift)];
    let mut out = Vec::new();
    due(&mut doors, 5, &mut out);
    assert_eq!(out, [0, 1]);
    due(&mut doors, 6, &mut out);
    assert!(out.is_empty());
    doors[1].swing.open = true;
    doors[1].swing.since = 6;
    due(&mut doors, 6, &mut out);
    assert!(out.is_empty());
    due(&mut doors, 7, &mut out);
    assert_eq!(out, [1]);
}

#[test]
fn a_walk_through_an_open_panel_goes_round_its_free_edge() {
    let mut doors = [door(Motion::Swing)];
    let at = Vec3::new(-1.2, 0.0, -0.6);
    let corner = Vec3::new(0.6, 0.0, -0.6);
    assert!(detour(&doors, at, corner, 0, &BODY).is_none(), "shut");
    doors[0].swing.open = true;
    let found = detour(&doors, at, corner, 0, &BODY).expect("the panel is across the walk");
    assert_eq!(found.index, 0);
    assert!(close(found.edge, Vec3::new(-0.5, 0.6, -1.0)));
    assert!(close(found.points[0], Vec3::new(-0.8, 0.0, -1.7)));
    assert!(close(found.points[1], Vec3::new(0.2, 0.0, -1.47)));
    assert!(close(found.reach, Vec3::new(-0.5, 0.6, -2.05)));
    assert!(close(found.pinch, Vec3::new(0.25, 0.6, -1.0)));
    // Alongside it, and a storey up.
    assert!(detour(&doors, at, Vec3::new(-1.2, 0.0, 1.0), 0, &BODY).is_none());
    let up = Vec3::new(0.0, 3.0, 0.0);
    assert!(detour(&doors, at + up, corner + up, 0, &BODY).is_none());
}

#[test]
fn the_nearest_open_panel_is_found() {
    let mut doors = [door(Motion::Swing), door(Motion::Swing)];
    doors[1].spec.at[0] = 3.0;
    let at = Vec3::new(2.0, 0.0, -0.5);
    assert_eq!(open_near(&doors, at, 5.0, 0, &BODY), None);
    doors[0].swing.open = true;
    assert_eq!(open_near(&doors, at, 5.0, 0, &BODY), Some(0));
    doors[1].swing.open = true;
    assert_eq!(open_near(&doors, at, 5.0, 0, &BODY), Some(1));
    assert_eq!(open_near(&doors, at, 0.4, 0, &BODY), None);
}
