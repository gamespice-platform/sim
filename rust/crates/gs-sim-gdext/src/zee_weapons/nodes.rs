//! The nodes that own the Zee pack's frame callbacks.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::view::GSSimZeeView;
use crate::stock::Stock;
use crate::weapon_fx::charge::GSSimChargeFx;
use crate::world_awake::GSSimWorldAwake;
use godot::classes::{INode, INode3D, Node, Node3D};
use godot::prelude::*;

static VIEW: Stock = Stock::new("zee_view_model.gd", &["advance"]);
static SHOTS: Stock = Stock::new("zee_shot_fx.gd", &["advance"]);
static CHARGE: Stock = Stock::new("zee_charge_fx.gd", &["advance"]);

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimZeeModelNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimZeeModelNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if VIEW.own(&node) != 0 {
            node.call("advance", vslice![delta]);
            return;
        }
        if let Ok(frame) = node.get("_view").try_to::<Gd<GSSimZeeView>>() {
            GSSimZeeView::frame(frame, node, delta);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimZeeWorldTicksNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimZeeWorldTicksNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if let Ok(awake) = node.get("awake").try_to::<Gd<GSSimWorldAwake>>() {
            GSSimWorldAwake::step(awake, delta);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimZeeShotNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimZeeShotNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if SHOTS.own(&node) != 0 {
            node.call("advance", vslice![delta]);
            return;
        }
        #[cfg(feature = "present")]
        crate::gs_weapon::zee::fx::advance(&mut node, delta);
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimZeeChargeNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimZeeChargeNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if CHARGE.own(&node) != 0 {
            node.call("advance", vslice![delta]);
            return;
        }
        if let Ok(mut drawn) = node.get("_drawn").try_to::<Gd<GSSimChargeFx>>() {
            let said = drawn.bind_mut().step(
                node.clone(),
                delta,
                node.get("follow").to(),
                node.get("with_light").booleanize(),
                Callable::invalid(),
            );
            if said & 1 != 0 {
                node.emit_signal("became_ready", &[]);
            }
        }
    }
}
