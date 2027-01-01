//! `GSSimFlashlightWalk`: every `GSFlashlight`'s battery, flicker and beam energy, stepped once a frame.

use godot::classes::{Node, SpotLight3D, light_3d};
use godot::prelude::*;

struct Lamp {
    id: InstanceId,
    /// Seconds this light has been stepped, the flicker's phase.
    time: f64,
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimFlashlightWalk {
    lamps: Vec<Lamp>,
    _base: Base<RefCounted>,
}

fn float(of: &Gd<Object>, name: &str) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

fn flag(of: &Gd<Object>, name: &str) -> bool {
    of.get(name).booleanize()
}

/// Steps one light by `delta`. True when its battery ran out while it was lit.
fn step_lamp(node: &Gd<Node>, time: f64, delta: f64) -> bool {
    let mut owner: Gd<Object> = node.clone().upcast();
    let Ok(config) = owner.get("config").try_to::<Gd<Object>>() else {
        return false;
    };
    let battery = flag(&config, "battery");
    let on = flag(&owner, "on");
    let mut charge = float(&owner, "charge");
    if battery && flag(&owner, "authoritative") {
        let rate = if on {
            -1.0 / float(&config, "battery_seconds")
        } else {
            1.0 / float(&config, "recharge_seconds")
        };
        charge = (charge + rate * delta).clamp(0.0, 1.0);
        owner.set("charge", &charge.to_variant());
        if on && charge <= 0.0 {
            return true;
        }
    }
    if !on {
        return false;
    }
    let Ok(mut beam) = owner.get("beam").try_to::<Gd<SpotLight3D>>() else {
        return false;
    };
    let below = float(&config, "flicker_below");
    let mut flicker = 1.0;
    if battery && charge < below {
        let weak = charge / below.max(0.0001);
        flicker = (0.25 + 0.75 * weak) * (0.65 + 0.35 * (time * 31.0).sin().abs());
    }
    let energy = float(&config, "energy") * float(&owner, "energy_scale") * flicker;
    beam.set_param(light_3d::Param::ENERGY, energy as f32);
    false
}

#[godot_api]
impl GSSimFlashlightWalk {
    /// Steps `node` (a `GSFlashlight`) from now on, until it is freed; in a tree, the frame runs [method step].
    #[func]
    fn add(&mut self, node: Gd<Node>) {
        let id = node.instance_id();
        if !self.lamps.iter().any(|l| l.id == id) {
            self.lamps.push(Lamp { id, time: 0.0 });
        }
        if !node.is_inside_tree() {
            return;
        }
        let Some(mut tree) = node.get_tree_or_null() else {
            return;
        };
        let step = self.to_gd().callable("step");
        if !tree.is_connected("process_frame", &step) {
            tree.connect("process_frame", &step);
        }
    }

    /// One frame, for every light that is in the tree and not paused.
    #[func]
    fn step(&mut self) {
        crate::calls::hit("GSSimFlashlightWalk.step");
        let mut dead = Vec::new();
        self.lamps.retain_mut(|lamp| {
            let Ok(node) = Gd::<Node>::try_from_instance_id(lamp.id) else {
                return false;
            };
            if node.is_inside_tree() && node.can_process() {
                let delta = node.get_process_delta_time();
                lamp.time += delta;
                if step_lamp(&node, lamp.time, delta) {
                    dead.push(node);
                }
            }
            true
        });
        self.run_out(dead);
    }

    /// One light by `delta` seconds, for a test or a process that steps by hand.
    #[func]
    fn step_one(&mut self, node: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimFlashlightWalk.step_one");
        let id = node.instance_id();
        let Some(lamp) = self.lamps.iter_mut().find(|l| l.id == id) else {
            return;
        };
        lamp.time += delta;
        if step_lamp(&node, lamp.time, delta) {
            self.run_out(vec![node]);
        }
    }

    /// Puts the dead lights out, with the walk released: a handler may add a light.
    fn run_out(&mut self, dead: Vec<Gd<Node>>) {
        for mut node in dead {
            let _free = self.base_mut();
            super::nodes::apply(&mut node.clone().upcast(), false, true);
            node.emit_signal("depleted", &[]);
        }
    }
}
