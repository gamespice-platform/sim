//! Shots over a player table: damage lands on the row, walls stop it, the past is where the shooter saw it.

use gs_sim_arsenal::{Kind, Use};
use gs_sim_damage::{DamageType, Group, Vitals};
use gs_sim_math::Vec3;
use gs_sim_players::state::{ALIVE, HEALTH, States};
use gs_sim_unlag::Rings;
use gs_sim_weapon::bullet::{BoxInfo, Shape, V3, WorldHit, Xform};
use gs_sim_weapon::rig::{BoxRest, SetRest};
use gs_sim_world::{Claim, Field, Fired, Guest, History, Rig, Site, Target, Walls, World};

struct Ground(Vec<Vec<f64>>);

impl Site for Ground {
    fn cols(&self, slot: usize) -> Option<&[f64]> {
        self.0.get(slot).map(Vec::as_slice)
    }
}

/// A wall across x = 0, `wall` metres down -z; none when 0.
struct Sheet(f64);

impl Walls for Sheet {
    fn ray(&mut self, from: V3, direction: V3, max: f64) -> Option<WorldHit> {
        let away = (self.0 + f64::from(from[2])) / -f64::from(direction[2]);
        (self.0 > 0.0 && away > 0.0 && away <= max).then(|| WorldHit {
            distance: away,
            point: [from[0], from[1], -self.0 as f32],
            normal: [0.0, 0.0, 1.0],
            material: 0,
            resistance: 0.0,
            ricochet: false,
            sheet: 0.0,
            pane: false,
        })
    }
}

fn rig() -> Rig {
    let body = BoxRest {
        local: Xform {
            o: [0.0, 0.9, 0.0],
            ..Xform::IDENTITY
        },
        shape: Shape::Box,
        radius: 0.0,
        height: 0.0,
        half: [0.3, 0.9, 0.3],
        damage_scale: 1.0,
        precedence: 0,
        stand_y: f64::NAN,
        stand_h: f64::NAN,
    };
    Rig {
        rest: SetRest {
            entity: 0,
            local: Xform::IDENTITY,
            bounds_offset: [0.0, 0.9, 0.0],
            bounds_radius: 1.2,
            boxes: vec![body],
        },
        groups: vec![Group::CHEST],
        costs: vec![BoxInfo::default()],
        crouch_ratio: 1.0,
    }
}

/// Player 7 at the origin facing player 9, ten metres down -z, with 100 health each.
fn duel() -> (World, States, Ground) {
    let mut states = States::default();
    let mut world = World::default();
    world.combat.resolver.types = vec![DamageType::default()];
    world.combat.plain_type = Some(0);
    world.combat.damage_scale = 1.0;
    world.combat.lag_compensation = true;
    world.combat.max_rewind = 60.0;
    world.combat.rigs = vec![rig()];
    let mut ground = Ground(Vec::new());
    let mut slots = Vec::new();
    for (id, z) in [(7, 0.0), (9, -10.0)] {
        let slot = states.add(id);
        states.set(slot, ALIVE, &[1.0, 100.0, 100.0, 0.0, -1.0]);
        slots.push(slot as i64);
        let mut cols = vec![0.0; 32];
        cols[2] = z;
        ground.0.push(cols);
        world.combat.targets.push(Some(Target::default()));
    }
    states.set_roster(&slots);
    (world, states, ground)
}

fn fire(world: &mut World) {
    let used = Use {
        kind: Kind::Shot,
        tick: 100,
        origin: Vec3::new(0.0, 1.0, 0.0),
        direction: Vec3::new(0.0, 0.0, -1.0),
        damage: 40.0,
        damage_type: -1,
        splash_type: -1,
        max_range: 100.0,
        ..Use::default()
    };
    world.rays.push(used.direction);
    let rays = (world.rays.len() - 1, world.rays.len());
    world.fired.push(Fired {
        player: 0,
        used,
        rays,
        sights: 0.0,
        quickscope: false,
        behind: -1,
    });
}

fn health(states: &States, slot: usize) -> f64 {
    states.cols(slot).map_or(-1.0, |c| c[HEALTH])
}

fn run(
    world: &mut World,
    states: &mut States,
    ground: &Ground,
    rings: &Rings,
    wall: f64,
) -> Option<usize> {
    let mut walls = Sheet(wall);
    let mut field = Field {
        site: ground,
        shown: &History,
        rings,
        walls: &mut walls,
        tick: 100,
    };
    world.shots(0, states, &mut field)
}

#[test]
fn a_shot_takes_health_and_a_wall_stops_it() {
    let rings = Rings::new(64);
    let (mut world, mut states, ground) = duel();
    fire(&mut world);
    assert_eq!(run(&mut world, &mut states, &ground, &rings, 0.0), None);
    assert_eq!(health(&states, 1), 60.0);
    assert_eq!(health(&states, 0), 100.0);
    let (mut world, mut states, ground) = duel();
    fire(&mut world);
    run(&mut world, &mut states, &ground, &rings, 5.0);
    assert_eq!(health(&states, 1), 100.0);
}

#[test]
fn a_span_leaves_the_shots_after_it() {
    let rings = Rings::new(64);
    let (mut world, mut states, ground) = duel();
    fire(&mut world);
    fire(&mut world);
    let mut walls = Sheet(0.0);
    let mut field = Field {
        site: &ground,
        shown: &History,
        rings: &rings,
        walls: &mut walls,
        tick: 100,
    };
    assert_eq!(world.shots_until(0, 1, &mut states, &mut field), None);
    assert_eq!(health(&states, 1), 60.0);
    assert_eq!(world.shots_until(1, 1, &mut states, &mut field), None);
    assert_eq!(health(&states, 1), 60.0);
    assert_eq!(world.shots(1, &mut states, &mut field), None);
    assert_eq!(health(&states, 1), 20.0);
}

#[test]
fn a_later_shot_does_not_hurt_the_dead() {
    let rings = Rings::new(64);
    let (mut world, mut states, ground) = duel();
    for _ in 0..4 {
        fire(&mut world);
    }
    run(&mut world, &mut states, &ground, &rings, 0.0);
    assert_eq!(health(&states, 1), 0.0);
    assert_eq!(
        world
            .combat
            .hurts
            .iter()
            .filter(|h| h.damage.lethal)
            .count(),
        1
    );
}

#[test]
fn a_shot_meets_the_place_it_was_aimed_at() {
    let mut rings = Rings::new(64);
    let (mut world, mut states, mut ground) = duel();
    rings.record(90, 9, [0.0, 0.0, -10.0], 0.0, 1000.0);
    ground.0[1][0] = 5.0;
    fire(&mut world);
    run(&mut world, &mut states, &ground, &rings, 0.0);
    assert_eq!(health(&states, 1), 100.0, "nobody is there now");
    world.fired.clear();
    world.rays.clear();
    if let Some(shooter) = world.combat.targets[0].as_mut() {
        shooter.claim = Claim {
            base: 100,
            lag: 10.0,
        };
    }
    fire(&mut world);
    run(&mut world, &mut states, &ground, &rings, 0.0);
    assert_eq!(health(&states, 1), 60.0, "but they were at tick 90");
}

#[test]
fn a_flying_round_is_left_to_the_script() {
    let rings = Rings::new(64);
    let (mut world, mut states, ground) = duel();
    world.combat.flying = vec![true];
    fire(&mut world);
    assert_eq!(run(&mut world, &mut states, &ground, &rings, 0.0), Some(0));
    assert_eq!(health(&states, 1), 100.0);
}

/// A monster five metres down -z, before player 9, with 60 health.
fn monster(world: &mut World) {
    world.combat.put_guest(Guest {
        entity: -3,
        team: 0,
        enabled: true,
        global: Xform {
            o: [0.0, 0.0, -5.0],
            ..Xform::IDENTITY
        },
        target: Target {
            guard: Vitals {
                health: 60.0,
                max_health: 60.0,
                overheal_cap: 60.0,
                alive: true,
                ..Target::default().guard
            },
            ..Target::default()
        },
    });
}

fn guest_health(world: &World) -> f64 {
    world
        .combat
        .guest(-3)
        .map_or(-1.0, |g| g.target.guard.health)
}

#[test]
fn a_guest_takes_the_shot_and_is_out_of_the_way_once_dead() {
    let rings = Rings::new(64);
    let (mut world, mut states, ground) = duel();
    monster(&mut world);
    for _ in 0..3 {
        fire(&mut world);
    }
    assert_eq!(run(&mut world, &mut states, &ground, &rings, 0.0), None);
    let victims: Vec<i64> = world.combat.hurts.iter().map(|h| h.damage.victim).collect();
    assert_eq!(victims, [-3, -3, 9]);
    assert!(world.combat.hurts[1].damage.lethal);
    assert_eq!(guest_health(&world), 0.0);
    assert_eq!(health(&states, 1), 60.0);
}

#[test]
fn a_guest_behind_a_wall_or_switched_off_is_left_alone() {
    let rings = Rings::new(64);
    let (mut world, mut states, ground) = duel();
    monster(&mut world);
    fire(&mut world);
    run(&mut world, &mut states, &ground, &rings, 2.0);
    assert_eq!(guest_health(&world), 60.0);
    if let Some(guest) = world.combat.guest_mut(-3) {
        guest.enabled = false;
    }
    run(&mut world, &mut states, &ground, &rings, 0.0);
    assert_eq!(guest_health(&world), 60.0);
    assert_eq!(health(&states, 1), 60.0);
    assert!(world.combat.remove_guest(-3));
    assert!(!world.combat.remove_guest(-3));
}

#[test]
fn a_target_made_again_is_stale_until_told() {
    let (mut world, states, _) = duel();
    monster(&mut world);
    assert_eq!(world.combat.stale(&states), [7, 9, -3]);
    for target in world.combat.targets.iter_mut().flatten() {
        target.told = true;
    }
    if let Some(guest) = world.combat.guest_mut(-3) {
        guest.target.told = true;
    }
    assert!(world.combat.stale(&states).is_empty());
    world.combat.targets[1] = None;
    assert_eq!(world.combat.stale(&states), [9]);
}
