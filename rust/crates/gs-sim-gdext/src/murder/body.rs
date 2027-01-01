//! What `MmPlayer` answers about its own body, without a script call unless a subclass answers for itself.

use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `MmPlayer.EYE_HEIGHT` and what it falls to in a full crouch.
const EYE: f64 = 1.6;
const EYE_CROUCHED: f64 = 0.8;

static PLAYER: Stock = Stock::new(
    "mm_player.gd",
    &["is_alive", "eye_position", "aim_direction"],
);

/// The eye's height over the feet.
pub(super) fn eye_height(player: &mut Obj, state: &Obj) -> f64 {
    if PLAYER.own(player) & 2 != 0 {
        let eye: Vector3 = player.call("eye_position", &[]).to();
        return f64::from(eye.y - state.get("position").to::<Vector3>().y);
    }
    stock_eye_height(state)
}

pub(super) fn stock_eye_height(state: &Obj) -> f64 {
    let crouch = crate::fps_state::value::<f64>(state, "crouch_fraction");
    if crouch > 0.0 {
        EYE + (EYE_CROUCHED - EYE) * crouch
    } else {
        EYE
    }
}

pub(super) fn alive(player: &mut Obj) -> bool {
    if PLAYER.own(player) & 1 != 0 {
        return player.call("is_alive", &[]).booleanize();
    }
    stock_alive(player)
}

pub(super) fn stock_alive(player: &Obj) -> bool {
    obj(player, "health").is_none_or(|health| health.get("alive").booleanize())
}

/// The unit vector somebody looks along.
pub(super) fn aim(player: &mut Obj, state: &Obj) -> Vector3 {
    if PLAYER.own(player) & 4 != 0 {
        return player.call("aim_direction", &[]).to();
    }
    stock_aim(state)
}

pub(super) fn stock_aim(state: &Obj) -> Vector3 {
    -Basis::from_euler(
        EulerOrder::YXZ,
        Vector3::new(
            num(state, "pitch").to_radians() as f32,
            crate::fps_state::value::<f64>(state, "yaw").to_radians() as f32,
            0.0,
        ),
    )
    .col_c()
}
