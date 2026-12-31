//! `GSSimNpcDrive`: what a driven body reads off the `GSNpcDrive` that holds it, each tick.

use godot::prelude::*;

use crate::names::{names, read, write};

names!(Keys { pressed = "_pressed", move_ = "move", yaw });

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn wish(drive: &Gd<Object>) -> Vector3 {
    KEYS.with(|k| {
        let hands: Vector2 = read(drive, &k.move_);
        let yaw: f64 = read(drive, &k.yaw);
        Basis::from_axis_angle(Vector3::UP, yaw as f32) * Vector3::new(hands.x, 0.0, -hands.y)
    })
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcDrive {}

#[godot_api]
impl GSSimNpcDrive {
    /// The buttons pressed since the last call, then forgotten.
    #[func]
    fn take_pressed(&self, mut drive: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNpcDrive.take_pressed");
        KEYS.with(|k| {
            let pressed = read(&drive, &k.pressed);
            if pressed != 0 {
                write(&mut drive, &k.pressed, 0_i64);
            }
            pressed
        })
    }

    /// The world-space direction of `move` for the holder's facing.
    #[func]
    fn direction(&self, drive: Gd<Object>) -> Vector3 {
        crate::calls::hit("GSSimNpcDrive.direction");
        wish(&drive)
    }

    /// [method direction] at [param speed].
    #[func]
    fn wish_velocity(&self, drive: Gd<Object>, speed: f64) -> Vector3 {
        crate::calls::hit("GSSimNpcDrive.wish_velocity");
        wish(&drive) * speed as f32
    }
}
