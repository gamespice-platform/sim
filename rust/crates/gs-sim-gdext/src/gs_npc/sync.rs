//! `GSSimNpcSync`: an NPC's place, yaw, health and state copied to and from what replicates it (`GSNpcNetSync`).

use std::f64::consts::TAU;

use godot::classes::Node3D;
use godot::prelude::*;

use crate::gs_npc_ai::npc;
use crate::names::{held, names, read};

names!(Keys {
    def,
    health,
    max_health,
    net_health,
    net_state,
    net_x,
    net_y,
    net_yaw,
    net_z,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Nine bits over a full turn.
const YAW_STEPS: i64 = 1 << 9;
const LAST_STATE: i64 = 4;

/// The node's own `rotation.y`: a body faces -Z, so the yaw is the angle of the negated facing.
fn yaw(npc: &Gd<Object>) -> f64 {
    if !npc::is_alive(npc) {
        return 0.0;
    }
    let facing = npc::facing(npc);
    f64::from(-facing.x)
        .atan2(f64::from(-facing.z))
        .rem_euclid(TAU)
}

/// Wrapped before and after the multiply: a yaw of a whole turn would be one past the field's largest value.
fn steps(yaw: f64) -> i64 {
    (yaw.rem_euclid(TAU) / TAU * YAW_STEPS as f64) as i64 % YAW_STEPS
}

fn turned(steps: i64) -> f64 {
    steps as f64 / YAW_STEPS as f64 * TAU
}

/// Rounded up, so a living NPC never reads as 0.
fn percent(health: f64, most: f64) -> i64 {
    if most <= 0.0 || health <= 0.0 {
        return 0;
    }
    ((health / most * 100.0).ceil() as i64).clamp(1, 100)
}

fn health(k: &Keys, npc: &Gd<Object>) -> i64 {
    held::<Object>(npc, &k.def).map_or(0, |def| {
        percent(read(npc, &k.health), read(&def, &k.max_health))
    })
}

/// A number property, whole or not.
fn number(of: &Gd<Object>, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed().unwrap_or_default()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcSync {}

#[godot_api]
impl GSSimNpcSync {
    /// Copies [param npc] onto [param into]; a property it lacks is skipped.
    #[func]
    fn pull(&self, npc: Option<Gd<Object>>, into: Option<Gd<Object>>, state: i64) {
        crate::calls::hit("GSSimNpcSync.pull");
        let (Some(npc), Some(mut into)) = (npc, into) else {
            return;
        };
        KEYS.with(|k| {
            let at = npc::position(&npc);
            into.set(&k.net_x, &at.x.to_variant());
            into.set(&k.net_y, &at.y.to_variant());
            into.set(&k.net_z, &at.z.to_variant());
            into.set(&k.net_yaw, &steps(yaw(&npc)).to_variant());
            into.set(&k.net_health, &health(k, &npc).to_variant());
            into.set(&k.net_state, &state.clamp(0, LAST_STATE).to_variant());
        });
    }

    /// Writes what [param from] replicates onto a mirroring [param node].
    #[func]
    fn apply(&self, node: Option<Gd<Node3D>>, from: Option<Gd<Object>>) {
        crate::calls::hit("GSSimNpcSync.apply");
        let (Some(mut node), Some(from)) = (node, from) else {
            return;
        };
        KEYS.with(|k| {
            node.set_global_position(Vector3::new(
                number(&from, &k.net_x) as f32,
                number(&from, &k.net_y) as f32,
                number(&from, &k.net_z) as f32,
            ));
            let mut turn = node.get_rotation();
            turn.y = turned(number(&from, &k.net_yaw) as i64) as f32;
            node.set_rotation(turn);
        });
    }

    #[func]
    fn yaw_of(&self, npc: Option<Gd<Object>>) -> f64 {
        crate::calls::hit("GSSimNpcSync.yaw_of");
        npc.map_or(0.0, |npc| yaw(&npc))
    }

    #[func]
    fn quantise_yaw(&self, yaw: f64) -> i64 {
        crate::calls::hit("GSSimNpcSync.quantise_yaw");
        steps(yaw)
    }

    #[func]
    fn dequantise_yaw(&self, value: i64) -> f64 {
        crate::calls::hit("GSSimNpcSync.dequantise_yaw");
        turned(value)
    }

    #[func]
    fn quantise_health(&self, npc: Option<Gd<Object>>) -> i64 {
        crate::calls::hit("GSSimNpcSync.quantise_health");
        KEYS.with(|k| npc.map_or(0, |npc| health(k, &npc)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_turn_is_no_turn() {
        assert_eq!(steps(TAU), 0);
        assert_eq!(steps(-TAU / 4.0), 384);
        assert!((turned(steps(1.0)) - 1.0).abs() < TAU / 512.0);
    }

    #[test]
    fn the_living_never_read_as_dead() {
        assert_eq!(percent(0.01, 500.0), 1);
        assert_eq!(percent(0.0, 500.0), 0);
        assert_eq!(percent(900.0, 500.0), 100);
        assert_eq!(percent(5.0, 0.0), 0);
    }
}
