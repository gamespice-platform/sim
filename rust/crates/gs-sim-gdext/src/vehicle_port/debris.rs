//! `GSSimVehicleDebris`: the loose pieces of `gs_vehicle_debris.gd`, one call a frame for all of them.

use godot::classes::{CollisionShape3D, INode, Node3D, RigidBody3D};
use godot::prelude::*;

use crate::game_frame::float;

/// The meta the script kept a child's scale at when it was thrown.
const SCALE_META: &str = "gs_debris_scale";

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleDebris {
    /// Each piece and its age, oldest first.
    live: Vec<(InstanceId, f64)>,
}

fn free(id: InstanceId) {
    if let Ok(mut body) = Gd::<RigidBody3D>::try_from_instance_id(id) {
        body.queue_free();
    }
}

/// Shrinks what is drawn under [param body] to [param f] of the size it was thrown at.
fn shrink(body: &Gd<RigidBody3D>, f: f32) {
    for child in body.get_children().iter_shared() {
        if child.clone().try_cast::<CollisionShape3D>().is_ok() {
            continue;
        }
        let Ok(mut node) = child.try_cast::<Node3D>() else {
            continue;
        };
        if !node.has_meta(SCALE_META) {
            let thrown = f64::from(node.get_scale().x);
            node.set_meta(SCALE_META, &thrown.to_variant());
        }
        let thrown = node.get_meta(SCALE_META).try_to::<f64>().unwrap_or(1.0);
        node.set_scale(Vector3::ONE * (f * thrown as f32));
    }
}

#[godot_api]
impl GSSimVehicleDebris {
    /// The node, a child of [param node] (a `GSVehicleDebris`), that runs [`Self::step`] on every drawn frame.
    #[func(gd_self)]
    fn ticker(this: Gd<Self>, node: Gd<Node>) -> Gd<Node> {
        crate::calls::hit("GSSimVehicleDebris.ticker");
        let mut ticker = GSSimVehicleDebrisTicker::new_alloc();
        ticker.bind_mut().of = Some((this, node));
        ticker.upcast()
    }

    /// Takes [param body] on as the newest piece and frees the oldest past [param budget].
    #[func]
    fn keep(&mut self, body: Gd<RigidBody3D>, budget: i64) {
        crate::calls::hit("GSSimVehicleDebris.keep");
        self.live.push((body.instance_id(), 0.0));
        let over = self.live.len().saturating_sub(budget.max(0) as usize);
        for (id, _) in self.live.drain(..over) {
            free(id);
        }
    }

    /// Ages every piece, shrinks those in their last [param fade] seconds and frees those past [param lifetime].
    #[func]
    fn step(&mut self, delta: f64, lifetime: f64, fade: f64) {
        crate::calls::hit("GSSimVehicleDebris.step");
        self.live.retain_mut(|(id, age)| {
            let Ok(mut body) = Gd::<RigidBody3D>::try_from_instance_id(*id) else {
                return false;
            };
            *age += delta;
            let left = lifetime - *age;
            if left <= 0.0 {
                body.queue_free();
                return false;
            }
            if left < fade {
                shrink(&body, (left / fade.max(0.01)).max(0.05) as f32);
            }
            true
        });
    }

    #[func]
    fn live_count(&self) -> i64 {
        self.live.len() as i64
    }

    #[func]
    fn clear(&mut self) {
        for (id, _) in self.live.drain(..) {
            free(id);
        }
    }
}

/// `GSSimVehicleDebrisTicker`: ages the pieces of its `GSVehicleDebris` on every drawn frame.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimVehicleDebrisTicker {
    of: Option<(Gd<GSSimVehicleDebris>, Gd<Node>)>,
}

#[godot_api]
impl INode for GSSimVehicleDebrisTicker {
    fn process(&mut self, delta: f64) {
        let Some((pieces, node)) = self.of.as_mut().filter(|(_, n)| n.is_instance_valid()) else {
            return;
        };
        if pieces.bind().live.is_empty() {
            return;
        }
        let (lifetime, fade) = (
            float(&node.get("lifetime")),
            float(&node.get("fade_seconds")),
        );
        pieces.bind_mut().step(delta, lifetime, fade);
    }
}
