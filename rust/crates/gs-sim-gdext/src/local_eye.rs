//! `GSSimLocalEye`: the eye of the player a client looks out of, once a frame. It takes the drawn state from the
//! controller (whose `render_state` a game may override), lays the client's view and correction over it, holds back a
//! stair step just taken, puts the view node there, and tells the camera of a landing when the eye is down.

use crate::killcam_rows;
use crate::killview_roster::names;
use crate::player_controller::controller_draw::render_state_at;
use crate::roster_tick::{field, put, vec3};
use godot::classes::{Engine, Node3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_motor::cols::MODE;
use gs_sim_present::stair_eye::{Landing, Stair, StairEye, Tick};

names! {
    // A player.
    controller, camera_motion, view, drawn_alpha, view_now, drawn_offset, step_smooth_time, _position_two_back,
    // Its controller, motor and states.
    state, motor, tunables, _f, tick, position, yaw, pitch, max_slope_angle, step_height,
    // What stays a script's own.
    eye_height, note_landing,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLocalEye {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = killcam_rows::Names::new())]
    rows: killcam_rows::Names,
    stairs: StairEye,
    landing: Landing,
}

#[godot_api]
impl GSSimLocalEye {
    /// One frame of [param player]'s eye. Returns the state it is drawn in; the controller's own state is never moved.
    #[func]
    pub(crate) fn frame(&mut self, player: Gd<Object>, delta: f64) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimLocalEye.frame");
        let k = &self.k;
        let controller: Gd<Object> = field(&player, &k.controller)?;
        let state: Gd<Object> = field(&controller, &k.state)?;
        let alpha: f64 = field(&player, &k.drawn_alpha)?;
        let before: Vector3 = crate::fps_state::previous_position(&controller)?;
        let mut drawn = self.drawn_state(&player, &controller, &state, alpha, before)?;

        let look = player.get(&k.view_now).try_to::<Vector2>().ok();
        let offset: Vector3 = field(&player, &k.drawn_offset)?;
        if look.is_some() || offset != Vector3::ZERO {
            if drawn == state {
                drawn = crate::fps_state::duplicate(&drawn)?;
            }
            let at: Vector3 = field(&drawn, &k.position)?;
            put(&mut drawn, &k.position, at + offset);
            if let Some(look) = look {
                put(&mut drawn, &k.yaw, f64::from(look.x));
                put(&mut drawn, &k.pitch, f64::from(look.y));
            }
        }

        let cols: PackedFloat64Array = field(&state, &k._f)?;
        let cols = cols.as_slice();
        if cols.len() <= MODE {
            return None;
        }
        let now = vec3(cols, 0);
        let tick: i64 = field(&state, &k.tick)?;
        if let Some(mut view) = field::<Gd<Node3D>>(&player, &k.view) {
            let mut eye = eye_at(&player, &controller, &drawn, k)?;
            let at = Tick {
                tick,
                grounded: cols[MODE] == 0.0,
                before: to_vec3(before),
                now: to_vec3(now),
            };
            eye.y -= self.held_step(&player, &controller, at, alpha, delta)? as f32;
            view.set_global_position(eye);
        }

        let k = &self.k;
        if let Some(mut motion) = field::<Gd<Object>>(&player, &k.camera_motion) {
            let at: Vector3 = field(&drawn, &k.position)?;
            if let Some(impact) = self.landing.take(at.y, now.y, tick) {
                motion.call(&k.note_landing, &[impact.to_variant()]);
            }
        }
        Some(drawn)
    }

    /// A landing of [param impact] on [param tick], told to the camera when the drawn eye reaches the floor.
    #[func]
    fn land(&mut self, impact: f64, tick: i64) {
        crate::calls::hit("GSSimLocalEye.land");
        self.landing.note(impact, tick);
    }

    /// A spawn or a teleport at [param tick]: nothing is carried over it.
    #[func]
    fn forget(&mut self, tick: i64) {
        crate::calls::hit("GSSimLocalEye.forget");
        self.stairs.forget(tick);
        self.landing.forget();
    }

    /// How far under its body the eye is held for a stair step, metres.
    #[func]
    fn offset(&self) -> f64 {
        crate::calls::hit("GSSimLocalEye.offset");
        self.stairs.offset()
    }

    /// Where [param player] is drawn between two ticks; where it stands when that cannot be read.
    #[func]
    pub(crate) fn drawn_position(&self, player: Gd<Object>) -> Vector3 {
        crate::calls::hit("GSSimLocalEye.drawn_position");
        let at = || {
            let controller: Gd<Object> = field(&player, &self.k.controller)?;
            let state: Gd<Object> = field(&controller, &self.k.state)?;
            let now: Vector3 = crate::fps_state::field(&state, "position")?;
            killcam_rows::drawn(&self.rows, &player, &controller, now)
        };
        at().unwrap_or_else(|| {
            let node = player.clone().try_cast::<Node3D>();
            node.map_or(Vector3::ZERO, |n| n.get_global_position())
        })
    }
}

impl GSSimLocalEye {
    /// The controller's state at `alpha`, carried past its last two ticks when `alpha` lies outside them.
    fn drawn_state(
        &self,
        player: &Gd<Object>,
        controller: &Gd<Object>,
        state: &Gd<Object>,
        alpha: f64,
        before: Vector3,
    ) -> Option<Gd<Object>> {
        let k = &self.k;
        if alpha.is_nan() {
            return render_state_at(controller.clone(), None).try_to().ok();
        }
        let within = Some(alpha.clamp(0.0, 1.0));
        let mut drawn: Gd<Object> = render_state_at(controller.clone(), within).try_to().ok()?;
        // A controller that does not blend hands back its state itself; never move that.
        if (0.0..=1.0).contains(&alpha) || drawn == *state {
            return Some(drawn);
        }
        let at: Vector3 = field(&drawn, &k.position)?;
        if alpha > 1.0 {
            let past = at + (at - before) * (alpha - 1.0).min(1.0) as f32;
            put(&mut drawn, &k.position, past);
        } else {
            let two_back: Vector3 = field(player, &k._position_two_back)?;
            if two_back.is_finite() {
                let past = killcam_rows::lerp(two_back, at, (alpha + 1.0).max(0.0));
                put(&mut drawn, &k.position, past);
            }
        }
        Some(drawn)
    }

    fn held_step(
        &mut self,
        player: &Gd<Object>,
        controller: &Gd<Object>,
        at: Tick,
        alpha: f64,
        delta: f64,
    ) -> Option<f64> {
        let k = &self.k;
        let smooth: f64 = field(player, &k.step_smooth_time)?;
        let Some(tunables) = field::<Gd<Object>>(controller, &k.tunables).filter(|_| smooth > 0.0)
        else {
            return Some(0.0);
        };
        let stair = Stair {
            max_slope: field::<f64>(&tunables, &k.max_slope_angle)?.to_radians(),
            step_height: field(&tunables, &k.step_height)?,
        };
        let alpha = if alpha.is_nan() {
            Engine::singleton().get_physics_interpolation_fraction()
        } else {
            alpha
        };
        Some(self.stairs.frame(at, stair, alpha, smooth, delta))
    }
}

fn eye_at(
    player: &Gd<Object>,
    controller: &Gd<Object>,
    drawn: &Gd<Object>,
    k: &Names,
) -> Option<Vector3> {
    if let Some(motor) = field::<Gd<Object>>(controller, &k.motor) {
        return crate::script_answers::eye(&motor, drawn);
    }
    let height: f64 = ask(&mut player.clone(), &k.eye_height, &[])?;
    Some(field::<Vector3>(drawn, &k.position)? + Vector3::new(0.0, height as f32, 0.0))
}

fn ask<T: FromGodot>(of: &mut Gd<Object>, name: &StringName, args: &[Variant]) -> Option<T> {
    of.call(name, args).try_to_relaxed().ok()
}

fn to_vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
