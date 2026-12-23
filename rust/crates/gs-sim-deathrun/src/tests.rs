use super::*;
use gs_sim_math::Vec3;
use gs_sim_traps::{Presses, Timing};

const RULES: Rules = Rules {
    tick: 100,
    tick_rate: 64,
    run_speed: 6.4,
    gravity: 20.0,
    jump_height: 1.25,
    air_accelerate: 10.0,
};

fn point(z: f32, jump: bool) -> Point {
    Point {
        at: Vec3::new(0.0, 0.0, z),
        reach: 1.0,
        walk: false,
        crouch: false,
        jump,
    }
}

fn runner(z: f32, speed: f32, grounded: bool) -> Runner {
    Runner {
        id: 7,
        at: Vec3::new(0.0, 0.0, z),
        velocity: Vec3::new(0.0, 0.0, -speed),
        grounded,
        goal: 0,
    }
}

fn bots(route: &[Point]) -> Bots {
    let mut bots = Bots::default();
    bots.route = route.to_vec();
    bots
}

#[test]
fn no_route_steers_nobody() {
    let step = bots(&[]).steer(&runner(0.0, 0.0, true), &RULES, &mut |_| true);
    assert_eq!(step, None);
}

#[test]
fn a_reached_point_gives_way_to_the_next() {
    let mut bots = bots(&[point(-10.0, false), point(-20.0, false)]);
    let far = bots
        .steer(&runner(0.0, 6.0, true), &RULES, &mut |_| true)
        .unwrap();
    assert_eq!((far.goal, far.forward, far.yaw), (0, 1.0, 0.0));
    let near = bots
        .steer(&runner(-9.5, 6.0, true), &RULES, &mut |_| true)
        .unwrap();
    assert_eq!(near.goal, 1);
}

#[test]
fn a_jump_is_taken_at_the_edge_and_not_before() {
    let asks = |landing: f32, floor_to: f32| {
        bots(&[point(landing, true)])
            .steer(&runner(0.0, 6.0, true), &RULES, &mut |at| at.z > floor_to)
            .unwrap()
            .take_off
    };
    assert!(asks(-5.0, -0.2), "at the edge, at any speed");
    assert!(!asks(-4.0, -3.0), "floor ahead");
    // No floor under either gap probe. At 6 m/s a jump covers 4.24 m, and 0.3 m may be missing.
    assert!(asks(-4.0, -0.5), "a gap it can clear");
    assert!(!asks(-5.0, -0.5), "a gap too wide for its speed");
}

#[test]
fn a_landing_is_not_reached_in_the_air_or_from_below() {
    let mut bots = bots(&[point(-0.5, true), point(-5.0, true)]);
    let air = bots
        .steer(&runner(0.0, 0.0, false), &RULES, &mut |_| true)
        .unwrap();
    assert_eq!(air.goal, 0);
    let mut low = runner(0.0, 0.0, true);
    low.at.y = -1.0;
    assert_eq!(
        bots.steer(&low, &RULES, &mut |_| true).unwrap().goal,
        0,
        "below the landing"
    );
    let on = bots
        .steer(&runner(0.0, 0.0, true), &RULES, &mut |_| true)
        .unwrap();
    assert_eq!(on.goal, 1);
}

#[test]
fn between_two_jumps_a_bot_brakes_then_steps_back() {
    let mut bots = bots(&[point(0.0, true), point(-5.0, true)]);
    let mut landed = runner(-0.6, 5.0, true);
    bots.steer(&landed, &RULES, &mut |_| true);
    landed.goal = 1;
    let brake = bots.steer(&landed, &RULES, &mut |_| true).unwrap();
    assert_eq!(brake.forward, -1.0);
    landed.velocity = Vec3::default();
    let back = bots.steer(&landed, &RULES, &mut |_| true).unwrap();
    assert!(back.walk && back.forward == 1.0 && back.yaw.abs() > 179.0);
    bots.forget(7);
    let free = bots.steer(&landed, &RULES, &mut |_| true).unwrap();
    assert!(!free.walk);
}

#[test]
fn a_bot_that_gets_nowhere_jumps_after_a_second() {
    let mut bots = bots(&[point(-10.0, false)]);
    let still = runner(0.0, 0.0, true);
    let mut at = |tick: i64| {
        let rules = Rules { tick, ..RULES };
        bots.steer(&still, &rules, &mut |_| true).unwrap().unstick
    };
    assert_eq!([at(0), at(63), at(64), at(65)], [false, false, true, false]);
}

#[test]
fn a_jump_that_carries_past_its_landing_is_braked() {
    let mut bots = bots(&[point(-2.0, true)]);
    let mut flying = runner(0.0, 6.0, false);
    flying.velocity.y = 7.0;
    let step = bots.steer(&flying, &RULES, &mut |_| true).unwrap();
    assert!(step.forward < 0.0 && step.forward >= -1.0);
}

#[test]
fn a_button_that_cannot_be_reached_in_time_loses() {
    let button = |trap: i32, z: f32, along: i32, arrive: f64| Button {
        trap,
        centre: Vec3::new(0.0, 0.0, z),
        from_z: z,
        along,
        arrive,
    };
    let runners = [(Vec3::new(0.0, 0.0, 0.0), 3)];
    let near_late = button(0, -5.0, 4, 20.0);
    let far = button(1, -40.0, 6, 5.0);
    let passed = button(2, 1.0, 2, 0.0);
    assert_eq!(choose_button(&[near_late, far, passed], &runners, 6.4), 1);
    assert_eq!(choose_button(&[passed], &runners, 6.4), -1);
    assert_eq!(
        choose_button(&[button(3, 9.0, -1, 0.0)], &runners, 6.4),
        -1,
        "behind on a course without a route"
    );
}

#[test]
fn a_trap_at_rest_is_posed_once() {
    let timing = Timing {
        delay: 0.5,
        out: 0.25,
        hold: 1.0,
        back: 0.25,
    };
    let mut pose = TrapPose::new(2.0, 0.0, 0.5);
    let mut at = |seconds: f64, fired: i32| {
        let presses = Presses {
            fired: &[fired],
            rate: 64,
        };
        pose.at(0, &timing, seconds, presses)
    };
    let rest = at(0.0, -1).unwrap();
    assert!(rest.ready && !rest.lit && rest.extension == 0.0);
    assert_eq!(at(0.5, -1), None);
    let told = at(1.05, 64).unwrap();
    assert!(told.lit && !told.ready);
    assert!(!at(1.15, 64).unwrap().lit);
    assert_eq!(at(2.0, 64).unwrap().extension, 1.0);
    assert!(at(9.0, 64).is_some(), "home again");
    assert_eq!(at(10.0, 64), None);
}
