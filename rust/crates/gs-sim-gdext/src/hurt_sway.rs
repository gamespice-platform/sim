//! `GSSimHurtSway`: the sway of the gun in your hands after a hit, stepped and written to the view model in one call a
//! frame while it moves (`gs_sim_present::sway`).

use godot::prelude::*;
use gs_sim_present::sway::{Sway, SwayRules};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHurtSway {
    spring: Sway,
}

#[godot_api]
impl GSSimHurtSway {
    /// Knocks the gun for [param amount] of damage; [param side] is 1 for a shove to the right, -1 to the left. The
    /// server's `fc_hurt_sway`, `_degrees`, `_sec` and `_aimed` hold until the next hit. False when nothing moves.
    #[func]
    fn push(
        &mut self,
        amount: f64,
        side: f64,
        sway: f64,
        degrees: f64,
        seconds: f64,
        aimed: f64,
    ) -> bool {
        crate::calls::hit("GSSimHurtSway.push");
        let rules = SwayRules {
            sway,
            degrees,
            seconds,
            aimed,
        };
        self.spring.push(amount, side, rules)
    }

    /// One frame: the spring moves on ([param alive] false drops it at once) and [param model] turns by it and by
    /// [param stun] degrees, the sights [param aim] of the way up. False once the spring is at rest.
    #[func]
    fn step(
        &mut self,
        delta: f64,
        alive: bool,
        model: Option<Gd<Node3D>>,
        aim: f64,
        scoped: bool,
        stun: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimHurtSway.step");
        let moving = alive && self.spring.step(delta);
        if !moving {
            self.spring.rest();
        }
        if let Some(mut model) = model {
            let t = self.spring.turn(aim, scoped);
            let turn = |a: f32, b: f32| f64::from(a + b).to_radians() as f32;
            model.set_rotation(Vector3::new(
                turn(t.x, stun.x),
                turn(t.y, stun.y),
                turn(t.z, stun.z),
            ));
        }
        moving
    }
}
