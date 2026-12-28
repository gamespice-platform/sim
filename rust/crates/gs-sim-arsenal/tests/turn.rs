//! The arsenal's rules over plain numbers: a magazine runs down, a reload fills it, a press is buffered.

use gs_sim_arsenal::{
    Action, Arsenal, Ballistics, Command, Context, Def, Event, Kind, Mode, Rules, Turn, button,
};
use gs_sim_math::Vec3;
use gs_sim_weapon::{Frame, Posture, Tuning};

const RATE: i64 = 64;

fn rifle(id: i32, slot: i64) -> Def {
    Def {
        id,
        slot,
        authored_rate: RATE,
        modes: vec![Mode::Auto, Mode::Semi],
        mode: Mode::Auto,
        ammo: id,
        cost: 1,
        magazine: 5,
        reserve: 10,
        reserve_max: 10,
        infinite_reserve: false,
        auto_reload: true,
        reload_per_round: false,
        use_interval_ticks: 4,
        fire_buffer_seconds: -2.0,
        burst_count: 3,
        burst_interval_ticks: 2,
        charge_ticks: 0,
        min_charge: 0.0,
        charge_requires_min: false,
        charge_hold_seconds: 0.0,
        reload_ticks: 8,
        reload_start_ticks: 0,
        deploy_ticks: 2,
        holster_ticks: 2,
        weight: 1.0,
        action: Action::Hitscan,
        ballistics: Ballistics {
            damage: 20.0,
            min_charge_damage: 1.0,
            damage_type: 0,
            max_range: 100.0,
            pellets: 1,
            fixed_pattern: false,
            speed: 0.0,
            min_speed: 0.0,
            gravity_scale: 0.0,
            radius: 0.0,
            life_ticks: 0,
            splash_radius: 0.0,
            splash_damage: 0.0,
            splash_type: 0,
            splash_hurts_owner: false,
        },
        tuning: Tuning::default(),
        recoil: None,
    }
}

struct Bench {
    defs: Vec<Def>,
    arsenal: Arsenal,
    turn: Turn,
    tick: i64,
    previous: i64,
}

impl Bench {
    fn new(defs: Vec<Def>) -> Self {
        let mut arsenal = Arsenal::new(Rules {
            rate: RATE,
            ..Rules::default()
        });
        let mut events = Vec::new();
        for i in 0..defs.len() {
            arsenal.give(&defs, i, true, &mut events).unwrap();
        }
        Self {
            defs,
            arsenal,
            turn: Turn::default(),
            tick: 0,
            previous: 0,
        }
    }

    /// Runs one tick; whether it made a use.
    fn step(&mut self, buttons: i64) -> bool {
        self.tick += 1;
        let ctx = Context {
            entity: 1,
            origin: Vec3::default(),
            direction: Vec3::new(0.0, 0.0, -1.0),
            posture: Posture {
                speed: 0.0,
                airborne: false,
                crouched: false,
                aiming: false,
                sliding: false,
                sprinting: false,
                wall_running: false,
                tick: self.tick,
                hurt_tick: -1,
            },
            sprint_blocks_aim: true,
            sprint_blocks_fire: true,
            posed: None,
        };
        let command = Command {
            buttons,
            previous: self.previous,
            slot: 0,
        };
        let frame = Frame {
            rules: None,
            cone: false,
            rate: RATE,
        };
        self.previous = buttons;
        self.arsenal
            .simulate(&self.defs, &command, &ctx, &frame, &mut self.turn);
        self.turn.used.is_some()
    }

    fn magazine(&self) -> i64 {
        self.arsenal.slot(self.arsenal.current()).unwrap().magazine
    }
}

#[test]
fn held_fire_empties_the_magazine_then_reloads() {
    let mut b = Bench::new(vec![rifle(0, 1)]);
    let mut shots = 0;
    while b.magazine() > 0 {
        shots += i64::from(b.step(button::ATTACK));
        assert_eq!(b.magazine(), 5 - shots);
        assert!(b.tick < 100);
    }
    assert_eq!((shots, b.tick), (5, 17));
    while b.magazine() == 0 {
        b.step(button::ATTACK);
        assert!(b.tick < 100);
    }
    assert!(b.arsenal.pools.count(0) < 10);
}

#[test]
fn a_press_inside_the_cooldown_is_kept() {
    let mut def = rifle(0, 1);
    def.modes = vec![Mode::Semi];
    def.mode = Mode::Semi;
    let mut b = Bench::new(vec![def]);
    assert!(b.step(button::ATTACK));
    assert!(!b.step(0));
    assert!(!b.step(button::ATTACK));
    assert!(!b.step(0));
    assert!(b.step(0));
    assert_eq!(b.magazine(), 3);
}

#[test]
fn a_script_weapon_spends_nothing() {
    let mut def = rifle(0, 1);
    def.action = Action::Script;
    let mut b = Bench::new(vec![def]);
    assert_eq!(b.arsenal.scripted(&b.defs), Some(0));
    assert!(b.step(button::ATTACK));
    assert_eq!(b.turn.used.unwrap().kind, Kind::Script);
    assert_eq!(b.magazine(), 5);
}

#[test]
fn a_dropped_weapon_brings_its_rounds_back() {
    let mut b = Bench::new(vec![rifle(0, 1), rifle(1, 2)]);
    b.step(button::ATTACK);
    let mut events = Vec::new();
    let out = b.arsenal.drop_slot(&b.defs, 1, &mut events).unwrap();
    assert_eq!((out.def, out.magazine, out.reserve), (0, 4, 10));
    assert_eq!(b.arsenal.current(), 2);
    assert!(events.contains(&Event::Carried));
    b.arsenal
        .give(&b.defs, out.def, false, &mut events)
        .unwrap();
    b.arsenal.apply_dropped(&b.defs, &out, &mut events);
    assert_eq!(b.arsenal.slot(1).unwrap().magazine, 4);
    assert_eq!(b.arsenal.pools.count(0), 10);
}

#[test]
fn a_held_charge_lets_itself_go_once() {
    let mut bow = rifle(0, 1);
    bow.modes = vec![Mode::Charge];
    bow.mode = Mode::Charge;
    bow.charge_ticks = 8;
    bow.charge_hold_seconds = 0.25;
    assert_eq!(bow.max_hold(RATE), 16);
    let mut b = Bench::new(vec![bow]);
    let mut shots = 0;
    for _ in 0..60 {
        shots += i64::from(b.step(button::ATTACK));
    }
    assert_eq!(shots, 1);
}
