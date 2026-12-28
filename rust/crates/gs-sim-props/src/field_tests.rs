use super::*;

fn barrel() -> Def {
    Def {
        mass: 40.0,
        health: 30.0,
        explode: Some(Explode {
            damage: 150.0,
            radius: 6.0,
            force: 12.0,
        }),
        half: Vec3::new(0.3, 0.45, 0.3),
        ..Def::default()
    }
}

fn at(x: f32) -> Motion {
    Motion {
        at: Vec3::new(x, 0.45, 0.0),
        asleep: true,
        ..Motion::default()
    }
}

fn tick(field: &mut Field, motions: &[Motion], people: &[Person], wind: Vec3) -> Vec<Order> {
    field.step(0.1, motions, people, wind, |_, _| true);
    field.drain_orders().collect()
}

fn walker(feet: Vec3, speed: f32) -> Person {
    Person {
        feet,
        velocity: Vec3::new(speed, 0.0, 0.0),
        radius: 0.4,
        height: 1.8,
    }
}

#[test]
fn a_shot_barrel_burns_then_blows_up_for_who_shot_it() {
    let mut field = Field::default();
    let id = field.add(barrel());
    tick(&mut field, &[at(0.0)], &[], Vec3::default());
    let way = Vec3::new(1.0, 0.0, 0.0);
    assert!(field.shot(id, Vec3::new(-0.3, 0.6, 0.0), way, 15.0, 7));
    let Some(Order::Push { impulse, .. }) = field.drain_orders().next() else {
        panic!("a push");
    };
    assert!((f64::from(impulse.x) - 60.0).abs() < 1e-4);
    assert_eq!(
        field.drain_events().next().map(|e| e.what),
        Some(What::Ignited)
    );
    for _ in 0..60 {
        tick(&mut field, &[at(0.0)], &[], Vec3::default());
    }
    let end = field.drain_events().next().expect("an end");
    assert_eq!((end.what, end.by), (What::Exploded, 7));
    assert!(field.is_gone(id) && !field.shot(id, Vec3::default(), way, 15.0, 7));
    field.reset();
    assert!(!field.is_gone(id) && field.health(id) == 30.0);
}

#[test]
fn a_blast_sets_the_next_barrel_off_a_moment_later() {
    let mut field = Field::default();
    let near = field.add(barrel());
    let far = field.add(barrel());
    let motions = [at(2.0), at(9.0)];
    tick(&mut field, &motions, &[], Vec3::default());
    let blast = barrel().explode.expect("explosive");
    let mut found = Vec::new();
    field.in_reach(Vec3::default(), blast.radius, &mut found);
    assert_eq!(found, [near]);
    field.blast(near, Vec3::default(), blast, 3);
    assert!(!field.has_events());
    for _ in 0..4 {
        tick(&mut field, &motions, &[], Vec3::default());
    }
    let end = field.drain_events().next().expect("an end");
    assert_eq!((end.what, end.id, end.by), (What::Exploded, near, 3));
    assert!(!field.is_gone(far));
}

#[test]
fn a_frozen_prop_is_let_go_by_damage_only() {
    let mut field = Field::default();
    let id = field.add(Def {
        frozen: true,
        ..barrel()
    });
    let push = [walker(Vec3::new(-0.7, 0.0, 0.0), 3.0)];
    assert!(tick(&mut field, &[at(0.0)], &push, Vec3::new(60.0, 0.0, 0.0)).is_empty());
    field.shot(id, Vec3::default(), Vec3::new(1.0, 0.0, 0.0), 1.0, 0);
    assert_eq!(field.drain_orders().next(), Some(Order::Thaw(id)));
}

#[test]
fn walking_against_it_pushes_and_standing_on_it_does_not() {
    let mut field = Field::default();
    field.add(barrel());
    let pushed = |orders: Vec<Order>| orders.iter().any(|o| matches!(o, Order::Push { .. }));
    let calm = Vec3::default();
    let beside = walker(Vec3::new(-0.7, 0.0, 0.0), 3.0);
    let on_top = walker(Vec3::new(-0.1, 0.9, 0.0), 3.0);
    let still = walker(Vec3::new(-0.7, 0.0, 0.0), 0.0);
    assert!(pushed(tick(
        &mut field,
        &[at(0.0)],
        &[on_top, beside],
        calm
    )));
    assert!(!pushed(tick(&mut field, &[at(0.0)], &[on_top], calm)));
    assert!(!pushed(tick(&mut field, &[at(0.0)], &[still], calm)));
}

#[test]
fn wind_takes_the_light_one_in_the_open() {
    let mut field = Field::default();
    let light = field.add(Def {
        mass: 2.0,
        ..Def::default()
    });
    field.add(barrel());
    let indoors = field.add(Def {
        mass: 2.0,
        ..Def::default()
    });
    let motions = [at(0.0), at(5.0), at(10.0)];
    let wind = Vec3::new(15.0, 0.0, 0.0);
    field.step(0.1, &motions, &[], wind, |id, _| id != indoors);
    let pushed: Vec<usize> = field
        .drain_orders()
        .filter_map(|o| match o {
            Order::Push { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(pushed, [light]);
}

#[test]
fn a_hard_landing_breaks_a_crate_and_wakes_what_leaned_on_it() {
    let mut field = Field::default();
    let id = field.add(Def {
        health: 20.0,
        ..Def::default()
    });
    let other = field.add(Def::default());
    let mut falling = at(0.0);
    falling.asleep = false;
    falling.velocity = Vec3::new(0.0, -14.0, 0.0);
    tick(&mut field, &[falling, at(0.7)], &[], Vec3::default());
    falling.velocity = Vec3::default();
    let orders = tick(&mut field, &[falling, at(0.7)], &[], Vec3::default());
    assert_eq!(orders, [Order::Hide(id), Order::Wake(other)]);
    assert_eq!(
        field.drain_events().next().map(|e| e.what),
        Some(What::Broke)
    );
}

#[test]
fn still_props_sleep_and_the_budget_takes_the_slowest() {
    let mut field = Field::default();
    let moving = |speed: f32| Motion {
        velocity: Vec3::new(speed, 0.0, 0.0),
        asleep: false,
        ..at(speed * 10.0)
    };
    let slow = field.add(Def::default());
    field.add(Def::default());
    field.rules.awake_max = 1;
    let motions = [moving(0.3), moving(5.0)];
    // Not at the top of a flight: only after it has been slow for a while.
    for _ in 0..2 {
        assert!(tick(&mut field, &motions, &[], Vec3::default()).is_empty());
    }
    assert_eq!(
        tick(&mut field, &motions, &[], Vec3::default()),
        [Order::Sleep(slow)]
    );
    field.rules.awake_max = 0;
    let still = [moving(0.0), moving(5.0)];
    let slept = (0..6)
        .any(|_| tick(&mut field, &still, &[], Vec3::default()).contains(&Order::Sleep(slow)));
    assert!(slept);
}

#[test]
fn a_prop_out_of_the_map_is_lost() {
    let mut field = Field::default();
    let id = field.add(barrel());
    let mut out = at(0.0);
    out.at.y = -2000.0;
    assert_eq!(
        tick(&mut field, &[out], &[], Vec3::default()),
        [Order::Hide(id)]
    );
    assert_eq!(
        field.drain_events().next().map(|e| e.what),
        Some(What::Lost)
    );
}

#[test]
fn a_long_prop_is_pushed_at_its_ends_and_only_where_it_is() {
    let mut field = Field::default();
    let couch = Def {
        half: Vec3::new(1.2, 0.45, 0.4),
        ..barrel()
    };
    field.add(couch);
    // Against its end, and beside its long side.
    let end = walker(Vec3::new(-1.6, 0.0, 0.0), 2.0);
    let beside = walker(Vec3::new(0.0, 0.0, 1.5), 2.0);
    assert_eq!(
        tick(&mut field, &[at(0.0)], &[end], Vec3::default()).len(),
        1
    );
    assert!(tick(&mut field, &[at(0.0)], &[beside], Vec3::default()).is_empty());
    // Turned a quarter, its end is no longer there.
    let turned = Motion {
        axes: [
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        ],
        ..at(0.0)
    };
    assert!(tick(&mut field, &[turned], &[end], Vec3::default()).is_empty());
}

/// A tick of a resting prop that the wind cannot move: the engine wakes it when it is pushed, and friction holds it.
fn rest(field: &mut Field, asleep: &mut bool, wind: f32) {
    let motion = Motion {
        asleep: *asleep,
        ..at(0.0)
    };
    for order in tick(field, &[motion], &[], Vec3::new(wind, 0.0, 0.0)) {
        match order {
            Order::Push { .. } | Order::Wake(_) => *asleep = false,
            Order::Sleep(_) => *asleep = true,
            _ => {}
        }
    }
}

#[test]
fn a_storm_lets_a_prop_it_cannot_move_sleep() {
    let mut field = Field::default();
    field.add(barrel());
    field.rules.wind_wake = 0.5;
    let mut asleep = false;
    for _ in 0..30 {
        rest(&mut field, &mut asleep, 30.0);
    }
    assert!(asleep);
    for _ in 0..30 {
        rest(&mut field, &mut asleep, 30.0);
        assert!(asleep);
    }
    rest(&mut field, &mut asleep, 60.0);
    assert!(!asleep, "a stronger gust wakes it");
}

#[test]
fn wind_never_throws_a_prop_faster_than_it_blows() {
    let mut field = Field::default();
    let feather = Def {
        mass: 0.1,
        ..barrel()
    };
    field.add(feather);
    let mut motion = at(0.0);
    for _ in 0..50 {
        for order in tick(&mut field, &[motion], &[], Vec3::new(60.0, 0.0, 0.0)) {
            if let Order::Push { impulse, .. } = order {
                motion.velocity = motion.velocity + impulse.scale(1.0 / 0.1);
                motion.asleep = false;
            }
        }
        assert!((0.0..=60.1).contains(&motion.velocity.x));
    }
    assert!(motion.velocity.x > 40.0);
}

#[test]
fn two_who_push_the_same_way_push_no_faster_than_one() {
    let speed = |people: &[Person]| {
        let mut field = Field::default();
        field.add(barrel());
        let mut sum = 0.0;
        for order in tick(&mut field, &[at(0.0)], people, Vec3::default()) {
            if let Order::Push { impulse, .. } = order {
                sum += impulse.x;
            }
        }
        sum
    };
    let who = walker(Vec3::new(-0.6, -0.5, 0.0), 3.0);
    let one = speed(&[who]);
    assert!(one > 0.0);
    assert!((speed(&[who, who, who]) - one).abs() < 1e-3);
}

#[test]
fn what_is_not_a_number_moves_nothing() {
    let mut field = Field::default();
    field.add(barrel());
    let good = at(3.0);
    tick(&mut field, &[good], &[], Vec3::default());
    let nan = Vec3::new(f32::NAN, 0.0, 0.0);
    field.push(0, nan, Vec3::default());
    assert!(!field.shot(0, nan, Vec3::new(1.0, 0.0, 0.0), 5.0, 1));
    assert!(!field.shot(0, good.at, Vec3::new(1.0, 0.0, 0.0), f64::NAN, 1));
    let blast = Explode {
        radius: 5.0,
        force: 5.0,
        damage: 500.0,
    };
    field.blast(0, nan, blast, 1);
    let lost = walker(nan, 3.0);
    assert!(tick(&mut field, &[good], &[lost], nan).is_empty());
    // A body the engine lost is told of where it last was.
    let gone = Motion {
        velocity: nan,
        at: nan,
        ..good
    };
    tick(&mut field, &[gone], &[], Vec3::default());
    let event = field.drain_events().next().expect("it is lost");
    assert_eq!((event.what, event.at.x), (What::Lost, 3.0));
}
