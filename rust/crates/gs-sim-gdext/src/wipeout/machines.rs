//! What a course's machines did between two drawn frames, for the sounds they make: an arm sweeping past the
//! listener, a hammer through the bottom of its swing, a ram arriving, a tile starting to shake, a fall opening.
//! Nothing is sent for these: each is the obstacle's own formula at this frame's time against the last frame's.

use crate::course::GSSimCourseDeck;
use crate::hazards::GSSimHazards;
use godot::prelude::*;
use gs_sim_hazards::{Hazard, Kind, fall_on, pusher_extension};
use gs_sim_math::{Vec3, Xform};
use std::f64::consts::TAU;

const WHOOSH: f32 = 0.0;
const RAM: f32 = 1.0;
const TILE: f32 = 2.0;
const FALL: f32 = 3.0;

/// How near the ears a machine has to be to be asked anything, in metres.
const EARSHOT: f64 = 30.0;
/// How far outside an arm's own length it is still heard sweeping past, in metres.
const WHOOSH_REACH: f64 = 7.0;
/// A longer step than this is a jump in time (a new stage, a reconnect, a pause), not a sweep.
const JUMP_SECONDS: f64 = 0.25;

const UP: Vec3 = Vec3 {
    x: 0.0,
    y: 1.0,
    z: 0.0,
};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWipeoutMachines {
    /// The course time last looked at, or a negative before the first.
    #[init(val = -1.0)]
    before: f64,
}

#[godot_api]
impl GSSimWipeoutMachines {
    /// Forgets the last frame's time, so the next one is a first frame.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimWipeoutMachines.reset");
        self.before = -1.0;
    }

    /// Everything heard from [param listener] since the last call, as `(x, y, z, kind)`: 0 a whoosh, 1 a ram,
    /// 2 a tile, 3 a fall. The first call and a jump in time only remember the time.
    #[func]
    pub(super) fn hear(
        &mut self,
        hazards: Option<Gd<GSSimHazards>>,
        deck: Option<Gd<GSSimCourseDeck>>,
        now: f64,
        listener: Vector3,
    ) -> PackedVector4Array {
        crate::calls::hit("GSSimWipeoutMachines.hear");
        let before = std::mem::replace(&mut self.before, now);
        let mut out = PackedVector4Array::new();
        if before < 0.0 || now <= before || now - before > JUMP_SECONDS {
            return out;
        }
        let ears = Vec3::new(listener.x, listener.y, listener.z);
        let mut push = |at: Vec3, kind: f32| out.push(Vector4::new(at.x, at.y, at.z, kind));
        if let Some(hazards) = &hazards {
            for hazard in &hazards.bind().table.hazards {
                heard(hazard, before, now, ears, &mut push);
            }
        }
        if let Some(deck) = &deck {
            for at in deck.bind().tiles_warned(before, now, ears, EARSHOT) {
                push(at, TILE);
            }
        }
        out
    }
}

fn near(at: Vec3, ears: Vec3) -> bool {
    f64::from(at.distance_to(ears)) <= EARSHOT
}

fn heard(h: &Hazard, before: f64, now: f64, ears: Vec3, push: &mut impl FnMut(Vec3, f32)) {
    match &h.kind {
        Kind::Spinner {
            arm_height,
            arm_length,
            arms,
            phase,
            speed,
            ..
        } => {
            let hub = h.frame.xform(Vec3::new(0.0, *arm_height as f32, 0.0));
            let mut to = ears - hub;
            to.y = 0.0;
            let far = f64::from(to.length());
            let length = *arm_length;
            if !(0.01..=length + WHOOSH_REACH).contains(&far) {
                return;
            }
            let count = (*arms).max(1);
            let pointing = |t: f64, arm: i64| {
                let angle = (*phase + *speed * t).to_radians() + TAU * arm as f64 / count as f64;
                let turn = Xform::from_axis_angle(UP, angle as f32);
                let mut d = h
                    .frame
                    .basis_xform(turn.basis_xform(Vec3::new(1.0, 0.0, 0.0)));
                d.y = 0.0;
                d.normalized()
            };
            for arm in 0..count {
                let (was, is) = (pointing(before, arm), pointing(now, arm));
                // The side the listener is on changed, on the arm's own half of the circle.
                if (was.cross(to).y > 0.0) != (is.cross(to).y > 0.0) && is.dot(to) > 0.0 {
                    push(hub + to.normalized().scale(far.min(length)), WHOOSH);
                }
            }
        }
        Kind::Pendulum {
            length,
            swing,
            period,
            phase,
            ..
        } => {
            let bottom = h.frame.xform(Vec3::new(0.0, -(*length as f32), 0.0));
            let side = |t: f64| *swing * (TAU * (t / *period + *phase)).sin() >= 0.0;
            if near(bottom, ears) && side(before) != side(now) {
                push(bottom, WHOOSH);
            }
        }
        Kind::Pusher {
            yaw,
            reach,
            period,
            phase,
            duty,
            ..
        } => {
            let out = |t: f64| pusher_extension(*period, *phase, *duty, t);
            let extension = out(now);
            if out(before) < 0.999 && extension >= 0.999 {
                let at = yaw.xform(Vec3::new(0.0, 0.0, -(extension * *reach) as f32));
                if near(at, ears) {
                    push(at, RAM);
                }
            }
        }
        Kind::Fall {
            period,
            phase,
            duty,
            ..
        } => {
            let on = |t: f64| fall_on(*period, *phase, *duty, t);
            if near(h.frame.origin, ears) && !on(before) && on(now) {
                push(h.frame.origin, FALL);
            }
        }
    }
}
