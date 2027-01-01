//! `GSSimMotor2D`: GameSpice 2D's motor and flat body, one call per body or per list.
//!
//! The tunables, their mass rules and the flat body are read on every call, because a game swaps and edits them
//! between ticks. `gs_sim_motor2d` is the maths. A game's own motor, body, rules, tunables or command class still
//! answers the hooks it overrides: only those are called in the script, with the state written before and read after.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_hunger::{Bounds, NOCLIP, Rules, V2};
use gs_sim_motor2d::{BLOB, Command, Flat, Hooks, State, THRUST, Tunables};

use crate::names::{held, names, write};
use crate::stock::Stock;

names!(Keys {
    active, position, velocity, facing, radius, mass, admin, tick,
    shove = "move", aim, reach, buttons,
    mode, max_speed, acceleration, friction, turn_authority, follow_aim, full_speed_reach, dead_reach, turn_rate,
    face_velocity, face_min_speed, boost_multiplier, boost_mass_cost, mass_rules, bounce_off_walls, restitution,
    base_radius, radius_exponent, base_speed_scale, speed_exponent, min_speed_scale, decay_per_second, decay_floor,
    bounds, obstacles, bounce, normal, blocked, tunables, body,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static MOTOR: Stock = Stock::new(
    "gs_2d_motor.gd",
    &[
        "_simulate_topdown",
        "_simulate_thrust",
        "_simulate_blob",
        "wish_vector",
        "_apply_mass",
        "_speed_limit",
        "_apply_friction",
        "_integrate",
        "_apply_facing",
        "simulate",
    ],
);
const WISH: u32 = 1 << 3;
const MASS: u32 = 1 << 4;
const LIMIT: u32 = 1 << 5;
const FRICTION: u32 = 1 << 6;
const INTEGRATE: u32 = 1 << 7;
const FACING: u32 = 1 << 8;
const SIMULATE: u32 = 1 << 9;
static BODY: Stock = Stock::new("gs_2d_body_flat.gd", &["move", "move_through", "reflect"]);
static RULES: Stock = Stock::new(
    "gs_2d_mass_rules.gd",
    &["radius_for", "speed_scale", "decay"],
);
const RADIUS_FOR: u32 = 1;
const SPEED_SCALE: u32 = 1 << 1;
const DECAY: u32 = 1 << 2;
static TUNABLES: Stock = Stock::new("gs_2d_tunables.gd", &["uses_aim"]);
static COMMAND: Stock = Stock::new("gs_2d_command.gd", &["is_pressed"]);

impl Keys {
    /// Only what the mode uses is asked for, unless a game's own hook may ask for more; the rest stays 0.
    fn tunables(
        &self,
        from: &Gd<Object>,
        rules: Option<&Gd<Object>>,
        all: bool,
    ) -> Option<Tunables> {
        let when = |used: bool, name: &StringName| {
            if used || all {
                number(from, name)
            } else {
                Some(0.0)
            }
        };
        let mode: i64 = read(from, &self.mode)?;
        let follow_aim: bool = read(from, &self.follow_aim)?;
        let pointer = follow_aim || mode == BLOB;
        let pushed = mode != BLOB;
        let topdown = pushed && mode != THRUST;
        let face_velocity = (all || mode != THRUST) && read(from, &self.face_velocity)?;
        Some(Tunables {
            mode,
            follow_aim,
            face_velocity,
            bounce_off_walls: read(from, &self.bounce_off_walls)?,
            max_speed: number(from, &self.max_speed)?,
            friction: number(from, &self.friction)?,
            boost_multiplier: number(from, &self.boost_multiplier)?,
            acceleration: when(pushed, &self.acceleration)?,
            turn_authority: when(topdown, &self.turn_authority)?,
            full_speed_reach: when(pointer, &self.full_speed_reach)?,
            dead_reach: when(pointer, &self.dead_reach)?,
            turn_rate: when(mode == THRUST, &self.turn_rate)?,
            face_min_speed: when(face_velocity, &self.face_min_speed)?,
            boost_mass_cost: when(!pushed, &self.boost_mass_cost)?,
            restitution: number(from, &self.restitution)?,
            mass: match rules {
                Some(rules) => Some(self.rules(rules)?),
                None => None,
            },
        })
    }

    fn rules(&self, from: &Gd<Object>) -> Option<Rules> {
        Some(Rules {
            base_radius: number(from, &self.base_radius)?,
            radius_exponent: number(from, &self.radius_exponent)?,
            base_speed_scale: number(from, &self.base_speed_scale)?,
            speed_exponent: number(from, &self.speed_exponent)?,
            min_speed_scale: number(from, &self.min_speed_scale)?,
            decay_per_second: number(from, &self.decay_per_second)?,
            decay_floor: number(from, &self.decay_floor)?,
            ..Rules::default()
        })
    }

    fn flat(&self, from: &Gd<Object>) -> Option<Flat> {
        let bounds: Rect2 = read(from, &self.bounds)?;
        let obstacles: Array<Vector3> = read(from, &self.obstacles)?;
        Some(Flat {
            bounds: (bounds.size != Vector2::ZERO)
                .then(|| Bounds::new(v2(bounds.position), v2(bounds.size))),
            obstacles: obstacles
                .iter_shared()
                .map(|o| (V2::new(o.x, o.y), o.z))
                .collect(),
        })
    }

    fn command(&self, from: &Gd<Object>) -> Option<Command> {
        Some(Command {
            shove: v2(read(from, &self.shove)?),
            aim: v2(read(from, &self.aim)?),
            reach: number(from, &self.reach)?,
            buttons: read(from, &self.buttons)?,
        })
    }

    fn state(&self, from: &Gd<Object>) -> Option<State> {
        Some(State {
            at: v2(read(from, &self.position)?),
            velocity: v2(read(from, &self.velocity)?),
            facing: number(from, &self.facing)?,
            radius: number(from, &self.radius)?,
            mass: number(from, &self.mass)?,
            admin: read(from, &self.admin)?,
        })
    }

    /// Writes what changed since `was`.
    fn write(&self, to: &mut Gd<Object>, was: &State, now: &State) {
        if now.at != was.at {
            to.set(&self.position, &vector(now.at).to_variant());
        }
        if now.velocity != was.velocity {
            to.set(&self.velocity, &vector(now.velocity).to_variant());
        }
        for (name, was, now) in [
            (&self.facing, was.facing, now.facing),
            (&self.mass, was.mass, now.mass),
            (&self.radius, was.radius, now.radius),
        ] {
            if now != was {
                to.set(name, &now.to_variant());
            }
        }
    }
}

fn read<T: FromGodot>(from: &Gd<Object>, name: &StringName) -> Option<T> {
    from.get(name).try_to_relaxed::<T>().ok()
}

fn number(from: &Gd<Object>, name: &StringName) -> Option<f64> {
    from.get(name).try_to_relaxed::<f64>().ok()
}

fn v2(v: Vector2) -> V2 {
    V2::new(v.x, v.y)
}

fn vector(v: V2) -> Vector2 {
    Vector2::new(v.x, v.y)
}

/// What every body of a call shares: the motor's tunables, rules and body as read once, and which of their hooks a
/// game's own class answers.
struct Ground<'a> {
    keys: &'a Keys,
    motor: Gd<Object>,
    with: Gd<Object>,
    rules: Option<Gd<Object>>,
    body: Option<Gd<Object>>,
    motor_own: u32,
    rules_own: u32,
    with_own: u32,
    tunables: Tunables,
    /// The stock flat body. `None` with a `body` is one that answers for itself.
    flat: Option<Flat>,
    blocked: bool,
}

impl<'a> Ground<'a> {
    fn new(keys: &'a Keys, motor: Gd<Object>) -> Option<Self> {
        let with = held::<Object>(&motor, &keys.tunables)?;
        let rules = held::<Object>(&with, &keys.mass_rules);
        let body = held::<Object>(&motor, &keys.body);
        let motor_own = MOTOR.own(&motor);
        let with_own = TUNABLES.own(&with);
        let tunables = keys.tunables(&with, rules.as_ref(), motor_own | with_own != 0)?;
        let flat = match &body {
            Some(body) if BODY.extends(body) && BODY.own(body) == 0 => Some(keys.flat(body)?),
            _ => None,
        };
        Some(Ground {
            keys,
            motor_own,
            rules_own: rules.as_ref().map_or(0, |r| RULES.own(r)),
            with_own,
            motor,
            with,
            rules,
            body,
            tunables,
            flat,
            blocked: false,
        })
    }

    /// Runs `turn` on one state under one command (null is an empty one), then writes what it changed.
    fn on<R>(
        &mut self,
        state: &Gd<Object>,
        command: Option<&Gd<Object>>,
        turn: impl FnOnce(&Tunables, &mut Scripted, &mut State, &Command, Option<&Flat>) -> R,
    ) -> Option<R> {
        let read = match command {
            Some(command) => self.keys.command(command)?,
            None => Command::default(),
        };
        let was = self.keys.state(state)?;
        let mut now = was;
        let tunables = self.tunables;
        let flat = self.flat.take();
        let mut hooks = Scripted {
            command_own: command.map_or(0, |c| COMMAND.own(c)),
            command,
            state: state.clone(),
            saved: was,
            ground: self,
        };
        let out = turn(&tunables, &mut hooks, &mut now, &read, flat.as_ref());
        hooks.put(&now);
        self.flat = flat;
        Some(out)
    }

    /// One whole tick. A null or inactive state is left alone.
    fn step(&mut self, state: &Gd<Object>, command: Option<&Gd<Object>>, delta: f64, tick: i64) {
        if !read::<bool>(state, &self.keys.active).unwrap_or(false) {
            return;
        }
        write(&mut state.clone(), &self.keys.tick, tick);
        let blocked = self.on(state, command, |tunables, hooks, state, command, flat| {
            tunables.simulate_with(hooks, state, command, flat, delta)
        });
        self.blocked |= blocked.unwrap_or(false);
    }

    /// A flat body that blocked something is told how it reflects.
    fn leave(mut self) {
        if self.blocked && self.flat.is_some() {
            self.tell();
        }
    }

    fn tell(&mut self) {
        if let Some(body) = &mut self.body {
            write(body, &self.keys.bounce, self.tunables.bounce_off_walls);
            write(body, &self.keys.restitution, self.tunables.restitution);
        }
    }
}

/// One body's tick, asking the script for each hook a game's own class overrides.
struct Scripted<'g, 'a, 'c> {
    ground: &'g mut Ground<'a>,
    state: Gd<Object>,
    command: Option<&'c Gd<Object>>,
    command_own: u32,
    /// What the script's state holds.
    saved: State,
}

const COMMAND_PATH: &str = "res://addons/gs_2d/core/gs_2d_command.gd";

/// The command an entity with none this tick is moved by: a motor's own `_empty_command` when a game writes one, else a new `GS2DCommand`.
pub(crate) fn empty_command(motor: &Gd<Object>) -> Variant {
    let mut motor = motor.clone();
    if motor.has_method("_empty_command") {
        return motor.call("_empty_command", &[]);
    }
    let mut script: Gd<godot::classes::Script> = load(COMMAND_PATH);
    script.call("new", &[])
}

impl Scripted<'_, '_, '_> {
    fn owns(&self, hook: u32) -> bool {
        self.ground.motor_own & hook != 0
    }

    fn put(&mut self, now: &State) {
        self.ground.keys.write(&mut self.state, &self.saved, now);
        self.saved = *now;
    }

    /// Hands the script the state as it is, calls the motor's `hook`, and reads the state back.
    fn ask(&mut self, hook: &str, state: &mut State, more: &[Variant]) -> Variant {
        self.put(state);
        let mut args = vec![self.state.to_variant()];
        args.extend_from_slice(more);
        let out = self.ground.motor.call(hook, &args);
        if let Some(now) = self.ground.keys.state(&self.state) {
            self.saved = now;
            *state = now;
        }
        out
    }

    /// The command as the script knows it; hooks are always given one.
    fn held(&self) -> Variant {
        match self.command {
            Some(command) => command.to_variant(),
            None => empty_command(&self.ground.motor),
        }
    }

    fn rule(&self, hook: &str, args: &[Variant]) -> Option<f64> {
        let mut rules = self.ground.rules.clone()?;
        rules.call(hook, args).try_to_relaxed().ok()
    }

    /// A body that answers for itself, through the script.
    fn through(&mut self, with: &Tunables, body: &mut Gd<Object>, state: &mut State, delta: f64) {
        let keys = self.ground.keys;
        let motion = state.velocity.times(delta);
        if motion == V2::ZERO {
            return;
        }
        let args = [
            vector(state.at).to_variant(),
            vector(motion).to_variant(),
            state.radius.to_variant(),
        ];
        if state.admin & NOCLIP != 0 {
            if let Ok(at) = body.call("move_through", &args).try_to::<Vector2>() {
                state.at = v2(at);
            }
            return;
        }
        let Ok(hit) = body.call("move", &args).try_to::<Gd<Object>>() else {
            return;
        };
        state.at = v2(read(&hit, &keys.position).unwrap_or(vector(state.at)));
        if !read(&hit, &keys.blocked).unwrap_or(false) {
            return;
        }
        if BODY.extends(body) {
            self.ground.tell();
            let velocity = vector(state.velocity).to_variant();
            if let Ok(velocity) = body
                .call("reflect", &[velocity, hit.to_variant()])
                .try_to::<Vector2>()
            {
                state.velocity = v2(velocity);
            }
        } else {
            let normal = v2(read(&hit, &keys.normal).unwrap_or(Vector2::ZERO));
            state.velocity = with.reflect(state.velocity, normal);
        }
    }

    /// The stock integrate, over whichever body the motor has.
    fn carry(
        &mut self,
        with: &Tunables,
        state: &mut State,
        flat: Option<&Flat>,
        delta: f64,
    ) -> bool {
        if flat.is_none()
            && let Some(mut body) = self.ground.body.clone()
        {
            self.through(with, &mut body, state, delta);
            return false;
        }
        with.integrate(state, flat, delta)
    }
}

impl Hooks for Scripted<'_, '_, '_> {
    fn uses_aim(&mut self, with: &Tunables) -> bool {
        if self.ground.with_own != 0 {
            return self.ground.with.call("uses_aim", &[]).booleanize();
        }
        with.uses_aim()
    }

    fn pressed(&mut self, command: &Command, button: i64) -> bool {
        if self.command_own != 0
            && let Some(own) = self.command
        {
            return own
                .clone()
                .call("is_pressed", &[button.to_variant()])
                .booleanize();
        }
        command.buttons & button != 0
    }

    fn decay(&mut self, rules: &Rules, mass: f64, delta: f64) -> f64 {
        let own = (self.ground.rules_own & DECAY != 0)
            .then(|| self.rule("decay", &[mass.to_variant(), delta.to_variant()]));
        own.flatten().unwrap_or_else(|| rules.decay(mass, delta))
    }

    fn radius_for(&mut self, rules: &Rules, mass: f64) -> f64 {
        let own = (self.ground.rules_own & RADIUS_FOR != 0)
            .then(|| self.rule("radius_for", &[mass.to_variant()]));
        own.flatten().unwrap_or_else(|| rules.radius_for(mass))
    }

    fn speed_scale(&mut self, rules: &Rules, mass: f64) -> f64 {
        let own = (self.ground.rules_own & SPEED_SCALE != 0)
            .then(|| self.rule("speed_scale", &[mass.to_variant()]));
        own.flatten().unwrap_or_else(|| rules.speed_scale(mass))
    }

    fn apply_mass(&mut self, with: &Tunables, state: &mut State, delta: f64) {
        if self.owns(MASS) {
            self.ask("_apply_mass", state, &[delta.to_variant()]);
        } else {
            with.apply_mass(self, state, delta);
        }
    }

    fn speed_limit(&mut self, with: &Tunables, state: &mut State, command: &Command) -> f64 {
        if self.owns(LIMIT) {
            let held = self.held();
            return self
                .ask("_speed_limit", state, &[held])
                .try_to_relaxed()
                .unwrap_or(0.0);
        }
        with.speed_limit(self, state, command)
    }

    fn wish(&mut self, with: &Tunables, command: &Command) -> V2 {
        if self.owns(WISH) {
            let held = self.held();
            return v2(self
                .ground
                .motor
                .call("wish_vector", &[held])
                .try_to()
                .unwrap_or(Vector2::ZERO));
        }
        with.wish(self, command)
    }

    fn brake(&mut self, with: &Tunables, state: &mut State, delta: f64) {
        if self.owns(FRICTION) {
            self.ask("_apply_friction", state, &[delta.to_variant()]);
        } else {
            with.brake(state, delta);
        }
    }

    fn drive(&mut self, with: &Tunables, state: &mut State, command: &Command, delta: f64) {
        let (bit, hook) = match with.mode {
            THRUST => (1 << 1, "_simulate_thrust"),
            BLOB => (1 << 2, "_simulate_blob"),
            _ => (1, "_simulate_topdown"),
        };
        if self.owns(bit) {
            let held = self.held();
            self.ask(hook, state, &[held, delta.to_variant()]);
        } else {
            with.drive(self, state, command, delta);
        }
    }

    fn integrate(
        &mut self,
        with: &Tunables,
        state: &mut State,
        flat: Option<&Flat>,
        delta: f64,
    ) -> bool {
        if self.owns(INTEGRATE) {
            self.ask("_integrate", state, &[delta.to_variant()]);
            return false;
        }
        self.carry(with, state, flat, delta)
    }

    fn face(&mut self, with: &Tunables, state: &mut State, command: &Command, delta: f64) {
        if self.owns(FACING) {
            let held = self.held();
            self.ask("_apply_facing", state, &[held, delta.to_variant()]);
        } else {
            with.face(self, state, command);
        }
    }
}

/// One tick through `motor.simulate`, which is the script's only when a game overrides it.
pub(crate) fn tick(
    motor: &Gd<Object>,
    state: &Gd<Object>,
    command: &Gd<Object>,
    delta: f64,
    tick: i64,
) {
    if MOTOR.own(motor) & SIMULATE != 0 {
        motor.clone().call(
            "simulate",
            &[
                state.to_variant(),
                command.to_variant(),
                delta.to_variant(),
                tick.to_variant(),
            ],
        );
        return;
    }
    KEYS.with(|keys| {
        if let Some(mut ground) = Ground::new(keys, motor.clone()) {
            ground.step(state, Some(command), delta, tick);
            ground.leave();
        }
    });
}

/// `GS2DMassRules.radius_for`, a game's own when it has one.
pub(crate) fn radius_for(rules: &Gd<Object>, mass: f64) -> Option<f64> {
    if RULES.own(rules) & RADIUS_FOR != 0 {
        let mut rules = rules.clone();
        return rules
            .call("radius_for", &[mass.to_variant()])
            .try_to_relaxed()
            .ok();
    }
    KEYS.with(|keys| keys.rules(rules).map(|r| r.radius_for(mass)))
}

/// The motor. It keeps nothing between calls, so a game's hook may call back into it.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMotor2D {}

#[godot_api]
impl GSSimMotor2D {
    /// One tick of one body. A null command is an empty one.
    #[func]
    fn simulate(
        &self,
        motor: Gd<Object>,
        state: Option<Gd<Object>>,
        command: Option<Gd<Object>>,
        delta: f64,
        tick: i64,
    ) {
        crate::calls::hit("GSSimMotor2D.simulate");
        let Some(state) = state else {
            return;
        };
        KEYS.with(|keys| {
            if let Some(mut ground) = Ground::new(keys, motor) {
                ground.step(&state, command.as_ref(), delta, tick);
                ground.leave();
            }
        });
    }

    /// One tick of each state under the command at its index.
    #[func]
    fn simulate_all(
        &self,
        motor: Gd<Object>,
        states: AnyArray,
        commands: AnyArray,
        delta: f64,
        tick: i64,
    ) {
        crate::calls::hit("GSSimMotor2D.simulate_all");
        let own = MOTOR.own(&motor) & SIMULATE != 0;
        let pairs = states.iter_shared().zip(commands.iter_shared());
        if own {
            for (state, command) in pairs {
                motor.clone().call(
                    "simulate",
                    &[state, command, delta.to_variant(), tick.to_variant()],
                );
            }
            return;
        }
        KEYS.with(|keys| {
            let Some(mut ground) = Ground::new(keys, motor) else {
                return;
            };
            for (state, command) in pairs {
                if let Ok(state) = state.try_to::<Gd<Object>>() {
                    ground.step(
                        &state,
                        command.try_to::<Gd<Object>>().ok().as_ref(),
                        delta,
                        tick,
                    );
                }
            }
            ground.leave();
        });
    }

    /// The stock `_apply_mass`, for a game's override that calls its `super`. The same for each stage below.
    #[func]
    fn apply_mass(&self, motor: Gd<Object>, state: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimMotor2D.apply_mass");
        stage(motor, &state, None, |t, hooks, state, _, _| {
            t.apply_mass(hooks, state, delta);
        });
    }

    #[func]
    fn speed_limit(&self, motor: Gd<Object>, state: Gd<Object>, command: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimMotor2D.speed_limit");
        stage(
            motor,
            &state,
            Some(&command),
            |t, hooks, state, command, _| t.speed_limit(hooks, state, command),
        )
        .unwrap_or(0.0)
    }

    /// The stock `wish_vector`. There is no state in it.
    #[func]
    fn wish(&self, motor: Gd<Object>, command: Gd<Object>) -> Vector2 {
        crate::calls::hit("GSSimMotor2D.wish");
        KEYS.with(|keys| {
            let mut ground = Ground::new(keys, motor)?;
            let read = keys.command(&command)?;
            let tunables = ground.tunables;
            let mut hooks = Scripted {
                // Never read: nothing the wish asks takes a state.
                state: command.clone(),
                saved: State::default(),
                command_own: COMMAND.own(&command),
                command: Some(&command),
                ground: &mut ground,
            };
            Some(vector(tunables.wish(&mut hooks, &read)))
        })
        .unwrap_or(Vector2::ZERO)
    }

    /// `mode`'s own acceleration, whichever mode the tunables are in.
    #[func]
    fn drive(
        &self,
        motor: Gd<Object>,
        mode: i64,
        state: Gd<Object>,
        command: Gd<Object>,
        delta: f64,
    ) {
        crate::calls::hit("GSSimMotor2D.drive");
        stage(
            motor,
            &state,
            Some(&command),
            |t, hooks, state, command, _| {
                t.drive_as(mode, hooks, state, command, delta);
            },
        );
    }

    #[func]
    fn brake(&self, motor: Gd<Object>, state: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimMotor2D.brake");
        stage(motor, &state, None, |t, _, state, _, _| {
            t.brake(state, delta)
        });
    }

    #[func]
    fn integrate(&self, motor: Gd<Object>, state: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimMotor2D.integrate");
        KEYS.with(|keys| {
            if let Some(mut ground) = Ground::new(keys, motor) {
                ground.blocked = ground
                    .on(&state, None, |t, hooks, state, _, flat| {
                        hooks.carry(t, state, flat, delta)
                    })
                    .unwrap_or(false);
                ground.leave();
            }
        });
    }

    #[func]
    fn face(&self, motor: Gd<Object>, state: Gd<Object>, command: Gd<Object>) {
        crate::calls::hit("GSSimMotor2D.face");
        stage(
            motor,
            &state,
            Some(&command),
            |t, hooks, state, command, _| {
                t.face(hooks, state, command);
            },
        );
    }

    /// `GS2DBodyFlat.move`, written into the script's own `hit`.
    #[func]
    fn flat_move(
        &self,
        body: Gd<Object>,
        hit: Gd<Object>,
        from: Vector2,
        motion: Vector2,
        radius: f64,
    ) {
        crate::calls::hit("GSSimMotor2D.flat_move");
        KEYS.with(|keys| {
            let Some(flat) = keys.flat(&body) else {
                return;
            };
            let found = flat.travel(v2(from), v2(motion), radius);
            let mut hit = hit;
            write(&mut hit, &keys.position, vector(found.at));
            write(&mut hit, &keys.normal, vector(found.normal));
            write(&mut hit, &keys.blocked, found.blocked);
        });
    }

    /// `GS2DBodyFlat.move_through`: past every obstacle, and still inside the bounds.
    #[func]
    fn flat_through(
        &self,
        body: Gd<Object>,
        from: Vector2,
        motion: Vector2,
        radius: f64,
    ) -> Vector2 {
        crate::calls::hit("GSSimMotor2D.flat_through");
        let to = from + motion;
        KEYS.with(|keys| {
            keys.flat(&body)
                .map_or(to, |flat| vector(flat.hold(v2(to), radius)))
        })
    }
}

/// One stock stage on its own.
fn stage<R>(
    motor: Gd<Object>,
    state: &Gd<Object>,
    command: Option<&Gd<Object>>,
    turn: impl FnOnce(&Tunables, &mut Scripted, &mut State, &Command, Option<&Flat>) -> R,
) -> Option<R> {
    KEYS.with(|keys| Ground::new(keys, motor)?.on(state, command, turn))
}
