//! Weapon effects retain their own engine process priorities, pause modes and sleep switches.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::prelude::*;

use crate::shot_frame::GSSimShotFrame;

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimAwShotNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimAwShotNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if let Ok(frame) = node.get("_shot_driver").try_to::<Gd<GSSimShotFrame>>() {
            GSSimShotFrame::effects(frame, node, delta, true);
        }
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimAwLayersNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimAwLayersNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        crate::shot_frame::layers_frame(node, delta);
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimAwHeardNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimAwHeardNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        crate::shot_frame::reload_frame(node, delta);
    }
}

#[cfg(feature = "present")]
mod present {
    use super::*;
    use crate::barrel_smoke::GSSimBarrelSmoke;
    use crate::shot_crowd::GSSimShotCrowd;

    #[derive(GodotClass)]
    #[class(base = Node, init)]
    pub struct GSSimAwSmokeNode {
        base: Base<Node>,
    }

    #[godot_api]
    impl INode for GSSimAwSmokeNode {
        fn process(&mut self, delta: f64) {
            let mut node = self.to_gd().upcast::<Node>();
            let _free = self.base_mut();
            let Ok(mut smoke) = node.get("_smoke").try_to::<Gd<GSSimBarrelSmoke>>() else {
                return;
            };
            let camera = node.get_viewport().and_then(|vp| vp.get_camera_3d());
            if smoke.bind_mut().frame(delta, camera) == 0 {
                node.set_process(false);
            }
        }
    }

    #[derive(GodotClass)]
    #[class(base = Node, init)]
    pub struct GSSimAwCrowdNode {
        base: Base<Node>,
    }

    #[godot_api]
    impl INode for GSSimAwCrowdNode {
        fn process(&mut self, delta: f64) {
            let mut node = self.to_gd().upcast::<Node>();
            let _free = self.base_mut();
            let Ok(mut crowd) = node.get("_crowd").try_to::<Gd<GSSimShotCrowd>>() else {
                return;
            };
            if crowd
                .bind_mut()
                .advance(delta, crate::shot_frame::MARK_LIFE)
                < 0
            {
                node.set_process(false);
            }
        }
    }
}

#[cfg(feature = "world_hold")]
mod held {
    use super::*;
    use crate::weapon_fx::{charge::GSSimChargeFx, laser::GSSimLaserSight};
    use crate::world_reload::GSSimWorldReload;

    #[derive(GodotClass)]
    #[class(base = Node, init)]
    pub struct GSSimAwReloadNode {
        base: Base<Node>,
    }

    #[godot_api]
    impl INode for GSSimAwReloadNode {
        fn process(&mut self, delta: f64) {
            let node = self.to_gd().upcast::<Node>();
            let _free = self.base_mut();
            if let Ok(core) = node.get("core").try_to::<Gd<GSSimWorldReload>>() {
                GSSimWorldReload::step(core, delta);
            }
        }
    }

    #[derive(GodotClass)]
    #[class(base = Node3D, init)]
    pub struct GSSimAwLaserNode {
        base: Base<Node3D>,
    }

    #[godot_api]
    impl INode3D for GSSimAwLaserNode {
        fn enter_tree(&mut self) {
            let mut node = self.to_gd().upcast::<Node3D>();
            let _free = self.base_mut();
            crate::weapon_fx::laser::enter(&mut node);
        }
        fn ready(&mut self) {
            self.to_gd().call_deferred("mount_laser", &[]);
        }
        fn process(&mut self, _delta: f64) {
            let node = self.to_gd().upcast::<Node3D>();
            let _free = self.base_mut();
            if node.get("_beam").is_nil() {
                return;
            }
            let Ok(mut laser) = node.get("_drawn").try_to::<Gd<GSSimLaserSight>>() else {
                return;
            };
            let camera = node.get("_camera").try_to().ok();
            let first = node.get("_first_person").booleanize();
            laser.bind_mut().step(node, camera, first);
        }
    }

    #[godot_api]
    impl GSSimAwLaserNode {
        #[func(gd_self)]
        fn mount_laser(this: Gd<Self>) {
            crate::weapon_fx::laser::mount(&mut this.upcast(), false)
        }
    }
    #[derive(GodotClass)]
    #[class(base = Node3D, init)]
    pub struct GSSimAwChargeNode {
        base: Base<Node3D>,
    }

    #[godot_api]
    impl INode3D for GSSimAwChargeNode {
        fn process(&mut self, delta: f64) {
            let node = self.to_gd().upcast::<Node3D>();
            let _free = self.base_mut();
            advance(node, delta);
        }
    }

    #[godot_api]
    impl GSSimAwChargeNode {
        #[func(gd_self)]
        fn advance_charge(this: Gd<Self>, delta: f64) {
            advance(this.upcast(), delta);
        }
    }

    fn advance(mut node: Gd<Node3D>, delta: f64) {
        let Ok(mut charge) = node.get("_drawn").try_to::<Gd<GSSimChargeFx>>() else {
            node.set_process(false);
            return;
        };
        let bits = charge.bind_mut().step(
            node.clone(),
            delta,
            node.get("follow").to(),
            node.get("with_light").booleanize(),
            node.get("dark_when").to(),
        );
        if bits & 1 != 0 {
            node.emit_signal("became_ready", &[]);
        }
        if bits & 2 != 0 && node.is_instance_valid() {
            node.set_process(false);
        }
    }
}
