//! Own the frame for the local view and each carried weapon.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{view::GSSimModernView, world::GSSimModernWorld};
use crate::stock::Stock;
use godot::classes::Node3D;
use godot::prelude::*;

static VIEW: Stock = Stock::new("zz_view_model.gd", &["step"]);
static WORLD: Stock = Stock::new("zz_world_model.gd", &["step"]);

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimModernFrame {
    world: bool,
    base: Base<Node>,
}

#[godot_api]
impl GSSimModernFrame {
    #[func]
    fn of_view() -> Gd<Node> {
        let mut frame = Self::new_alloc();
        frame.set_name("Frame");
        frame.upcast()
    }

    #[func]
    fn of_world() -> Gd<Node> {
        let mut frame = Self::new_alloc();
        frame.bind_mut().world = true;
        frame.set_name("Frame");
        frame.upcast()
    }
}

#[godot_api]
impl INode for GSSimModernFrame {
    fn process(&mut self, delta: f64) {
        let Some(mut parent) = self
            .base()
            .get_parent()
            .and_then(|node| node.try_cast::<Node3D>().ok())
        else {
            return;
        };
        if !parent.is_processing() {
            return;
        }
        let world = self.world;
        let _free = self.base_mut();
        if (if world { &WORLD } else { &VIEW }).own(&parent) != 0 {
            parent.call("step", vslice![delta]);
        } else if world {
            GSSimModernWorld::step(parent, delta);
        } else {
            GSSimModernView::step(parent, delta);
        }
    }
}
