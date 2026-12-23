//! The script's order and numbers, one rule at a time.

use gs_sim_damage::{
    Damage, DamageType, Group, Immunity, Refused, Resolver, Rules, Side, Sides, Vitals, blast_at,
    side_of, splash_at,
};
use gs_sim_math::Vec3;

struct Two {
    immune: Immunity,
}

/// Entities 1 and 2 are team 1, 3 is team 2.
impl Sides for Two {
    fn team_of(&self, entity: i64) -> i64 {
        [0, 1, 1, 2]
            .get(usize::try_from(entity).unwrap_or(0))
            .copied()
            .unwrap_or(0)
    }
    fn immunity(&self, entity: i64) -> Option<&Immunity> {
        (entity == 3).then_some(&self.immune)
    }
}

fn sides() -> Two {
    Two {
        immune: Immunity::default(),
    }
}

fn resolver(rules: Rules) -> Resolver {
    Resolver {
        rules,
        types: vec![DamageType::default()],
        ..Resolver::default()
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn a_headshot_counts_four_times_and_is_critical() {
    let mut hit = Damage {
        group: Group::HEAD,
        ..Damage::new(1, 3, 25.0, Some(0))
    };
    resolver(Rules::default()).resolve(&sides(), &mut hit);
    assert!(near(hit.amount, 100.0) && hit.critical);
}

#[test]
fn a_team_mate_is_refused_unless_teams_are_ignored() {
    let mut hit = Damage::new(1, 2, 25.0, Some(0));
    resolver(Rules::default()).resolve(&sides(), &mut hit);
    assert_eq!(hit.refused, Some(Refused::FriendlyOff));
    let mut stomp = Damage {
        ignores_teams: true,
        ..Damage::new(1, 2, 25.0, Some(0))
    };
    resolver(Rules::default()).resolve(&sides(), &mut stomp);
    assert!(stomp.refused.is_none() && near(stomp.amount, 25.0));
}

#[test]
fn immunity_comes_before_everything_else() {
    let sides = Two {
        immune: Immunity {
            all: false,
            types: vec![0],
        },
    };
    let mut hit = Damage::new(1, 3, 25.0, Some(0));
    resolver(Rules::default()).resolve(&sides, &mut hit);
    assert_eq!(hit.refused, Some(Refused::Immune));
}

#[test]
fn falloff_runs_from_start_to_end_and_the_maximum_caps() {
    let kind = DamageType {
        falloff_start: 10.0,
        falloff_end: 20.0,
        falloff_floor: 0.5,
        ..DamageType::default()
    };
    assert!(
        near(kind.falloff(5.0), 1.0)
            && near(kind.falloff(15.0), 0.75)
            && near(kind.falloff(30.0), 0.5)
    );
    let mut hit = Damage::new(1, 3, 1000.0, Some(0));
    resolver(Rules {
        maximum: 400.0,
        ..Rules::default()
    })
    .resolve(&sides(), &mut hit);
    assert!(near(hit.amount, 400.0));
}

#[test]
fn armour_takes_its_share_and_the_rest_kills_once() {
    let mut body = Vitals {
        armour: 30.0,
        ..Vitals::default()
    };
    let kind = DamageType::default();
    let mut hit = Damage::new(1, 3, 100.0, Some(0));
    body.apply(&mut hit, Some(&kind));
    assert!(
        near(hit.armour_absorbed, 30.0) && near(hit.health_lost, 70.0) && near(body.health, 30.0)
    );
    let mut last = Damage::new(1, 3, 100.0, Some(0));
    body.apply(&mut last, Some(&kind));
    assert!(last.lethal && !body.alive && near(last.health_lost, 30.0));
    let mut late = Damage::new(1, 3, 100.0, Some(0));
    body.apply(&mut late, Some(&kind));
    assert_eq!(late.refused, Some(Refused::AlreadyDead));
}

#[test]
fn spawn_protection_ends_on_its_tick() {
    let mut body = Vitals {
        spawn_protection_ticks: 5,
        ..Vitals::default()
    };
    body.reset(10);
    assert!(body.is_protected(14) && !body.is_protected(15));
}

#[test]
fn a_reflection_goes_back_unresolved() {
    let resolver = resolver(Rules {
        friendly_fire: true,
        friendly_reflect: 0.5,
        ..Rules::default()
    });
    let hit = Damage {
        health_lost: 40.0,
        ..Damage::new(1, 2, 40.0, Some(0))
    };
    let back = resolver
        .reflection(&sides(), &hit)
        .expect("a team mate was hurt");
    assert!(
        back.victim == 1
            && back.attacker == 2
            && near(back.amount, 20.0)
            && back.reflected_from == 2
    );

    let landed = Damage {
        health_lost: back.amount,
        ..back
    };
    assert!(
        resolver.reflection(&sides(), &landed).is_none(),
        "a reflected hit is not reflected again"
    );
}

#[test]
fn splash_and_blast_fall_to_nothing_at_the_edge() {
    assert!(near(splash_at(100.0, 4.0, 1.0), 75.0) && near(splash_at(100.0, 4.0, 4.0), 0.0));
    assert!(near(blast_at(100.0, 4.0, 2.0), 50.0) && near(blast_at(100.0, 4.0, 9.0), 0.0));
}

#[test]
fn a_side_is_named_along_the_shot() {
    let ahead = Vec3::new(0.0, 0.0, -1.0);
    assert_eq!(
        side_of(Vec3::new(0.3, 0.0, 0.0), Vec3::default(), ahead, 0.2),
        Side::Right
    );
    assert_eq!(
        side_of(Vec3::new(0.0, 0.0, 0.0), Vec3::default(), ahead, 0.2),
        Side::Middle
    );
}
