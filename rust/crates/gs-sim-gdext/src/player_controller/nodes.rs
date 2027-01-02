//! The controllers share GSPlayerComponent's script base. Their internal clocks inherit
//! the parent's pause mode and use the controller's original process priority.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::InputEvent;
use godot::prelude::*;

use super::drive::GSSimFpsDrive;

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFpsControllerClock {
    driver: Option<Gd<GSSimFpsDrive>>,
    base: Base<Node>,
}

#[godot_api]
impl GSSimFpsControllerClock {
    #[func]
    fn configure(&mut self, driver: Gd<GSSimFpsDrive>) {
        self.driver = Some(driver);
    }
}

#[godot_api]
impl INode for GSSimFpsControllerClock {
    fn ready(&mut self) {
        if let Some(parent) = self.base().get_parent() {
            self.base_mut()
                .set_process_priority(parent.get_process_priority());
            self.base_mut()
                .set_physics_process_priority(parent.get_physics_process_priority());
        }
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        let Some(controller) = self.base().get_parent() else {
            return;
        };
        if controller.get("drive").try_to::<i64>().ok() != Some(0) {
            return;
        }
        let Ok(sampler) = controller.get("sampler").try_to::<Gd<Object>>() else {
            return;
        };
        let _free = self.base_mut();
        if super::sampler::touch(&sampler)
            && let Some(viewport) = controller.get_viewport()
        {
            let width = viewport.get_visible_rect().size.x.max(1.0) as f64;
            super::sampler::screen_width(&sampler, width);
        }
        super::sampler::mouse_motion(sampler, event);
    }

    fn process(&mut self, delta: f64) {
        let (Some(driver), Some(controller)) = (self.driver.clone(), self.base().get_parent())
        else {
            return;
        };
        let _free = self.base_mut();
        GSSimFpsDrive::drawn(driver, controller.upcast(), delta);
    }

    fn physics_process(&mut self, delta: f64) {
        let (Some(driver), Some(controller)) = (self.driver.clone(), self.base().get_parent())
        else {
            return;
        };
        let _free = self.base_mut();
        GSSimFpsDrive::local(driver, controller.upcast(), delta);
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimTpsControllerClock {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimTpsControllerClock {
    fn process(&mut self, delta: f64) {
        let Some(controller) = self.base().get_parent() else {
            return;
        };
        let _free = self.base_mut();
        super::tps::draw(controller.upcast(), delta);
    }
}
