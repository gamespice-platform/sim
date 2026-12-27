use super::pose::{BLOCK_TICKS, Held, Path, Shape, Sweep, Touch, Track};
use super::*;
use gs_sim_math::Xform;

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance_to(b) < 1e-4
}

fn lift() -> Track {
    let mut t = Track {
        shape: Shape::Slide(Vec3::new(0.0, 1.0, 0.0), 2.0),
        half: Vec3::new(1.0, 0.1, 1.0),
        ..Track::default()
    };
    t.bound();
    t
}

fn train(turns: bool) -> Track {
    let at = |x, z| Vec3::new(x, 0.0, z);
    Track {
        mover: Mover {
            kind: Kind::Path,
            length: 20.0,
            ..Mover::default()
        },
        shape: Shape::Path(Path {
            corners: vec![at(0.0, 0.0), at(0.0, 10.0), at(10.0, 10.0)],
            cum: vec![0.0, 10.0],
            turns,
        }),
        ..Track::default()
    }
}

#[test]
fn a_lift_takes_its_rider_along() {
    let t = lift();
    let s = Sweep::new(&t, &t.pose(0.0), &t.pose(0.1), 0.15, true).unwrap();
    let Touch::Rides(by) = s.touch(Vec3::new(0.0, 0.12, 0.0), 1.8, 0.4) else {
        panic!("not riding");
    };
    assert!(near(by, Vec3::new(0.0, 0.2, 0.0)));
    assert_eq!(s.touch(Vec3::new(5.0, 0.12, 0.0), 1.8, 0.4), Touch::Clear);
}

#[test]
fn a_lift_pushes_who_is_under_it() {
    let t = lift();
    let s = Sweep::new(&t, &t.pose(0.9), &t.pose(0.8), 0.15, true).unwrap();
    let feet = Vec3::new(0.0, 0.0, 0.0);
    let Touch::Pushes(by) = s.touch(feet, 1.62, 0.4) else {
        panic!("not pushed");
    };
    assert!(near(by, Vec3::new(0.0, -0.2, 0.0)));
    let s = Sweep::new(&t, &t.pose(0.9), &t.pose(0.8), 0.15, false).unwrap();
    assert_eq!(s.touch(feet, 1.62, 0.4), Touch::Clear);
}

#[test]
fn a_mover_at_rest_has_no_step() {
    let t = lift();
    assert!(Sweep::new(&t, &t.pose(0.5), &t.pose(0.5), 0.15, true).is_none());
    assert!(Track::default().shown(0.5).is_none());
}

#[test]
fn a_hinge_turns_about_its_pivot() {
    let mut t = Track {
        shape: Shape::Hinge(Vec3::new(0.0, 1.0, 0.0), 90.0),
        origin: Vec3::new(1.0, 0.0, 0.0),
        ..Track::default()
    };
    t.side = 1.0;
    let end = t.pose(1.0).xform(Vec3::new(2.0, 0.0, 0.0));
    assert!(near(end, Vec3::new(1.0, 0.0, -1.0)));
    t.side = -1.0;
    let end = t.pose(1.0).xform(Vec3::new(2.0, 0.0, 0.0));
    assert!(near(end, Vec3::new(1.0, 0.0, 1.0)));
}

#[test]
fn a_train_follows_its_corners_and_a_tank_turns() {
    let track = train(false);
    assert!(near(track.pose(15.0).origin, Vec3::new(5.0, 0.0, 10.0)));
    assert_eq!(track.pose(15.0).rows, Xform::IDENTITY.rows);
    let tank = train(true);
    let ahead = tank.pose(15.0).basis_xform(Vec3::new(0.0, 0.0, 1.0));
    assert!(near(ahead, Vec3::new(1.0, 0.0, 0.0)));
    let half = tank.pose(10.0).basis_xform(Vec3::new(0.0, 0.0, 1.0));
    assert!((half.x - half.z).abs() < 1e-4);
    assert!(near(
        tank.shown(15.0).unwrap().origin,
        Vec3::new(5.0, 0.0, 10.0)
    ));
}

#[test]
fn a_body_that_does_not_give_way_blocks() {
    let push = Vec3::new(0.1, 0.0, 0.0);
    let mut held = Held::next(None, Vec3::default(), push);
    for _ in 0..BLOCK_TICKS {
        held = Held::next(Some(&held), Vec3::default(), push);
    }
    assert_eq!(held.steps, BLOCK_TICKS);
    assert_eq!(Held::next(Some(&held), push, push).steps, 0);
}
