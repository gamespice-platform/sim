//! Whole turns over a player table and fixed motor rows.

use gs_sim_arsenal::{Action, Arsenal, Ballistics, Bash, Def, Kind, Mode, Rules as Carry, button};
use gs_sim_players::state::{ALIVE, EYE_HEIGHT, LAST_HURT, States};
use gs_sim_weapon::Tuning;
use gs_sim_world::{Ads, Handling, Order, Player, Rules, Site, World};

const RATE: i64 = 66;

struct Still(Vec<f64>);

impl Site for Still {
    fn cols(&self, _slot: usize) -> Option<&[f64]> {
        Some(&self.0)
    }
}

fn standing() -> Still {
    let mut cols = vec![0.0; 32];
    cols[17] = -1.0;
    cols[22] = -1.0;
    Still(cols)
}

fn gun(id: i32, slot: i64) -> Def {
    Def {
        id,
        slot,
        authored_rate: RATE,
        modes: vec![Mode::Auto],
        mode: Mode::Auto,
        ammo: 0,
        cost: 1,
        magazine: 30,
        reserve: 90,
        reserve_max: 90,
        infinite_reserve: false,
        auto_reload: true,
        reload_per_round: false,
        use_interval_ticks: 6,
        fire_buffer_seconds: 0.0,
        burst_count: 0,
        burst_interval_ticks: 0,
        charge_ticks: 0,
        min_charge: 0.0,
        charge_requires_min: false,
        charge_hold_seconds: 0.0,
        reload_ticks: 60,
        reload_start_ticks: 0,
        deploy_ticks: 0,
        holster_ticks: 0,
        weight: 0.0,
        action: Action::Hitscan,
        ballistics: Ballistics {
            damage: 20.0,
            pellets: 1,
            max_range: 100.0,
            ..Ballistics::default()
        },
        tuning: Tuning::default(),
        recoil: None,
    }
}

fn world(defs: Vec<Def>) -> (World, States, usize) {
    let mut states = States::default();
    let slot = states.add(7);
    assert!(states.set(slot, ALIVE, &[1.0]));
    assert!(states.set(slot, EYE_HEIGHT, &[1.6]));
    assert!(states.set(slot, LAST_HURT, &[-1.0]));
    assert!(states.set_roster(&[slot as i64]));
    let mut arsenal = Arsenal::new(Carry {
        rate: RATE,
        ..Carry::default()
    });
    let mut events = Vec::new();
    for at in 0..defs.len() {
        assert!(arsenal.give(&defs, at, at == 0, &mut events).is_ok());
    }
    let mut w = World::default();
    w.handling = vec![Handling::default(); defs.len()];
    w.defs = defs;
    w.frame.rate = RATE;
    w.put(slot, Player::new(7, arsenal));
    (w, states, slot)
}

fn hold(w: &mut World, slot: usize, buttons: i64) {
    w.player_mut(slot).expect("a player").order = Order {
        buttons,
        ..Order::default()
    };
}

fn rounds(w: &World, slot: usize) -> i64 {
    let a = &w.player(slot).expect("a player").arsenal;
    a.slot(a.current()).expect("a weapon in hand").magazine
}

#[test]
fn a_held_trigger_empties_the_magazine() {
    let (mut w, mut states, slot) = world(vec![gun(1, 1)]);
    let site = standing();
    hold(&mut w, slot, button::ATTACK);
    let mut shots = 0;
    for tick in 100..160 {
        w.turns(&mut states, &site, tick, 1.0 / RATE as f64);
        shots += w.fired.len() as i64;
    }
    assert_eq!(shots, 10);
    assert_eq!(rounds(&w, slot), 20);
    assert_eq!(w.player(slot).expect("a player").fire_seq, 10);
}

#[test]
fn the_dead_do_not_fire() {
    let (mut w, mut states, slot) = world(vec![gun(1, 1)]);
    assert!(states.set(slot, ALIVE, &[0.0]));
    hold(&mut w, slot, button::ATTACK);
    w.turns(&mut states, &standing(), 100, 1.0 / RATE as f64);
    assert!(w.fired.is_empty());
    assert_eq!(rounds(&w, slot), 30);
}

#[test]
fn a_script_weapon_is_left_to_the_script() {
    let mut odd = gun(2, 2);
    odd.action = Action::Script;
    let (mut w, mut states, slot) = world(vec![gun(1, 1), odd]);
    hold(&mut w, slot, button::ATTACK);
    w.turns(&mut states, &standing(), 100, 1.0 / RATE as f64);
    assert_eq!(w.scripted, vec![(slot, 1)]);
    assert!(w.fired.is_empty());
}

#[test]
fn a_late_shot_goes_where_the_client_looked() {
    let (mut w, mut states, slot) = world(vec![gun(1, 1)]);
    hold(&mut w, slot, button::ATTACK);
    let p = w.player_mut(slot).expect("a player");
    p.late_aim = Some((90.0, 0.0));
    p.late_behind = 3;
    w.turns(&mut states, &standing(), 100, 1.0 / RATE as f64);
    let shot = w.fired[0];
    assert!((shot.used.direction.x + 1.0).abs() < 1e-5);
    assert_eq!(shot.behind, 3);
    assert_eq!(w.player(slot).expect("a player").arsenal.next_use(), 103);
}

#[test]
fn raised_sights_hold_the_trigger_until_they_are_up() {
    let (mut w, mut states, slot) = world(vec![gun(1, 1)]);
    w.handling[0].ads = Some(Ads {
        seconds: 4.0 / RATE as f64,
        move_speed: 0.8,
        spread: 0.6,
        recoil: 0.6,
        fire_min: 1.0,
        scoped: true,
    });
    hold(&mut w, slot, button::ATTACK | button::AIM);
    let site = standing();
    for tick in 100..103 {
        w.turns(&mut states, &site, tick, 1.0 / RATE as f64);
        assert!(w.fired.is_empty());
    }
    w.turns(&mut states, &site, 103, 1.0 / RATE as f64);
    assert_eq!(w.fired.len(), 1);
    assert_eq!((w.fired[0].sights, w.fired[0].quickscope), (1.0, false));
}

#[test]
fn a_bash_takes_the_place_of_the_shot() {
    let (mut w, mut states, slot) = world(vec![gun(1, 1)]);
    w.handling[0].can_bash = true;
    w.rules = Rules {
        bash: Some(Bash {
            damage: 40.0,
            reach: 1.9,
            cooldown_ticks: 51,
            damage_type: 0,
            arc_degrees: 22.0,
            rays: 3,
            recoil: (0.8, 0.0),
        }),
        ..Rules::default()
    };
    hold(&mut w, slot, button::ATTACK | button::ALT);
    w.turns(&mut states, &standing(), 100, 1.0 / RATE as f64);
    assert_eq!(w.fired.len(), 1);
    assert_eq!(w.fired[0].used.kind, Kind::Swing);
    assert_eq!(w.fired[0].rays, (0, 3));
    assert_eq!(w.player(slot).expect("a player").fire_seq, 2);
}

#[test]
fn a_carry_keeps_to_its_slots() {
    let (mut w, mut states, slot) = world(vec![gun(1, 1), gun(2, 2), gun(3, 3)]);
    w.player_mut(slot).expect("a player").allowed = vec![2, 3];
    hold(&mut w, slot, 0);
    let site = standing();
    for tick in 100..104 {
        w.turns(&mut states, &site, tick, 1.0 / RATE as f64);
    }
    assert_eq!(w.player(slot).expect("a player").arsenal.current(), 2);
}
