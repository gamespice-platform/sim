//! What a suite, a map event or a mod's script asks of the horde by name. The tick does these itself and comes here never.

use godot::classes::Node3D;
use godot::prelude::*;

use super::GSSimZzHordeTick;
use crate::game_frame::obj;
use crate::zz::volume_contacts;
use crate::zz_asks;
use crate::zz_tick::{Obj, flag};

/// The body [param npc] can be moved by: alive in the tree and not one that stands anchored.
fn loose_body(npc: &Obj) -> Option<Gd<Node3D>> {
    let body = obj(npc, "node")?;
    if flag(&body, "anchored") {
        return None;
    }
    body.try_cast::<Node3D>().ok()
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    /// `ZzHorde.warp`: a zombie put at [param at], still, its path dropped.
    #[func]
    fn warp(npc: Obj, at: Vector3, yaw_degrees: f64) {
        crate::calls::hit("GSSimZzHordeTick.warp");
        if let Some(body) = loose_body(&npc) {
            volume_contacts::warp_npc(&npc, body, at, yaw_degrees);
        }
    }

    /// `ZzHorde.throw_zombie`: a shove along the floor, else a leap.
    #[func]
    fn throw_zombie(npc: Obj, velocity: Vector3) {
        crate::calls::hit("GSSimZzHordeTick.throw_zombie");
        if let Some(body) = loose_body(&npc) {
            volume_contacts::throw(body, velocity);
        }
    }

    /// `ZzHorde.pending_commons`: the commons still waiting to spawn.
    #[func]
    fn pending_commons(horde: Obj) -> i64 {
        crate::calls::hit("GSSimZzHordeTick.pending_commons");
        zz_asks::pending_commons(&horde)
    }

    /// `ZzHorde.wave_alive`: the wave's zombies alive, queued, or about to be.
    #[func]
    fn wave_alive(horde: Obj) -> i64 {
        crate::calls::hit("GSSimZzHordeTick.wave_alive");
        zz_asks::wave_alive(&horde)
    }
}
