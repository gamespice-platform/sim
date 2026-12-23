//! `GSSimMotor2D`: GameSpice 2D's `GS2DMotor.simulate`, with `GS2DBodyFlat.move` in it, one call per body or per list.
//!
//! The tunables, their mass rules and the flat body are read on every call, because a game swaps and edits them
//! between ticks. A state is written only once everything about it was read, so a refusal leaves it to the script.
//! `gs_sim_motor2d` is the maths; gs-2d's self-test and `motor2d_checks.gd` hold it to the script's bits.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_hunger::{Bounds, Rules, V2};
use gs_sim_motor2d::{BLOB, Command, Flat, State, THRUST, Tunables};

/// The property names read and written.
struct Names {
    active: StringName,
    position: StringName,
    velocity: StringName,
    facing: StringName,
    radius: StringName,
    mass: StringName,
    admin: StringName,
    tick: StringName,
    shove: StringName,
    aim: StringName,
    reach: StringName,
    buttons: StringName,
    mode: StringName,
    max_speed: StringName,
    acceleration: StringName,
    friction: StringName,
    turn_authority: StringName,
    follow_aim: StringName,
    full_speed_reach: StringName,
    dead_reach: StringName,
    turn_rate: StringName,
    face_velocity: StringName,
    face_min_speed: StringName,
    boost_multiplier: StringName,
    boost_mass_cost: StringName,
    mass_rules: StringName,
    bounce_off_walls: StringName,
    restitution: StringName,
    base_radius: StringName,
    radius_exponent: StringName,
    base_speed_scale: StringName,
    speed_exponent: StringName,
    min_speed_scale: StringName,
    decay_per_second: StringName,
    decay_floor: StringName,
    bounds: StringName,
    obstacles: StringName,
    bounce: StringName,
}

impl Names {
    fn new() -> Self {
        Names {
            active: "active".into(),
            position: "position".into(),
            velocity: "velocity".into(),
            facing: "facing".into(),
            radius: "radius".into(),
            mass: "mass".into(),
            admin: "admin".into(),
            tick: "tick".into(),
            shove: "move".into(),
            aim: "aim".into(),
            reach: "reach".into(),
            buttons: "buttons".into(),
            mode: "mode".into(),
            max_speed: "max_speed".into(),
            acceleration: "acceleration".into(),
            friction: "friction".into(),
            turn_authority: "turn_authority".into(),
            follow_aim: "follow_aim".into(),
            full_speed_reach: "full_speed_reach".into(),
            dead_reach: "dead_reach".into(),
            turn_rate: "turn_rate".into(),
            face_velocity: "face_velocity".into(),
            face_min_speed: "face_min_speed".into(),
            boost_multiplier: "boost_multiplier".into(),
            boost_mass_cost: "boost_mass_cost".into(),
            mass_rules: "mass_rules".into(),
            bounce_off_walls: "bounce_off_walls".into(),
            restitution: "restitution".into(),
            base_radius: "base_radius".into(),
            radius_exponent: "radius_exponent".into(),
            base_speed_scale: "base_speed_scale".into(),
            speed_exponent: "speed_exponent".into(),
            min_speed_scale: "min_speed_scale".into(),
            decay_per_second: "decay_per_second".into(),
            decay_floor: "decay_floor".into(),
            bounds: "bounds".into(),
            obstacles: "obstacles".into(),
            bounce: "bounce".into(),
        }
    }

    /// Only what the mode uses is asked for; the rest stays 0.
    fn tunables(&self, from: &Gd<Object>) -> Option<Tunables> {
        let when = |used: bool, name: &StringName| {
            if used {
                read::<f64>(from, name)
            } else {
                Some(0.0)
            }
        };
        let mode: i64 = read(from, &self.mode)?;
        let follow_aim: bool = read(from, &self.follow_aim)?;
        let pointer = follow_aim || mode == BLOB;
        let pushed = mode != BLOB;
        let topdown = pushed && mode != THRUST;
        let face_velocity = mode != THRUST && read(from, &self.face_velocity)?;
        let bounce_off_walls: bool = read(from, &self.bounce_off_walls)?;
        let mass = match read::<Option<Gd<Object>>>(from, &self.mass_rules)? {
            Some(rules) => Some(self.rules(&rules)?),
            None => None,
        };
        Some(Tunables {
            mode,
            follow_aim,
            face_velocity,
            bounce_off_walls,
            max_speed: read(from, &self.max_speed)?,
            friction: read(from, &self.friction)?,
            boost_multiplier: read(from, &self.boost_multiplier)?,
            acceleration: when(pushed, &self.acceleration)?,
            turn_authority: when(topdown, &self.turn_authority)?,
            full_speed_reach: when(pointer, &self.full_speed_reach)?,
            dead_reach: when(pointer, &self.dead_reach)?,
            turn_rate: when(mode == THRUST, &self.turn_rate)?,
            face_min_speed: when(face_velocity, &self.face_min_speed)?,
            boost_mass_cost: when(!pushed, &self.boost_mass_cost)?,
            restitution: read(from, &self.restitution)?,
            mass,
        })
    }

    fn rules(&self, from: &Gd<Object>) -> Option<Rules> {
        Some(Rules {
            base_radius: read(from, &self.base_radius)?,
            radius_exponent: read(from, &self.radius_exponent)?,
            base_speed_scale: read(from, &self.base_speed_scale)?,
            speed_exponent: read(from, &self.speed_exponent)?,
            min_speed_scale: read(from, &self.min_speed_scale)?,
            decay_per_second: read(from, &self.decay_per_second)?,
            decay_floor: read(from, &self.decay_floor)?,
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
            reach: read(from, &self.reach)?,
            buttons: read(from, &self.buttons)?,
        })
    }

    fn state(&self, from: &Gd<Object>) -> Option<State> {
        Some(State {
            at: v2(read(from, &self.position)?),
            velocity: v2(read(from, &self.velocity)?),
            facing: read(from, &self.facing)?,
            radius: read(from, &self.radius)?,
            mass: read(from, &self.mass)?,
            admin: read(from, &self.admin)?,
        })
    }

    /// Writes what the tick changed.
    fn write(&self, to: &mut Gd<Object>, was: &State, now: &State, tick: i64) {
        to.set(&self.tick, &tick.to_variant());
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
    from.get(name).try_to::<T>().ok()
}

fn v2(v: Vector2) -> V2 {
    V2::new(v.x, v.y)
}

fn vector(v: V2) -> Vector2 {
    Vector2::new(v.x, v.y)
}

/// What every body of a call shares.
struct Ground {
    tunables: Tunables,
    flat: Option<Flat>,
    delta: f64,
    tick: i64,
    blocked: bool,
}

impl Ground {
    fn new(
        names: &Names,
        tunables: &Gd<Object>,
        body: Option<&Gd<Object>>,
        delta: f64,
        tick: i64,
    ) -> Option<Self> {
        Some(Ground {
            tunables: names.tunables(tunables)?,
            flat: match body {
                Some(body) => Some(names.flat(body)?),
                None => None,
            },
            delta,
            tick,
            blocked: false,
        })
    }

    fn step(&mut self, names: &Names, state: &mut Gd<Object>, command: &Gd<Object>) -> Option<()> {
        if !read::<bool>(state, &names.active)? {
            return Some(());
        }
        let command = names.command(command)?;
        let was = names.state(state)?;
        let mut now = was;
        self.blocked |= self
            .tunables
            .simulate(&mut now, &command, self.flat.as_ref(), self.delta);
        names.write(state, &was, &now, self.tick);
        Some(())
    }

    /// The script tells a flat body that blocked something how it reflects.
    fn leave(&self, names: &Names, body: Option<Gd<Object>>) {
        if let Some(mut body) = body.filter(|_| self.blocked) {
            body.set(&names.bounce, &self.tunables.bounce_off_walls.to_variant());
            body.set(&names.restitution, &self.tunables.restitution.to_variant());
        }
    }
}

/// The motor. It keeps nothing between calls but the property names.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMotor2D {
    names: Option<Names>,
}

#[godot_api]
impl GSSimMotor2D {
    /// One tick of one body; `body` is a `GS2DBodyFlat` or null. False, with nothing written, if something is unreadable.
    #[func]
    fn simulate(
        &mut self,
        state: Gd<Object>,
        command: Gd<Object>,
        tunables: Gd<Object>,
        body: Option<Gd<Object>>,
        delta: f64,
        tick: i64,
    ) -> bool {
        crate::calls::hit("GSSimMotor2D.simulate");
        let names = self.names.get_or_insert_with(Names::new);
        let mut state = state;
        let done = Ground::new(names, &tunables, body.as_ref(), delta, tick).and_then(|mut g| {
            g.step(names, &mut state, &command)?;
            g.leave(names, body);
            Some(())
        });
        done.is_some()
    }

    /// One tick of each state under the command at its index. Answers how many, from the front, are done: the
    /// script does the rest, starting with the first it could not read (a null state or command is one).
    #[func]
    fn simulate_all(
        &mut self,
        states: AnyArray,
        commands: AnyArray,
        tunables: Gd<Object>,
        body: Option<Gd<Object>>,
        delta: f64,
        tick: i64,
    ) -> i64 {
        crate::calls::hit("GSSimMotor2D.simulate_all");
        let names = self.names.get_or_insert_with(Names::new);
        let Some(mut ground) = Ground::new(names, &tunables, body.as_ref(), delta, tick) else {
            return 0;
        };
        let mut done = 0;
        for (state, command) in states.iter_shared().zip(commands.iter_shared()) {
            let (Ok(mut state), Ok(command)) =
                (state.try_to::<Gd<Object>>(), command.try_to::<Gd<Object>>())
            else {
                break;
            };
            if ground.step(names, &mut state, &command).is_none() {
                break;
            }
            done += 1;
        }
        ground.leave(names, body);
        done
    }
}
