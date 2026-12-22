use gs_sim_math::Vec3;

use crate::{Area, Def, Event, Kind, People, Person, Phase, Rules, Set};

fn person(key: i64, team: i64) -> Person {
    Person {
        key,
        at: Vec3::default(),
        team,
        value: 1,
        may_capture: true,
        may_block: true,
    }
}

#[test]
fn a_capture_that_wins_the_round_sweeps_the_set() {
    let def = Def {
        kind: Kind::Capture,
        area: Some(Area::default()),
        capture_ticks: 3,
        wins_round: true,
        ..Def::default()
    };
    let rules = Rules {
        live: true,
        ..Rules::default()
    };
    let mut set = Set::new(rules, vec![def]);
    let people = [person(7, 1)];
    let mut out: Vec<Event> = Vec::new();
    for tick in 0..4 {
        set.advance(tick, People(&people), &mut out);
    }
    assert_eq!(set.objectives[0].base.phase, Phase::Complete);
    let said: Vec<&str> = out.iter().map(|e| e.what).collect();
    assert!(said.ends_with(&["completed", "round_met", "all_captured"]));
}
