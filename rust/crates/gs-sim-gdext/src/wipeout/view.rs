//! `GSSimWipeoutView`: what a Wipeout client draws and presses every frame: the buttons put onto a sampled command,
//! the drawn gun's command, the camera on the player's own eye, and the parts of a course that turn or wave.

use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, ShaderMaterial};
use godot::prelude::*;

type Obj = Gd<Object>;

/// `GSFpsCommand.BUTTON_USER_0..2` against `GSWeaponCommand.BUTTON_ATTACK`, `_ALT` and `_RELOAD`.
const BUTTONS: [(i64, i64); 3] = [(1 << 5, 1 << 0), (1 << 6, 1 << 1), (1 << 7, 1 << 2)];
/// `GSFpsState.Mode.AIR`.
const AIR: i64 = 1;
/// How fast a pickup turns, in radians a second.
const PICKUP_TURN: f64 = 1.6;

struct Names {
    buttons: StringName,
    yaw: StringName,
    pitch: StringName,
    slot: StringName,
    controller: StringName,
    state: StringName,
    render_state: StringName,
    position: StringName,
    velocity: StringName,
    mode: StringName,
    crouch_fraction: StringName,
    excite: StringName,
}

impl Default for Names {
    fn default() -> Self {
        Self {
            buttons: "buttons".into(),
            yaw: "yaw".into(),
            pitch: "pitch".into(),
            slot: "slot".into(),
            controller: "controller".into(),
            state: "state".into(),
            render_state: "render_state".into(),
            position: "position".into(),
            velocity: "velocity".into(),
            mode: "mode".into(),
            crouch_fraction: "crouch_fraction".into(),
            excite: "excite".into(),
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWipeoutView {
    n: Names,
}

#[godot_api]
impl GSSimWipeoutView {
    /// Writes the trigger, the second trigger and the reload key onto [param command], and leaves its other buttons.
    #[func]
    pub(super) fn stamp(&self, command: Option<Obj>, fire: bool, alt: bool, reload: bool) {
        crate::calls::hit("GSSimWipeoutView.stamp");
        let Some(mut command) = command else {
            return;
        };
        let mut buttons: i64 = field(&command, &self.n.buttons).unwrap_or(0);
        for ((key, _), down) in BUTTONS.iter().zip([fire, alt, reload]) {
            if down {
                buttons |= key;
            } else {
                buttons &= !key;
            }
        }
        put(&mut command, &self.n.buttons, buttons);
    }

    /// Fills [param gun] (a `GSWeaponCommand`) from the pressed [param command] and answers its buttons. Without a
    /// command nothing is pressed.
    #[func]
    pub(super) fn gun(&self, command: Option<Obj>, mut gun: Obj, slot: i64) -> i64 {
        crate::calls::hit("GSSimWipeoutView.gun");
        let (mut buttons, mut yaw, mut pitch) = (0i64, 0.0f64, 0.0f64);
        if let Some(command) = command {
            let pressed: i64 = field(&command, &self.n.buttons).unwrap_or(0);
            for (key, does) in BUTTONS {
                if pressed & key != 0 {
                    buttons |= does;
                }
            }
            yaw = field(&command, &self.n.yaw).unwrap_or(0.0);
            pitch = field(&command, &self.n.pitch).unwrap_or(0.0);
        }
        put(&mut gun, &self.n.buttons, buttons);
        put(&mut gun, &self.n.yaw, yaw);
        put(&mut gun, &self.n.pitch, pitch);
        put(&mut gun, &self.n.slot, slot);
        buttons
    }

    /// Puts [param rig] on [param player]'s eye for this frame: the look plus the weapon's [param punch] in degrees,
    /// and the drawn position between two ticks [param height] up. Answers `[yaw, pitch, speed, on foot, crouched]`,
    /// or nothing without a controller.
    #[func]
    pub(super) fn eye(
        &self,
        mut rig: Gd<Node3D>,
        player: Obj,
        punch: Vector2,
        height: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimWipeoutView.eye");
        let Some(mut controller) = field::<Obj>(&player, &self.n.controller) else {
            return PackedFloat64Array::new();
        };
        let Some(state) = field::<Obj>(&controller, &self.n.state) else {
            return PackedFloat64Array::new();
        };
        let yaw: f64 = crate::fps_state::field(&state, "yaw").unwrap_or(0.0);
        let pitch: f64 = field(&state, &self.n.pitch).unwrap_or(0.0);
        rig.set_rotation(Vector3::new(
            (pitch.to_radians() + f64::from(punch.x).to_radians()) as f32,
            (yaw.to_radians() + f64::from(punch.y).to_radians()) as f32,
            0.0,
        ));
        let drawn = crate::rounds::render_state(controller, &self.n.render_state).try_to::<Obj>();
        if let Some(at) = drawn
            .ok()
            .and_then(|drawn| field::<Vector3>(&drawn, &self.n.position))
        {
            rig.set_global_position(at + Vector3::new(0.0, height as f32, 0.0));
        }
        let velocity: Vector3 =
            crate::fps_state::field(&state, "velocity").unwrap_or(Vector3::ZERO);
        let speed = Vector2::new(velocity.x, velocity.z).length();
        let mode: i64 = crate::fps_state::field(&state, "mode").unwrap_or(0);
        let crouch: f64 = crate::fps_state::field(&state, "crouch_fraction").unwrap_or(0.0);
        PackedFloat64Array::from([
            yaw,
            pitch,
            f64::from(speed),
            f64::from(u8::from(mode != AIR)),
            f64::from(u8::from(crouch > 0.5)),
        ])
    }

    /// Turns every pickup on the floor by a frame.
    #[func]
    pub(super) fn spin(&self, pickups: AnyDictionary, delta: f64) {
        crate::calls::hit("GSSimWipeoutView.spin");
        for (_, holder) in pickups.iter_shared() {
            if let Ok(mut holder) = holder.try_to::<Gd<Node3D>>() {
                holder.rotate_y((delta * PICKUP_TURN) as f32);
            }
        }
    }

    /// The crowd's jumping and the flags' waving at [param seconds] on the client's own clock.
    #[func]
    pub(super) fn crowd(
        &self,
        materials: AnyArray,
        flags: AnyArray,
        excitement: f64,
        seconds: f64,
    ) {
        crate::calls::hit("GSSimWipeoutView.crowd");
        let excitement = excitement.to_variant();
        for material in materials.iter_shared() {
            if let Ok(mut material) = material.try_to::<Gd<ShaderMaterial>>() {
                material.set_shader_parameter(&self.n.excite, &excitement);
            }
        }
        for (index, flag) in flags.iter_shared().enumerate() {
            if let Ok(mut flag) = flag.try_to::<Gd<Node3D>>() {
                let mut turn = flag.get_rotation();
                turn.y = (0.35 * (seconds * 2.3 + index as f64 * 0.9).sin()) as f32;
                flag.set_rotation(turn);
            }
        }
    }
}
