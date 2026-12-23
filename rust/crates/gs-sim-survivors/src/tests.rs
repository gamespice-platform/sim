use super::*;

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

fn team(rows: &[(Vec3, u8)]) -> Team {
    let mut t = Team::default();
    let flags: Vec<u8> = rows.iter().map(|r| r.1).collect();
    t.load(rows.iter().map(|r| r.0), &flags);
    t
}

const FREE: u8 = ALIVE | UP;

#[test]
fn a_puddle_holds_those_in_play_inside_it_in_order() {
    let t = team(&[
        (v(1.0, 0.0, 0.0), FREE),
        (v(0.0, 0.0, 0.0), 0),
        (v(0.0, 0.0, 0.0), FREE | WATCHING),
        (v(0.0, 1.5, 2.0), ALIVE),
        (v(0.0, 1.6, 0.0), FREE),
        (v(0.0, 0.0, 2.1), FREE),
    ]);
    assert_eq!(t.within(v(0.0, 0.0, 0.0), 2.0, 1.5), [0, 3]);
}

#[test]
fn a_segment_meets_the_middles_near_it() {
    let t = team(&[
        (v(5.0, 0.0, 0.0), FREE),
        (v(2.0, 0.0, 0.5), FREE),
        (v(3.0, 0.0, 0.0), 0),
        (v(-1.0, 0.0, 0.0), FREE),
    ]);
    assert_eq!(
        t.near_segment(v(0.0, 0.9, 0.0), v(4.0, 0.9, 0.0), 1.0),
        [0, 1, 3]
    );
    assert_eq!(t.near_segment(v(2.0, 0.9, 0.0), v(2.0, 0.9, 0.0), 0.6), [1]);
}

#[test]
fn the_helpers_nearer_leave_out_the_two_asked_about_and_the_held() {
    let t = team(&[
        (v(1.0, 0.0, 0.0), FREE),
        (v(2.0, 0.0, 0.0), FREE | PINNED),
        (v(3.0, 0.0, 0.0), ALIVE),
        (v(4.0, 0.0, 0.0), FREE),
        (v(5.0, 0.0, 0.0), FREE),
    ]);
    assert_eq!(t.closer(v(0.0, 0.0, 0.0), 5.0, -1, 4), 2);
    assert_eq!(t.closer(v(0.0, 0.0, 0.0), 5.0, 0, 4), 1);
}

#[test]
fn the_weakest_is_the_first_of_a_tie_and_never_oneself() {
    let t = team(&[
        (v(0.0, 0.0, 0.0), FREE),
        (v(1.0, 0.0, 0.0), FREE),
        (v(-1.0, 0.0, 0.0), FREE),
        (v(0.0, 0.0, 0.0), ALIVE),
    ]);
    let feet = v(0.0, 0.0, 0.0);
    assert_eq!(t.weakest(feet, 0, &[0.1, 0.5, 0.5, 0.0]), 1);
    assert_eq!(t.weakest(feet, 0, &[0.1, 0.5, 0.4, 0.0]), 2);
    assert_eq!(team(&[(feet, FREE)]).weakest(feet, 0, &[1.0]), -1);
}

#[test]
fn a_line_names_the_certain_the_far_and_the_close() {
    let line = Line {
        eye: v(0.0, 0.9, 0.0),
        at: v(10.0, 0.9, 0.0),
        clearance: 0.6,
        flies: 100.0,
        far_cone: 0.1,
        cone: 0.05,
    };
    let rows = [
        (v(0.0, 0.0, 0.0), FREE),
        (v(20.0, 0.0, 0.1), FREE),
        (v(5.0, 0.0, 2.0), FREE),
        (v(5.0, 0.0, 9.0), FREE),
        (v(5.0, 0.0, 0.1), FREE),
        (v(5.0, 0.0, 0.0), FREE),
    ];
    assert_eq!(team(&rows).on_line(&line, 0), [1, FAR, 2, CLOSE, 4, HIT]);
    // Behind the gun and touching it: only the hitboxes can say.
    assert_eq!(
        team(&[(v(-0.2, 0.0, 0.0), FREE)]).on_line(&line, -1),
        [0, CLOSE]
    );
}

#[test]
fn a_pickup_is_offered_when_near_affordable_and_not_a_humans() {
    let mut p = Picks::default();
    let at = vec![
        v(2.0, 0.0, 0.0),
        v(50.0, 0.0, 0.0),
        v(3.0, 0.0, 0.0),
        v(0.0, 0.0, 20.0),
        v(0.0, 0.0, -9.0),
        v(60.0, 0.0, 0.0),
    ];
    p.load(
        &[7, 8, 9, 10, 11, 12],
        at,
        &[0, 0, 500, 0, 0, 0],
        vec![v(0.0, 0.0, 18.0)],
    );
    let mut ask = Ask {
        feet: v(0.0, 0.0, 0.0),
        reach: 30.0,
        kept: 8,
        ignore: 11,
        ignore_at: v(f32::INFINITY, f32::INFINITY, f32::INFINITY),
        seat: 0.0,
        points: 100,
    };
    assert_eq!(p.candidates(&ask), [7, 8]);
    ask.points = 500;
    ask.ignore_at = v(0.0, 0.0, 0.0);
    assert_eq!(p.candidates(&ask), [8]);
}

#[test]
fn the_first_puddle_reaching_the_feet_is_the_one_to_leave() {
    let mut a = Areas::default();
    a.load(
        [v(9.0, 0.0, 0.0), v(1.0, 8.0, 0.0), v(0.0, 0.0, 0.0)].into_iter(),
        &[1.0, 1.0, 2.0],
    );
    assert_eq!(a.first(v(0.0, 0.0, 0.0)), 1);
    assert_eq!(a.first(v(-2.0, 0.0, 0.0)), 2);
    assert_eq!(a.first(v(-20.0, 0.0, 0.0)), -1);
}

#[test]
fn a_sentry_is_offered_the_nearest_first_and_a_tie_in_order() {
    let points = [
        v(5.0, 0.0, 0.0),
        v(3.0, 0.0, 0.0),
        v(0.0, 0.0, 3.0),
        v(0.5, 0.0, 0.0),
        v(9.0, 0.0, 0.0),
    ];
    assert_eq!(
        nearest_first(&points, v(0.0, 0.0, 0.0), 1.0, 8.0),
        [1, 2, 0]
    );
}

#[test]
fn water_is_as_deep_as_its_highest_wet_point() {
    let mut w = WaterBoxes::default();
    w.load(
        [
            (v(0.0, 0.0, 0.0), v(4.0, 1.2, 4.0)),
            (v(10.0, 0.0, 0.0), v(4.0, 0.5, 4.0)),
        ]
        .into_iter(),
    );
    let up = |at: Vec3, y: f32| at + v(0.0, y, 0.0);
    let deep = v(1.0, 0.0, 1.0);
    let shallow = v(11.0, 0.0, 1.0);
    assert_eq!(w.level(deep, up(deep, 1.6), 0.9), Level::Waist);
    assert_eq!(w.level(deep, up(deep, 1.0), 0.9), Level::Eyes);
    assert_eq!(w.level(shallow, up(shallow, 1.6), 0.9), Level::Feet);
    assert_eq!(
        w.level(v(7.0, 0.0, 0.0), v(7.0, 1.6, 0.0), 0.9),
        Level::None
    );
    assert_eq!(
        [w.depth(deep), w.depth(shallow), w.depth(v(7.0, 0.0, 0.0))],
        [2, 1, 0]
    );
    // A face counts as wet, as the engine has it.
    assert_eq!(w.depth(v(4.0, 0.0, 4.0)), 2);
}
