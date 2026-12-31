//! Touch edges belong to the sampler that reads them on the next physics tick.
use godot::classes::{INode, InputEvent, InputEventScreenDrag, InputEventScreenTouch, Node};
use godot::prelude::*;
static HUNGRY: crate::stock::Stock = crate::stock::Stock::new("hungry_input.gd", &[]);
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSim2DSamplerNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSim2DSamplerNode {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let mut sampler = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let hungry = HUNGRY.extends(&sampler);
        if !hungry && !sampler.get("touch_as_pointer").booleanize() {
            return;
        }
        let (pressed, position) = if hungry {
            ("_touching_screen", "_touch_at")
        } else {
            ("_touching", "_touch_position")
        };
        if let Ok(touch) = event.clone().try_cast::<InputEventScreenTouch>() {
            sampler.set(pressed, &touch.is_pressed().to_variant());
            sampler.set(position, &touch.get_position().to_variant());
        } else if let Ok(drag) = event.try_cast::<InputEventScreenDrag>() {
            sampler.set(position, &drag.get_position().to_variant());
        }
    }
}
