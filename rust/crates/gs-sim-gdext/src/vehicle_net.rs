//! `GSSimVehicleNet`: gs-vehicle's replicated state in one call a vehicle, out of the instance and into the mirror.
//! What a game's table of vehicles uses is `GSSimBodyMirror`, which shares this code.

use godot::prelude::*;

use crate::body_mirror::{Keys, place_vehicle, steering_byte, vehicle_state};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleNet {
    keys: Keys,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimVehicleNet {
    /// A vehicle's state onto a replicating object; nothing for a dead one.
    #[func]
    fn pull(&self, vehicle: Option<Gd<Object>>, into: Option<Gd<Object>>) {
        crate::calls::hit("GSSimVehicleNet.pull");
        if let (Some(vehicle), Some(mut into)) = (vehicle, into) {
            vehicle_state(&self.keys, &vehicle, &mut into);
        }
    }

    /// Replicated state onto a mirroring node.
    #[func]
    fn apply(&self, node: Option<Gd<Node3D>>, from: Option<Gd<Object>>) {
        crate::calls::hit("GSSimVehicleNet.apply");
        if let (Some(mut node), Some(from)) = (node, from) {
            place_vehicle(&self.keys, &mut node, &from);
        }
    }

    /// The steering angle as a signed byte over -90..90 degrees.
    #[func]
    fn quantise_steering(radians: f64) -> i64 {
        crate::calls::hit("GSSimVehicleNet.quantise_steering");
        steering_byte(radians)
    }
}
