//! Markers and spawn protection attached when the remote body needs them.
use super::GSSimFcHeld;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Node3D, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
static PLAYER: Stock = Stock::new("fc_player_render_state.gd", &["_new_beacon", "_new_bubble"]);

fn create(player: &mut Obj, marker: bool) {
    let path = if marker {
        "res://addons/gs_fx/runtime/gs_fx_beacon.gd"
    } else {
        "res://addons/gs_spawn/nodes/gs_spawn_bubble_3d.gd"
    };
    let Ok(mut parent) = player.clone().try_cast::<Node3D>() else {
        return;
    };
    let Ok(mut script) = try_load::<Script>(path) else {
        return;
    };
    let Ok(mut node) = script.call("new", &[]).try_to::<Gd<Node3D>>() else {
        return;
    };
    if marker {
        player.set("beacon_marker", &node.to_variant());
        node.set_name("Beacon");
        node.set("colour", &Color::from_rgb(1.0, 0.28, 0.18).to_variant());
        node.set("ring_radius", &0.78.to_variant());
        node.set("column_height", &14.0.to_variant());
        node.set("column_base", &2.1.to_variant());
        node.set("ping_enabled", &false.to_variant());
    } else {
        player.set("protection_bubble", &node.to_variant());
        node.set_name("SpawnBubble");
    }
    parent.add_child(&node);
}

pub(super) fn beacon(player: &mut Obj) {
    if PLAYER.own(player) & 1 != 0 {
        player.call("_new_beacon", &[]);
    } else {
        create(player, true);
    }
}

pub(super) fn bubble(player: &mut Obj) {
    if PLAYER.own(player) & 2 != 0 {
        player.call("_new_bubble", &[]);
    } else {
        create(player, false);
    }
}

#[godot_api(secondary)]
impl GSSimFcHeld {
    #[func]
    fn new_beacon(mut player: Obj) {
        create(&mut player, true);
    }
    #[func]
    fn new_bubble(mut player: Obj) {
        create(&mut player, false);
    }
    #[func]
    fn replay_bubbles(mut class: Obj, on: bool, bodies: AnyArray) {
        if on && !class.get("replay_on_screen").booleanize() {
            for item in bodies.iter_shared() {
                if let Ok(body) = item.try_to::<Obj>()
                    && let Ok(mut bubble) = body.get("protection_bubble").try_to::<Obj>()
                {
                    crate::gs_fx::bubble::sync(&mut bubble, false);
                }
            }
        }
        class.set("replay_on_screen", &on.to_variant());
    }
}
