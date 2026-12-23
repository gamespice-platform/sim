use super::*;

fn rules() -> Rules {
    Rules {
        base_radius: 4.0,
        radius_exponent: 0.5,
        base_speed_scale: 1.0,
        speed_exponent: 0.44,
        min_speed_scale: 0.22,
        decay_per_second: 0.002,
        decay_floor: 200.0,
        friction: 100000.0,
        boost_multiplier: 1.0,
        dead_reach: 7.0,
        full_speed_reach: 105.0,
        max_reach: 1200.0,
        ..Rules::default()
    }
}

fn place() -> Place {
    let bounds = Bounds::new(V2::new(-500.0, -500.0), V2::new(1000.0, 1000.0));
    Place {
        arena: bounds,
        body: Some(bounds),
        rocks: Vec::new(),
        delta: 1.0 / 30.0,
        tick: 10,
    }
}

fn piece(id: i64, x: f32, y: f32, mass: f64) -> Piece {
    Piece {
        id,
        at: V2::new(x, y),
        mass,
        radius: rules().radius_for(mass),
        active: true,
        ..Piece::default()
    }
}

fn east() -> Order {
    Order {
        aim: V2::RIGHT,
        reach: 400.0,
        boost: false,
        max_speed: 415.0,
    }
}

#[test]
fn bigger_is_slower_and_stops_dead() {
    let (mut small, mut big) = ([piece(1, 0.0, 0.0, 20.0)], [piece(1, 0.0, 0.0, 200.0)]);
    roam(&place(), &rules(), &east(), &mut small);
    roam(&place(), &rules(), &east(), &mut big);
    assert!(small[0].at.x > big[0].at.x && big[0].at.x > 0.0);
    assert_eq!(small[0].facing, 0.0);
    let still = Order {
        reach: 0.0,
        ..east()
    };
    roam(&place(), &rules(), &still, &mut small);
    assert_eq!(small[0].velocity, V2::ZERO);
}

#[test]
fn walls_rocks_and_admin_bits() {
    let mut at_wall = [piece(1, 495.0, 0.0, 100.0)];
    roam(&place(), &rules(), &east(), &mut at_wall);
    assert_eq!(at_wall[0].at.x, 460.0);
    assert_eq!(at_wall[0].velocity.x, 0.0);

    let mut rocky = place();
    rocky.rocks.push((V2::new(60.0, 0.0), 30.0));
    let mut blocked = [piece(1, 0.0, 0.0, 100.0)];
    roam(&rocky, &rules(), &east(), &mut blocked);
    assert_eq!(blocked[0].at.x, -10.0);
    let mut ghost = [piece(1, 0.0, 0.0, 100.0)];
    ghost[0].admin = NOCLIP;
    roam(&rocky, &rules(), &east(), &mut ghost);
    assert!(ghost[0].at.x > 0.0);

    let mut frozen = [piece(1, 0.0, 0.0, 100.0)];
    frozen[0].admin = FREEZE;
    roam(&place(), &rules(), &east(), &mut frozen);
    assert_eq!(frozen[0].at, V2::ZERO);
    assert_eq!(admin_speed(6 << 2), 3.0);
    assert_eq!(admin_speed(7 << 2), 1.0);
    assert_eq!(admin_speed(0), 1.0);
}

#[test]
fn pieces_part_until_they_may_merge() {
    let still = Order::default();
    let mut two = [piece(1, 0.0, 0.0, 100.0), piece(2, 0.0, 0.0, 100.0)];
    two[1].merge_tick = 99;
    roam(&place(), &rules(), &still, &mut two);
    assert!(two[0].at.minus(two[1].at).length() > 1.0);
    let mut ready = [piece(1, 0.0, 0.0, 100.0), piece(2, 5.0, 0.0, 100.0)];
    roam(&place(), &rules(), &still, &mut ready);
    assert_eq!(ready[1].at.x, 5.0);
}

#[test]
fn who_eats_whom() {
    let diner = |id: i64, x: f32, mass: f64| Diner {
        id,
        owner: id,
        at: V2::new(x, 0.0),
        radius: rules().radius_for(mass),
        mass,
        protected: false,
        ratio: 1.25,
    };
    let mut all = [
        diner(1, 0.0, 100.0),
        diner(2, 10.0, 90.0),
        diner(3, 20.0, 150.0),
    ];
    assert_eq!(first_hunter(&all, 0.9), Some(2));
    all[2].protected = true;
    assert_eq!(first_hunter(&all, 0.9), None);
    all[1].mass = 80.0;
    assert_eq!(first_hunter(&all, 0.9), Some(0));
    all[1].owner = 1;
    assert_eq!(first_hunter(&all, 0.9), None);
}

#[test]
fn the_rider_sits_on_the_biggest() {
    assert_eq!(rider(&[]), None);
    assert_eq!(rider(&[(4, 10.0), (2, 30.0), (3, 20.0)]), Some(1));
    assert_eq!(rider(&[(4, 30.0), (2, 30.0)]), Some(1));
}
