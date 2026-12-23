use gs_sim_math::Vec3;

use crate::{Area, Def, Event, Field, Fields, Kind, People, Person, Phase, Rules, Set};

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

/// Writes every number as one more than it was and lists the names.
struct Bump(Vec<&'static str>);

impl Fields for Bump {
    fn field(&mut self, name: &'static str, value: Field) {
        self.0.push(name);
        match value {
            Field::Int(v) => *v += 1,
            Field::Float(v) => *v += 1.0,
            _ => {}
        }
    }
}

#[test]
fn fields_open_the_state_both_ways() {
    for kind in [
        Kind::Capture,
        Kind::Bomb,
        Kind::Payload,
        Kind::Flag,
        Kind::Rescue,
        Kind::Holdout,
    ] {
        let def = Def {
            kind,
            ..Def::default()
        };
        let mut set = Set::new(Rules::default(), vec![def]);
        let o = &mut set.objectives[0];
        let (phase, owner) = (o.base.phase as i64, o.base.owner);
        let (mut first, mut again) = (Bump(Vec::new()), Bump(Vec::new()));
        o.fields(&mut first);
        assert_eq!((o.base.phase as i64, o.base.owner), (phase + 1, owner + 1));
        o.fields(&mut again);
        assert_eq!(first.0, again.0);
        assert_eq!(first.0[..4], ["phase", "owner_team", "tick", "locked"]);
    }
}
