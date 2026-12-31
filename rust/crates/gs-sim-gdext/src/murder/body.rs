//! What `MmPlayer` answers about its own body, without a script call unless a subclass answers for itself.

use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `MmPlayer.EYE_HEIGHT` and what it falls to in a full crouch.
const EYE: f64 = 1.6;
const EYE_CROUCHED: f64 = 0.8;

static PLAYER: Stock = Stock::new("mm_player.gd", &["is_alive", "eye_position"]);

/// The eye's height over the feet.
pub(super) fn eye_height(player: &mut Obj, state: &Obj) -> f64 {
    if PLAYER.own(player) & 2 != 0 {
        let eye: Vector3 = player.call("eye_position", &[]).to();
        return f64::from(eye.y - state.get("position").to::<Vector3>().y);
    }
    let crouch = num(state, "crouch_fraction");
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
    obj(player, "health").is_none_or(|health| health.get("alive").booleanize())
}
