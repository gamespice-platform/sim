//! Engine entry points for the solo server and the authoritative game module.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::prelude::*;

use super::frame::GSSimFcServerFrame;
use super::module::GSSimFcServerModule;
use crate::fc_tick::object;

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcServerNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimFcServerNode {
    fn process(&mut self, delta: f64) {
        let server = self.to_gd().upcast::<Object>();
        let Some(frame) =
            object(&server, "_frame").and_then(|f| f.try_cast::<GSSimFcServerFrame>().ok())
        else {
            return;
        };
        let _free = self.base_mut();
        frame.bind().frame(server, delta);
    }

    fn physics_process(&mut self, _delta: f64) {
        let server = self.to_gd().upcast::<Object>();
        if let Some(frame) =
            object(&server, "_frame").and_then(|f| f.try_cast::<GSSimFcServerFrame>().ok())
        {
            frame.bind().tick();
        }
    }
}

/// GSModule owns the parent. Only the parent's loaded game may advance.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcModuleClock {
    driver: Option<Gd<GSSimFcServerModule>>,
    base: Base<Node>,
}

#[godot_api]
impl GSSimFcModuleClock {
    #[func]
    fn configure(&mut self, driver: Gd<GSSimFcServerModule>) {
        self.driver = Some(driver);
    }
}

#[godot_api]
impl INode for GSSimFcModuleClock {
    fn ready(&mut self) {
        if let Some(parent) = self.base().get_parent() {
            self.base_mut()
                .set_physics_process_priority(parent.get_physics_process_priority());
        }
    }

    fn physics_process(&mut self, delta: f64) {
        let (Some(driver), Some(module)) = (self.driver.clone(), self.base().get_parent()) else {
            return;
        };
        let _free = self.base_mut();
        driver.bind().tick(module.upcast(), delta);
    }
}

/// The map's authored weapon pickups use their own clock, including while no player
/// has fired. The refill hook runs only for points whose wait has actually elapsed.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcWeaponSpawnNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimFcWeaponSpawnNode {
    fn physics_process(&mut self, delta: f64) {
        let layer = self.to_gd().upcast::<Object>();
        let (Ok(due), Ok(names)) = (
            layer
                .get("_due")
                .try_to::<Gd<crate::deadlines::GSSimDeadlines>>(),
            layer.get("_due_ids").try_to::<godot::builtin::AnyArray>(),
        ) else {
            return;
        };
        let _free = self.base_mut();
        crate::deadlines::GSSimDeadlines::tell(
            due,
            delta,
            Callable::from_object_method(&layer, "_fill"),
            names,
        );
    }
}
