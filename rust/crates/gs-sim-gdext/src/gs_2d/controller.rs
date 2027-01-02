//! `GS2DController`: its ticks out of a frame's time, one tick, and the node put where the state is.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::Node2D;
use godot::prelude::*;

use super::grid;
use crate::motor2d;
use crate::names::{held, names, read, write};

const LOCAL: i64 = 0;
const COMMANDED: i64 = 1;
const REMOTE: i64 = 2;
/// `GS2DTunables.Mode.THRUST`.
const THRUST: i64 = 1;

names!(Keys {
    started = "_started",
    drive,
    accumulator = "_accumulator",
    tick_rate,
    max_catchup_ticks,
    tick = "_tick",
    state,
    motor,
    arena,
    grid,
    sampler,
    current_command,
    last_command = "_last_command",
    replaying = "_replaying",
    entity_id,
    tunables,
    mode,
    face_velocity,
    position,
    velocity,
    facing,
    radius,
    mass,
    mass_changed,
    collided,
    simulated,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

pub(super) fn step(controller: &Gd<Node2D>, delta: f64) {
    KEYS.with(|keys| {
        let mut at = controller.clone().upcast::<Object>();
        if !read::<bool>(&at, &keys.started) {
            return;
        }
        match read::<i64>(&at, &keys.drive) {
            REMOTE => return publish(controller),
            // Stepped by whoever owns the tick.
            COMMANDED => return,
            _ => {}
        }
        let mut left = read::<f64>(&at, &keys.accumulator) + delta;
        let rate: i64 = read(&at, &keys.tick_rate);
        if rate <= 0 {
            return;
        }
        let whole = 1.0 / rate as f64;
        // Bounded, so a long stall is not a second of simulation in one frame.
        let mut budget: i64 = read(&at, &keys.max_catchup_ticks);
        while left >= whole && budget > 0 {
            left -= whole;
            budget -= 1;
            let next = read::<i64>(&at, &keys.tick) + 1;
            write(&mut at, &keys.tick, next);
            // A listener may free the controller.
            tick(controller, next, whole);
            if !at.is_instance_valid() {
                return;
            }
        }
        write(
            &mut at,
            &keys.accumulator,
            if budget == 0 { 0.0 } else { left },
        );
    });
}

pub(super) fn tick(controller: &Gd<Node2D>, tick: i64, delta: f64) {
    KEYS.with(|keys| {
        let mut at = controller.clone().upcast::<Object>();
        let drive: i64 = read(&at, &keys.drive);
        if !read::<bool>(&at, &keys.started) || drive == REMOTE {
            return;
        }
        let (Some(state), Some(motor)) = (
            held::<Object>(&at, &keys.state),
            held::<Object>(&at, &keys.motor),
        ) else {
            return;
        };
        let mut command = held::<Object>(&at, &keys.current_command);
        if command.is_none()
            && drive == LOCAL
            && let Some(mut sampler) = held::<Object>(&at, &keys.sampler)
        {
            command = super::sampler::sample(&mut sampler, delta);
        }
        // A dropped packet reads as the key still held, not as let go.
        let Some(command) = command
            .or_else(|| held(&at, &keys.last_command))
            .or_else(|| motor2d::empty_command(&motor).try_to().ok())
        else {
            return;
        };
        let mass: f64 = read(&state, &keys.mass);
        let from: Vector2 = read(&state, &keys.position);

        motor2d::tick(&motor, &state, &command, delta, tick);

        let last = crate::command_copy::of(&command);
        at.set(&keys.last_command, &last);
        at.set(&keys.current_command, &Variant::nil());

        let to: Vector2 = read(&state, &keys.position);
        let id: i64 = read(&at, &keys.entity_id);
        if id != 0
            && let Some(arena) = held::<Object>(&at, &keys.arena)
            && let Some(bodies) = held::<Object>(&arena, &keys.grid)
        {
            grid::place(&bodies, id, to, read(&state, &keys.radius));
        }
        publish(controller);

        if !read::<bool>(&at, &keys.replaying) {
            let now: f64 = read(&state, &keys.mass);
            if !godot::global::is_equal_approx(mass, now) {
                at.emit_signal(&keys.mass_changed, &[mass.to_variant(), now.to_variant()]);
            }
            // A move shorter than the velocity asked for is the only evidence of a hit a body reports.
            let wanted = f64::from(read::<Vector2>(&state, &keys.velocity).length()) * delta;
            if wanted > 0.01 && f64::from(from.distance_to(to)) < wanted * 0.5 {
                let normal = (to - from).normalized_or_zero();
                at.emit_signal(&keys.collided, &[normal.to_variant()]);
            }
        }
        if at.is_instance_valid() {
            at.emit_signal(&keys.simulated, &[tick.to_variant(), state.to_variant()]);
        }
    });
}

pub(super) fn publish(controller: &Gd<Node2D>) {
    KEYS.with(|keys| {
        let mut node = controller.clone();
        let at = controller.clone().upcast::<Object>();
        let Some(state) = held::<Object>(&at, &keys.state) else {
            return;
        };
        node.set_global_position(read(&state, &keys.position));
        // A body that faces nothing keeps the rotation its game gave it.
        let turns = held::<Object>(&at, &keys.tunables).is_none_or(|with| {
            read::<bool>(&with, &keys.face_velocity) || read::<i64>(&with, &keys.mode) == THRUST
        });
        if turns {
            node.set_rotation(read::<f64>(&state, &keys.facing) as f32);
        }
    });
}

/// Every field of a `GS2DState`.
const STATE: [&str; 9] = [
    "position", "velocity", "facing", "radius", "mass", "active", "flags", "admin", "tick",
];

/// A received state over the controller's own: the node put there, and its body in the grid.
pub(super) fn apply_state(controller: &Gd<Node2D>, remote: &Gd<Object>) {
    KEYS.with(|keys| {
        let at = controller.clone().upcast::<Object>();
        let Some(mut state) = held::<Object>(&at, &keys.state) else {
            return;
        };
        for field in STATE {
            state.set(field, &remote.get(field));
        }
        publish(controller);
        let id: i64 = read(&at, &keys.entity_id);
        if id != 0
            && let Some(arena) = held::<Object>(&at, &keys.arena)
            && let Some(bodies) = held::<Object>(&arena, &keys.grid)
        {
            let to = read(&state, &keys.position);
            grid::place(&bodies, id, to, read(&state, &keys.radius));
        }
    });
}

#[derive(GodotClass)]
#[class(base=Node2D,init,tool)]
pub struct GSSim2DControllerNode {
    base: Base<Node2D>,
}

#[godot_api]
impl INode2D for GSSim2DControllerNode {
    fn physics_process(&mut self, delta: f64) {
        if godot::classes::Engine::singleton().is_editor_hint() {
            return;
        }
        let controller = self.to_gd().upcast::<Node2D>();
        let _free = self.base_mut();
        step(&controller, delta);
    }
}
