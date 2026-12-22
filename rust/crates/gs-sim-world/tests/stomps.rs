//! A landing on a head, as `GSStomp` resolves it.

use gs_sim_damage::DamageType;
use gs_sim_players::state::{ALIVE, HEALTH, States, TEAM};
use gs_sim_unlag::Rings;
use gs_sim_weapon::bullet::{V3, WorldHit};
use gs_sim_world::{Field, History, Hull, Site, StompRules, Target, Walls, World};

struct Ground(Vec<Vec<f64>>);

impl Site for Ground {
    fn cols(&self, slot: usize) -> Option<&[f64]> {
        self.0.get(slot).map(Vec::as_slice)
    }
}

struct Open;

impl Walls for Open {
    fn ray(&mut self, _: V3, _: V3, _: f64) -> Option<WorldHit> {
        None
    }
}

/// Health left to player 9 after player 7 lands on them with `damage` in the rules.
fn landed(damage: f64) -> f64 {
    let mut states = States::default();
    let mut world = World::default();
    world.combat.resolver.types = vec![DamageType::default()];
    world.systems.hull = Hull {
        radius: 0.4,
        stand: 1.8,
        crouch: 1.2,
        below: 0.1,
    };
    world.systems.stomps.rules = StompRules {
        enabled: true,
        damage,
        kind: Some(0),
        ..StompRules::default()
    };
    let mut ground = Ground(Vec::new());
    let mut slots = Vec::new();
    for (id, y, team) in [(7, 1.8, 1.0), (9, 0.0, 2.0)] {
        let slot = states.add(id);
        states.set(slot, ALIVE, &[1.0, 100.0, 100.0, 0.0, -1.0]);
        states.set(slot, TEAM, &[team]);
        slots.push(slot as i64);
        let mut cols = vec![0.0; 32];
        cols[1] = y;
        ground.0.push(cols);
        world.combat.targets.push(Some(Target::default()));
    }
    states.set_roster(&slots);
    let (rings, mut walls) = (Rings::new(64), Open);
    let mut field = Field {
        site: &ground,
        shown: &History,
        rings: &rings,
        walls: &mut walls,
        tick: 100,
    };
    world.systems(&mut states, &mut field, &[(7, 9.0)], 1.0 / 60.0);
    states.cols(1).map_or(-1.0, |c| c[HEALTH])
}

#[test]
fn a_stomp_takes_what_the_rules_say() {
    assert_eq!(landed(30.0), 70.0);
}

#[test]
fn no_damage_in_the_rules_kills_outright() {
    assert_eq!(landed(0.0), 0.0);
}
