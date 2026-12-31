//! The physics solver takes balloon lift and rope impulses before it steps.
//! Shot room sampling follows the active camera once the first shot has played.
use super::{child, flag, object};
use godot::builtin::AnyDictionary;
use godot::classes::{IRigidBody3D, Node, RigidBody3D};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base=RigidBody3D,init)]
pub struct GSSimPlaylotPropNode {
    base: Base<RigidBody3D>,
}

#[godot_api]
impl IRigidBody3D for GSSimPlaylotPropNode {
    fn physics_process(&mut self, _delta: f64) {
        let body = self.to_gd();
        if !body.get("_balloon_lift").booleanize() || body.get("freeze").booleanize() {
            return;
        }
        let lift = body.get("lift").to::<f64>();
        self.base_mut()
            .apply_central_force(Vector3::UP * lift as f32);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotConstraintsNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimPlaylotConstraintsNode {
    fn physics_process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let items: AnyDictionary = host.get("_items").to();
        if items.is_empty() {
            return;
        }
        let Some(tick) = child(&host, "_tick_native") else {
            return;
        };
        let Ok(mut native) = tick
            .get("_native")
            .try_to::<Gd<crate::playlot::GSSimPlaylot>>()
        else {
            return;
        };
        let custom = flag(&host, "_own_hold");
        let gone = native.bind_mut().hold_ropes(0.25, delta, !custom);
        for id in gone.as_slice() {
            if let Some(row) = items.get(*id) {
                host.call("remove", &[row]);
            }
        }
        if custom {
            for row in items.values_array().iter_shared() {
                if object(&row).is_some_and(|con| con.get("kind").to::<i64>() == 2) {
                    host.call("_hold_rope", &vslice![row, delta]);
                }
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotShotSoundNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimPlaylotShotSoundNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if node.get("_heard").booleanize()
            && let Some(layers) = object(&node.get("_layers"))
        {
            crate::shot_frame::probe(&layers, &node, delta);
        }
    }
}
