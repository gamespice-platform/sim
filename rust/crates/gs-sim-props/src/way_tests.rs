use super::*;
use crate::field::Motion;
use crate::rules::Def;

fn crates(health: f64, mass: f64, half: f32, xs: &[f32]) -> (Field, Ways) {
    let mut field = Field::default();
    for &x in xs {
        let id = field.add(Def {
            mass,
            health,
            half: Vec3::new(half, half, half),
            ..Def::default()
        });
        let at = Vec3::new(x, half, 0.0);
        field.seen(
            id,
            Motion {
                at,
                ..Motion::default()
            },
        );
    }
    let mut ways = Ways::default();
    ways.read(&field);
    (field, ways)
}

fn zombie(x: f32, speed: f32) -> Person {
    Person {
        feet: Vec3::new(x, 0.0, 0.0),
        velocity: Vec3::new(speed, 0.0, 0.0),
        radius: 0.32,
        height: 1.75,
    }
}

#[test]
fn a_zombie_stopped_by_a_crate_is_barred_by_the_near_one() {
    let (field, ways) = crates(50.0, 60.0, 0.5, &[3.0, 1.0, 1.4]);
    let bar = ways.barred(&field, &zombie(0.1, 2.0), Vec3::default());
    assert_eq!(bar.map(|b| b.id), Some(1));
    let still = Vec3::default();
    let going = Vec3::new(1.5, 0.0, 0.0);
    assert_eq!(ways.barred(&field, &zombie(0.1, 2.0), going), None);
    assert_eq!(ways.barred(&field, &zombie(0.1, -2.0), still), None);
    assert_eq!(ways.barred(&field, &zombie(0.1, 0.0), still), None);
    assert_eq!(ways.barred(&field, &zombie(-1.0, 2.0), still), None);
}

#[test]
fn a_low_prop_and_one_nobody_can_shift_do_not_bar() {
    let stop = Vec3::default();
    let (field, ways) = crates(50.0, 5.0, 0.2, &[0.6]);
    assert_eq!(ways.barred(&field, &zombie(0.0, 2.0), stop), None);
    assert!(ways.touching(&field, Vec3::default(), 0.32, 1.75).is_some());
    let (field, ways) = crates(0.0, 4000.0, 0.5, &[0.9]);
    assert_eq!(ways.barred(&field, &zombie(0.0, 2.0), stop), None);
    let (field, ways) = crates(0.0, 60.0, 0.5, &[0.9]);
    assert!(ways.barred(&field, &zombie(0.0, 2.0), stop).is_some());
}

#[test]
fn a_prop_that_is_gone_bars_nobody() {
    let (mut field, mut ways) = crates(50.0, 60.0, 0.5, &[0.9]);
    field.hurt(0, 60.0, 0);
    ways.read(&field);
    assert!(ways.is_empty());
    assert_eq!(
        ways.barred(&field, &zombie(0.0, 2.0), Vec3::default()),
        None
    );
}

#[test]
fn a_siege_goes_blow_after_blow_until_the_prop_is_out_of_the_way() {
    let bar = Some(Bar {
        id: 0,
        at: Vec3::default(),
        toward: Vec3::new(1.0, 0.0, 0.0),
    });
    let mut siege = Siege::default();
    let mut blows = 0;
    // It halts while it tears, so nothing bars it then: only the tick after a blow asks again.
    for _ in 0..200 {
        let asked = if siege.on().is_some() { None } else { bar };
        blows += i32::from(siege.tick(0.01, asked, true));
    }
    assert_eq!(blows, 3);
    assert!(!siege.tick(0.01, None, false) && siege.on().is_none());
    assert!(!siege.tick(0.01, bar, true), "it has to be stopped again");
}

#[test]
fn a_siege_gives_up_on_a_prop_that_never_breaks() {
    let bar = Some(Bar {
        id: 0,
        at: Vec3::default(),
        toward: Vec3::new(1.0, 0.0, 0.0),
    });
    let mut siege = Siege::default();
    // How many of the tenths of a second against it were spent tearing.
    let stand = |siege: &mut Siege, seconds: i32| {
        (0..seconds * 10)
            .filter(|_| {
                let asked = if siege.on().is_some() { None } else { bar };
                siege.tick(0.1, asked, true);
                siege.on().is_some()
            })
            .count()
    };
    let first = stand(&mut siege, 60);
    assert!(first > 400, "it is at it all the while: {first}");
    stand(&mut siege, 120);
    assert_eq!(stand(&mut siege, 60), 0, "it gave up, and stays so");
    // A hop beside it is no fresh start: only a few more blows.
    for _ in 0..10 {
        siege.tick(0.1, None, false);
    }
    assert!(stand(&mut siege, 60) < 60);
    // Half a minute away is.
    for _ in 0..350 {
        siege.tick(0.1, None, false);
    }
    assert!(!siege.remembers());
    assert_eq!(stand(&mut siege, 60), first);
}
