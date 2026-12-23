use super::*;

const RULES: StepRules = StepRules {
    stiffness: 6.0,
    inertia: 900.0,
    damping: 1.4,
    collapse_lean: 0.28,
    tip_rate: 0.6,
    gravity: 20.0,
    gravity_scale: 0.8,
    fall_seconds: 2.0,
};
const LOADS: LoadRules = LoadRules {
    motion_gain: 0.5,
    run_speed: 7.0,
    load_gain: 1.0,
    reach: 1.8,
};
const TICK: f64 = 1.0 / 60.0;

/// Two platforms with a bridge resting on both.
fn field() -> (Vec<Slab>, Vec<Deck>) {
    let slab = |z: f32| Slab {
        centre: Vec3::new(0.0, 10.0, z),
        half: 5.0,
        footprint: Vec2::new(5.0, 5.0),
        ..Slab::default()
    };
    let bridge = Slab {
        footprint: Vec2::new(1.5, 5.0),
        lips: Vec2::new(5.0, 15.0),
        supports: Some([0, 1]),
        ..slab(10.0)
    };
    (
        vec![slab(0.0), slab(20.0), bridge],
        vec![Deck::default(); 3],
    )
}

#[test]
fn a_load_off_the_middle_tips_a_deck_that_way_until_it_falls_and_is_gone() {
    let (slabs, mut decks) = field();
    let mut marks = Vec::new();
    let mut seen = Vec::new();
    for _ in 0..1200 {
        clear_loads(&mut decks);
        add_load(
            &slabs,
            &mut decks,
            &LOADS,
            0,
            Vec3::new(4.0, 10.0, 0.0),
            900.0,
            7.0,
        );
        seen.extend(step(&slabs, &mut decks, &RULES, TICK, &mut marks));
        assert!(decks[0].lean.x > 0.0);
    }
    assert_eq!(
        seen,
        [
            Event::Leant(0),
            Event::Unsupported(2),
            Event::Gone(0),
            Event::Gone(2)
        ]
    );
    assert_eq!(decks[1].state, STANDING);
}

#[test]
fn a_bridge_shares_its_load_by_where_it_is() {
    let (slabs, mut decks) = field();
    add_load(
        &slabs,
        &mut decks,
        &LOADS,
        2,
        Vec3::new(0.0, 10.0, 7.5),
        100.0,
        0.0,
    );
    assert_eq!(
        [decks[0].mass, decks[1].mass, decks[2].mass],
        [75.0, 25.0, 100.0]
    );
    assert!(decks[0].torque.y > 0.0 && decks[1].torque.y < 0.0);
}

#[test]
fn a_prop_weighs_only_near_a_surface_it_is_over() {
    let (slabs, mut decks) = field();
    for at in [
        Vec3::new(2.0, 12.5, 0.0),
        Vec3::new(9.0, 10.5, 0.0),
        Vec3::new(2.0, 9.0, 0.0),
    ] {
        add_prop(&slabs, &mut decks, &LOADS, at, 40.0);
    }
    assert_eq!(decks, [Deck::default(); 3]);
    add_prop(&slabs, &mut decks, &LOADS, Vec3::new(2.0, 10.5, 0.0), 40.0);
    assert_eq!(decks[0].mass, 40.0);
}

#[test]
fn a_level_deck_is_drawn_level_and_a_lean_puts_that_edge_down() {
    let (slabs, mut decks) = field();
    assert_eq!(pose(&slabs[0], &decks[0]).rows, Xform::IDENTITY.rows);
    decks[0].lean.x = 0.2;
    let edge = pose(&slabs[0], &decks[0]).xform(Vec3::new(5.0, 0.0, 0.0));
    assert!(edge.y < 9.5);
}

#[test]
fn a_bot_walks_to_the_middle_and_uphill_of_a_lean() {
    let (slabs, mut decks) = field();
    let living = [Living {
        at: Vec3::new(4.0, 10.0, 0.0),
        side: 0,
    }];
    let bots = [Bot {
        row: 0,
        team: 0,
        deck: Some(0),
    }];
    let level = drive(&slabs, &decks, &living, &bots, 0.02, None)[0];
    assert_eq!((level.walk, level.flags), (Vec3::new(-4.0, 0.0, 0.0), 0));
    decks[0].lean.x = 0.15;
    decks[0].state = FALLING;
    let leant = drive(&slabs, &decks, &living, &bots, 0.02, None)[0];
    assert!(leant.walk.x < -5.9);
    assert_eq!(leant.flags, FLAG_WALK | FLAG_JUMP);
}

#[test]
fn the_showdown_goes_by_the_catwalks_to_the_nearest_enemy() {
    let corners = [Vec3::new(40.0, 0.0, 0.0), Vec3::new(-40.0, 0.0, 0.0)];
    let ring = Ring::new(Vec3::default(), 8.0, 35.0, 34.0, &corners);
    let living = [
        Living {
            at: Vec3::new(40.0, 0.0, 2.0),
            side: 0,
        },
        Living {
            at: Vec3::new(41.0, 0.0, 2.0),
            side: 0,
        },
        Living {
            at: Vec3::new(-40.0, 0.0, 0.0),
            side: 1,
        },
        Living {
            at: Vec3::new(0.0, 0.0, 0.5),
            side: 1,
        },
    ];
    let bots = [0, 2, 3].map(|row| Bot {
        row,
        team: living[row].side,
        deck: None,
    });
    let turns = drive(&[], &[], &living, &bots, 0.02, Some(&ring));
    assert_eq!(
        (turns[0].enemy, turns[0].goal),
        (Some(3), Vec3::new(34.0, 0.0, 0.0))
    );
    assert_eq!(turns[1].goal, Vec3::new(-34.0, 0.0, 0.0));
    assert_eq!(
        (turns[2].goal, turns[2].flags),
        (Vec3::new(3.0, 0.0, 0.5 - 0.5), FLAG_RING)
    );
}
