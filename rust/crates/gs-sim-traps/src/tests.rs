use super::*;

const FLAT: Xform = Xform::IDENTITY;

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

fn at(origin: Vec3) -> Xform {
    Xform { origin, ..FLAT }
}

fn body(feet: Vec3) -> Body {
    Body {
        feet,
        crouched: false,
    }
}

fn part(rest: Xform, size: Vec3) -> Part {
    Part {
        rest,
        size,
        spin: 0.0,
        turn: None,
        shift: ZERO,
        push: ZERO,
        lethal: true,
        switched: false,
    }
}

const TIMING: Timing = Timing {
    delay: 0.5,
    out: 0.5,
    hold: 1.0,
    back: 0.5,
};

/// Spikes under the floor at the origin that rise two metres.
fn spikes() -> Course {
    let mut course = Course::default();
    course.traps.push(Trap {
        timing: TIMING,
        zone: (v(-2.0, -1.0, -2.0), v(4.0, 4.0, 4.0)),
        parts: vec![Part {
            shift: v(0.0, 2.0, 0.0),
            ..part(at(v(0.0, -2.0, 0.0)), v(2.0, 1.0, 2.0))
        }],
    });
    course
}

fn presses(fired: &[i32]) -> Presses<'_> {
    Presses { fired, rate: 10 }
}

#[test]
fn a_timeline_goes_out_holds_and_comes_home() {
    assert_eq!(TIMING.extension(-1.0), 0.0);
    assert_eq!(TIMING.extension(0.5), 0.0);
    assert_eq!(TIMING.extension(0.75), 0.5);
    assert_eq!(TIMING.extension(1.5), 1.0);
    assert_eq!(TIMING.extension(2.25), 0.5);
    assert_eq!(TIMING.extension(2.5), 0.0);
    assert_eq!(TIMING.duration(), 2.5);
    let stays = Timing {
        hold: -1.0,
        ..TIMING
    };
    assert_eq!(stays.extension(900.0), 1.0);
    assert_eq!(stays.duration(), f64::INFINITY);
    assert_eq!(stays.running(900.0), 899.5);
}

#[test]
fn only_a_pressed_trap_kills_and_credits() {
    let course = spikes();
    let bodies = [body(ZERO), body(v(9.0, 0.0, 0.0))];
    let nothing = Verdict {
        lethal: NOTHING,
        reach: NOTHING,
    };
    assert_eq!(course.watch(&bodies, 10, presses(&[-1])), [nothing; 2]);
    let hit = Verdict {
        lethal: 0,
        reach: 0,
    };
    assert_eq!(course.watch(&bodies, 10, presses(&[0])), [hit, nothing]);
    // In its delay it credits and does not kill; home again it does neither.
    let told = Verdict {
        lethal: NOTHING,
        reach: 0,
    };
    assert_eq!(course.watch(&bodies[..1], 3, presses(&[0])), [told]);
    assert_eq!(course.watch(&bodies[..1], 25, presses(&[0])), [nothing]);
    // A press list shorter than the course is a trap nobody pressed.
    assert_eq!(course.watch(&bodies[..1], 10, presses(&[])), [nothing]);
}

#[test]
fn a_pit_kills_after_the_traps_were_asked() {
    let mut course = spikes();
    course.add_kill(&FLAT, v(20.0, 1.0, 20.0));
    let bodies = [body(ZERO), body(v(9.0, 0.0, 0.0)), body(v(9.0, 0.6, 0.0))];
    let lethal: Vec<i32> = course
        .watch(&bodies, 10, presses(&[0]))
        .iter()
        .map(|v| v.lethal)
        .collect();
    assert_eq!(lethal, [0, KILLED_BY_COURSE, NOTHING]);
}

#[test]
fn a_switched_part_waits_for_half() {
    let mut course = spikes();
    course.traps[0].parts = vec![Part {
        switched: true,
        ..part(FLAT, v(2.0, 2.0, 2.0))
    }];
    let kills = |tick| course.watch(&[body(ZERO)], tick, presses(&[0]))[0].lethal;
    assert_eq!(kills(7), NOTHING);
    assert_eq!(kills(8), 0);
}

#[test]
fn a_push_is_one_tick_of_its_speed() {
    let mut course = spikes();
    course.traps[0].parts = vec![Part {
        push: v(5.0, 0.0, 0.0),
        lethal: false,
        ..part(FLAT, v(2.0, 2.0, 2.0))
    }];
    let blown = |feet| course.push(body(feet), 10, presses(&[0]));
    assert_eq!(blown(ZERO), v(0.5, 0.0, 0.0));
    assert_eq!(blown(v(3.0, 0.0, 0.0)), ZERO);
    assert_eq!(course.push(body(ZERO), 10, presses(&[-1])), ZERO);
}

#[test]
fn a_carry_follows_the_part_and_the_mover() {
    let mut course = spikes();
    let lifted = course.carry_part(0, 0, ZERO, 7, presses(&[0]));
    assert!(lifted.y > 0.0 && lifted.x == 0.0);
    assert_eq!(course.carry_part(0, 0, ZERO, 12, presses(&[0])), ZERO);
    assert_eq!(course.carry_part(0, 4, ZERO, 7, presses(&[0])), ZERO);
    course.movers.push(Mover::Slide {
        yaw: FLAT,
        from: ZERO,
        to: v(4.0, 0.0, 0.0),
        period: 2.0,
        phase: 0.0,
    });
    course.movers.push(Mover::Turntable {
        yaw: FLAT,
        at: ZERO,
        speed: 90.0,
        phase: 0.0,
    });
    assert_eq!(course.movers[0].frame(1.0).origin, v(4.0, 0.0, 0.0));
    assert!(course.carry_mover(0, ZERO, 5, 10).x > 0.0);
    let round = course.carry_mover(1, v(1.0, 0.0, 0.0), 0, 1);
    assert!((round - v(-1.0, 0.0, -1.0)).length() < 1e-5);
    assert_eq!(course.carry_mover(2, ZERO, 5, 10), ZERO);
}

#[test]
fn progress_counts_height_double_and_keeps_the_first_of_two() {
    let mut course = Course::default();
    assert_eq!(course.progress(ZERO), NOTHING);
    course.route = vec![v(0.0, 3.0, 0.0), v(5.0, 0.0, 0.0), v(-5.0, 0.0, 0.0)];
    assert_eq!(course.progress(ZERO), 1);
    assert_eq!(course.progress(v(0.0, 2.0, 0.0)), 0);
}
