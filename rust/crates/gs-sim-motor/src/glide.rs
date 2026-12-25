//! A gliding mode's whole tick (a game's parachute: `GSFpsMoveMode` kind with a slow sink and steering),
//! spelled operation for operation so that a native tick and the script agree to the bit.
//!
//! The script stays the specification and the fallback. The motor sends a glide tail of [`TAIL_LEN`]
//! values: kind, mode id, descent speed, brake, steer speed, steer acceleration, hold flag.

use crate::crouch::move_toward;
use crate::slide::Mover;
use crate::swim::{limit_length, move_and_slide, view_basis};
use crate::tick::{self, AIR, GROUND, State, TickCounters, TickTun};
use crate::{Space, Vec3};

/// `GSFpsCommand.BUTTON_JUMP`.
const BUTTON_JUMP: i64 = 1;
/// The tail's first value for a gliding mode (swim is 1, ladder 2).
pub const KIND_GLIDE: f64 = 3.0;
/// Values in the tail.
pub const TAIL_LEN: usize = 7;

/// The gliding mode's id and tunables, as the tail sends them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlideTun {
    pub mode_id: i64,
    pub descent_speed: f64,
    pub brake: f64,
    pub steer_speed: f64,
    pub steer_accel: f64,
    /// Jump must stay held, or the mode lets go.
    pub require_hold: bool,
}

impl GlideTun {
    /// The glide tail at the start of `p`, or none where `p` holds no whole one.
    pub fn read(p: &[f64]) -> Option<Self> {
        if p.len() < TAIL_LEN || p[0] != KIND_GLIDE {
            return None;
        }
        Some(Self {
            mode_id: p[1] as i64,
            descent_speed: p[2],
            brake: p[3],
            steer_speed: p[4],
            steer_accel: p[5],
            require_hold: p[6] != 0.0,
        })
    }
}

/// `Vector3.move_toward` with `real_t` components.
fn move_toward_vec(from: Vec3, to: Vec3, delta: f32) -> Vec3 {
    let vd = Vec3::new(to.x - from.x, to.y - from.y, to.z - from.z);
    let len = vd.length();
    if len <= delta || len < 0.00001 {
        return to;
    }
    Vec3::new(
        from.x + vd.x / len * delta,
        from.y + vd.y / len * delta,
        from.z + vd.z / len * delta,
    )
}

/// One glider's tick after the motor's head. True where the slide ran out (`stuck_ticks += 1`).
#[allow(clippy::too_many_arguments)]
pub fn tick<S: Space>(
    mover: &mut Mover<'_, S>,
    s: &mut State,
    t: &GlideTun,
    tt: &TickTun,
    c: &mut TickCounters,
    yaw: f64,
    buttons: i64,
    move_x: f64,
    move_y: f64,
    delta: f64,
) -> bool {
    if t.require_hold && buttons & BUTTON_JUMP == 0 {
        s.mode = AIR;
        return move_and_slide(mover, s, delta);
    }
    let (forward, right) = view_basis(yaw, 0.0);
    let keys = right.scale(move_x) + forward.scale(move_y);
    let wish = limit_length(keys, 1.0).scale(t.steer_speed);
    let flat = move_toward_vec(
        Vec3::new(s.velocity.x, 0.0, s.velocity.z),
        wish,
        (t.steer_accel * delta) as f32,
    );
    let sink = move_toward(s.velocity.y as f64, -t.descent_speed, t.brake * delta);
    s.velocity = Vec3::new(flat.x, sink as f32, flat.z);
    let ran_out = move_and_slide(mover, s, delta);
    if s.velocity.y <= 0.0 {
        tick::categorise(mover, s, tt, c);
        if s.mode != GROUND {
            s.mode = t.mode_id;
        }
    }
    ran_out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_a_whole_glide_tail() {
        let p = [KIND_GLIDE, 5.0, 3.6, 26.0, 5.5, 8.0, 1.0];
        let t = GlideTun::read(&p).unwrap();
        assert_eq!(t.mode_id, 5);
        assert!(t.require_hold);
        assert!(GlideTun::read(&p[..6]).is_none());
        let mut other = p;
        other[0] = 2.0;
        assert!(GlideTun::read(&other).is_none());
    }

    #[test]
    fn move_toward_stops_on_the_target() {
        let to = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(move_toward_vec(Vec3::default(), to, 2.0), to);
        assert_eq!(
            move_toward_vec(Vec3::default(), to, 0.25),
            Vec3::new(0.25, 0.0, 0.0)
        );
    }
}
