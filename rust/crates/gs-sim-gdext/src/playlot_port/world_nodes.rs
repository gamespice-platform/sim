//! The physics solver takes balloon lift and rope impulses before it steps.
//! Shot room sampling follows the active camera once the first shot has played.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{child, flag, object};
use godot::builtin::AnyDictionary;
use godot::classes::{ClassDb, Node, RigidBody3D};
use godot::prelude::*;

/// A balloon's pull: a child of the prop body, so any body (a vehicle too) keeps its own base class.
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotBalloonLift {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimPlaylotBalloonLift {
    fn physics_process(&mut self, _delta: f64) {
        let Some(mut body) = self
            .base()
            .get_parent()
            .and_then(|parent| parent.try_cast::<RigidBody3D>().ok())
        else {
            return;
        };
        if body.is_freeze_enabled() {
            return;
        }
        let lift = body.get("lift").to::<f64>();
        body.apply_central_force(Vector3::UP * lift as f32);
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
                    host.call("_hold_rope", vslice![row, delta]);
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

/// zee's own sound code, reached by name because its feature may be off.
fn zee(method: &str, args: &[Variant]) -> Variant {
    ClassDb::singleton().class_call_static("GSSimRigHooks", method, args)
}

#[godot_api]
impl GSSimPlaylotShotSoundNode {
    /// `ZeeShotFx.shot_sound`, bound to its `fx`. False leaves the fx to play its own sound: a class with no
    /// stock shot, layered shots off on the fx, or layers that could not be built.
    #[func]
    fn play_shot(
        &self,
        id: StringName,
        kind: StringName,
        at: Vector3,
        _indoors: bool,
        fx: Variant,
    ) -> bool {
        crate::calls::hit("GSSimPlaylotShotSoundNode.play_shot");
        let mut node = self.to_gd();
        let Some(mut fx) = object(&fx) else {
            return false;
        };
        if !node.is_inside_tree() || !flag(&fx, "layered_shots") {
            return false;
        }
        let class = zee("zee_sound_class", vslice![id, kind]);
        let stock = zee("zee_layer_class", std::slice::from_ref(&class));
        if stock.stringify().is_empty() {
            return false;
        }
        // The first shot builds the layers when the loading cover did not.
        if node.get("_layers").is_nil() && !node.call("warm", &[]).booleanize() {
            return false;
        }
        let Some(layers) = object(&node.get("_layers")) else {
            return false;
        };
        let ear = node
            .get_viewport()
            .and_then(|view| view.get_camera_3d())
            .map_or(at, |camera| camera.get_global_position());
        if !zee("zee_layer_fire", vslice![layers, class, at, ear]).booleanize() {
            return false;
        }
        node.set("_heard", &true.to_variant());
        let played = node.get("played").to::<i64>() + 1;
        node.set("played", &played.to_variant());
        fx.emit_signal("heard", &[zee("zee_stream", vslice![id, kind])]);
        true
    }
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
