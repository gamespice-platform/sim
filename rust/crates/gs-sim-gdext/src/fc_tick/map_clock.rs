//! `GSSimFcMapClock`: a client's mirror of the map's logic clock (`game/fc_map_io.gd`), moved on with the physics clock
//! between the host's messages. The authority has none: its world is stepped by the sim.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::{INode, Node, Time};
use godot::prelude::*;

use super::{global, object};

/// A child of the MapIo node whose `world` it moves on.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcMapClock {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimFcMapClock {
    fn physics_process(&mut self, _delta: f64) {
        let Some(owner) = self.base().get_parent() else {
            return;
        };
        let owner = owner.upcast::<Object>();
        let world = object(&owner, "world");
        let Some(mut io) = world.and_then(|world| object(&world, "io")) else {
            return;
        };
        let costs = global("GSFrameCost").filter(|costs| costs.get("enabled").booleanize());
        let since = Time::singleton().get_ticks_usec();
        #[cfg(feature = "movers")]
        crate::map_io::advance(&mut io, 1);
        #[cfg(not(feature = "movers"))]
        io.call("advance", &[1i64.to_variant()]);
        if let Some(costs) = costs {
            let spent = (Time::singleton().get_ticks_usec() - since) as i64;
            crate::frame_charge::add_usec(&costs, &StringName::from("arena.map_io"), spent, "");
        }
    }
}
